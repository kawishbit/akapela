//! Memos: `GET /api/memos?q=` lists them and `POST` keeps a recording; one
//! Memo is read with `GET`, changed with `PUT`, deleted with `DELETE`, heard
//! dry at `/audio`, and exported at `/export`. Memo Presets live at
//! `/api/memo-presets`, apart from the Track Presets.

use akapela_core::api::paths;
use akapela_core::{
    Backend, Error, ErrorCode, INVALID_MEMO_META_MESSAGE, LocalBackend, MemoExportRequest, MemoMeta, MemoPresetCreate,
    MemoUpdate,
};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::Value;

use crate::{ApiError, ApiResult, json_body};

/// Room for a long Memo: an hour of 48 kHz mono float is about 690 MB.
const MAX_MEMO_BYTES: usize = 1024 * 1024 * 1024;

pub fn routes() -> Router<LocalBackend> {
    Router::new()
        .route(paths::MEMOS, get(list).post(create).layer(DefaultBodyLimit::max(MAX_MEMO_BYTES)))
        .route(paths::MEMO, get(one).put(update).delete(remove))
        .route(paths::MEMO_AUDIO, get(audio))
        .route(paths::MEMO_EXPORT, get(download_export).post(export))
        .route(paths::MEMO_PRESETS, get(presets).post(create_preset))
        .route(paths::MEMO_PRESET, delete(delete_preset))
}

#[derive(Deserialize)]
struct MemosQuery {
    #[serde(default)]
    q: String,
}

async fn list(State(backend): State<LocalBackend>, Query(query): Query<MemosQuery>) -> ApiResult<Response> {
    Ok(Json(backend.memos(query.q).await?).into_response())
}

async fn one(State(backend): State<LocalBackend>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(backend.memo(id).await?).into_response())
}

/// A multipart body: the recording under `file`, in any format the Library
/// reads, and `{ name, note?, sound? }` as JSON text under `meta`. Answers 201.
async fn create(State(backend): State<LocalBackend>, multipart: Option<Multipart>) -> ApiResult<Response> {
    let no_file = || ApiError(Error::new(ErrorCode::noFileUploaded, "No Memo audio uploaded"));
    let mut multipart = multipart.ok_or_else(no_file)?;
    let malformed = |e: axum::extract::multipart::MultipartError| ApiError(Error::invalid(e.body_text()));
    let (mut file, mut meta) = (None, None);
    while let Some(field) = multipart.next_field().await.map_err(malformed)? {
        match field.name() {
            Some("file") if field.file_name().is_some() => file = Some(field.bytes().await.map_err(malformed)?),
            Some("meta") => meta = Some(field.text().await.map_err(malformed)?),
            _ => {}
        }
    }
    let file = file.ok_or_else(no_file)?;
    let meta: Value = meta
        .and_then(|text| serde_json::from_str(&text).ok())
        .ok_or_else(|| ApiError(Error::invalid(INVALID_MEMO_META_MESSAGE)))?;
    let meta = MemoMeta::parse(&meta)?;
    let memo = tokio::task::spawn_blocking(move || backend.library().create_memo_from_bytes(&meta, file.to_vec()))
        .await
        .map_err(|e| ApiError(Error::unexpected(e.to_string())))??;
    Ok((StatusCode::CREATED, Json(memo)).into_response())
}

async fn update(State(backend): State<LocalBackend>, Path(id): Path<String>, body: Bytes) -> ApiResult<Response> {
    let update = MemoUpdate::parse(&json_body(&body, akapela_core::INVALID_MEMO_UPDATE_MESSAGE)?)?;
    Ok(Json(backend.update_memo(id, update).await?).into_response())
}

async fn remove(State(backend): State<LocalBackend>, Path(id): Path<String>) -> ApiResult<Response> {
    backend.delete_memo(id).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// The dry recording, as it was kept.
async fn audio(State(backend): State<LocalBackend>, Path(id): Path<String>, headers: HeaderMap) -> ApiResult<Response> {
    let path = backend.library().memo_audio_path(&id)?;
    crate::files::send_file(&path, "audio/wav", &headers).await
}

/// Asks for an export: `{ format? }`, the singer's Audio Format when left
/// out. Answers 202 with the Memo and its Job.
async fn export(State(backend): State<LocalBackend>, Path(id): Path<String>, body: Bytes) -> ApiResult<Response> {
    let request = if body.is_empty() {
        MemoExportRequest::default()
    } else {
        MemoExportRequest::parse(&json_body(&body, akapela_core::INVALID_AUDIO_FORMAT_MESSAGE)?)?
    };
    Ok((StatusCode::ACCEPTED, Json(backend.export_memo(id, request.format).await?)).into_response())
}

/// The latest export, named for its Memo.
async fn download_export(
    State(backend): State<LocalBackend>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let (path, name) = backend.library().memo_export(&id)?;
    let content_type = akapela_core::audio_files::audio_content_type(&path);
    let mut response = crate::files::send_file(&path, content_type, &headers).await?;
    // The name as ASCII for every client, and whole for those that read RFC 5987.
    let ascii: String = name.chars().map(|c| if c.is_ascii_graphic() || c == ' ' { c } else { '_' }).collect();
    let encoded: String = name
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    let disposition = format!("attachment; filename=\"{}\"; filename*=UTF-8''{encoded}", ascii.replace('"', "'"));
    if let Ok(value) = HeaderValue::from_str(&disposition) {
        response.headers_mut().insert(header::CONTENT_DISPOSITION, value);
    }
    Ok(response)
}

async fn presets(State(backend): State<LocalBackend>) -> ApiResult<Response> {
    Ok(Json(backend.memo_presets().await?).into_response())
}

/// Saves `{ name, sound }`; answers 201 with the Memo Preset.
async fn create_preset(State(backend): State<LocalBackend>, body: Bytes) -> ApiResult<Response> {
    let preset = MemoPresetCreate::parse(&json_body(&body, akapela_core::INVALID_MEMO_PRESET_MESSAGE)?)?;
    Ok((StatusCode::CREATED, Json(backend.create_memo_preset(preset).await?)).into_response())
}

async fn delete_preset(State(backend): State<LocalBackend>, Path(id): Path<String>) -> ApiResult<Response> {
    backend.delete_memo_preset(id).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
