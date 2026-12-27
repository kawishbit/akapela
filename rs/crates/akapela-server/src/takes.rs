//! A Track's Takes: `GET` lists them, `POST` uploads one just sung.

use akapela_core::{Backend, Error, ErrorCode, INVALID_TAKE_META_MESSAGE, LocalBackend, TakeUploadMeta, TrackId};
use axum::extract::{DefaultBodyLimit, Multipart, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::{ApiError, ApiResult};

/// Room for a long Take: 44.1 kHz stereo float is about 21 MB a minute.
const MAX_TAKE_BYTES: usize = 1024 * 1024 * 1024;

pub fn routes() -> Router<LocalBackend> {
    Router::new().route("/api/tracks/{id}/takes", get(list).post(upload).layer(DefaultBodyLimit::max(MAX_TAKE_BYTES)))
}

/// Every Take of a Track, newest first.
async fn list(State(backend): State<LocalBackend>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(backend.takes(TrackId(id)).await?).into_response())
}

/// A multipart body: the WAV under `file`, stored as delivered, and its
/// metadata as JSON text under `meta`. Answers 201 with the Take.
async fn upload(
    State(backend): State<LocalBackend>,
    Path(id): Path<String>,
    multipart: Option<Multipart>,
) -> ApiResult<Response> {
    let id = TrackId(id);
    backend.track(id.clone()).await?;
    let no_file = || ApiError(Error::new(ErrorCode::noFileUploaded, "No Take audio uploaded"));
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
        .ok_or_else(|| ApiError(Error::invalid(INVALID_TAKE_META_MESSAGE)))?;
    let meta = TakeUploadMeta::parse(&meta)?;
    let take = tokio::task::spawn_blocking(move || backend.library().create_take(&id, meta, &file))
        .await
        .map_err(|e| ApiError(Error::unexpected(e.to_string())))??;
    Ok((StatusCode::CREATED, Json(take)).into_response())
}
