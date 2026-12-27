//! The Library page's routes: bringing a file or a YouTube link in, renaming
//! a Track, its cover art, retrying a failed import, and updating yt-dlp.

use akapela_core::api::paths;
use akapela_core::cover::{MAX_COVER_BYTES, cover_content_type};
use akapela_core::{Backend, Error, ErrorCode, LocalBackend, TrackDetails, TrackId};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, FromRequest, Multipart, Path, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde_json::Value;

use crate::{ApiError, ApiResult, files, json_body};

/// Larger than any song a singer would upload.
const MAX_UPLOAD_BYTES: usize = 1024 * 1024 * 1024;

pub fn routes() -> Router<LocalBackend> {
    Router::new()
        .route(paths::TRACKS, post(upload).layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES)))
        // Room past the cover limit, so an image just over it is refused by name.
        .route(paths::TRACK_COVER, get(cover).put(replace_cover).layer(DefaultBodyLimit::max(MAX_COVER_BYTES * 2)))
        .route(paths::TRACK_DETAILS, put(details))
        .route(paths::TRACK_RETRY, post(retry))
        .route(paths::TRACK_POSTER_FIELD, get(poster_field))
        .route(paths::TOOLS_YT_DLP, post(update_yt_dlp))
}

/// The `file` part of a multipart body, with the name it was sent under.
async fn file_part(mut multipart: Multipart) -> ApiResult<(String, Bytes)> {
    let malformed = |e: axum::extract::multipart::MultipartError| ApiError(Error::invalid(e.body_text()));
    while let Some(field) = multipart.next_field().await.map_err(malformed)? {
        if field.name() == Some("file") {
            let name = field.file_name().unwrap_or_default().to_owned();
            return Ok((name, field.bytes().await.map_err(malformed)?));
        }
    }
    Err(ApiError(Error::new(ErrorCode::noFileUploaded, "No file uploaded")))
}

/// Brings a Source in as a new Track, imported by its `import` Job: an
/// audio file under the `file` field of a multipart body, or `{ url }`
/// naming a YouTube video. Answers 201 with the Track, still importing.
async fn upload(State(backend): State<LocalBackend>, request: Request) -> ApiResult<Response> {
    let content_type = request.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default();
    let track = if content_type.starts_with("multipart/form-data") {
        let multipart = Multipart::from_request(request, &())
            .await
            .map_err(|_| ApiError(Error::new(ErrorCode::noFileUploaded, "No file uploaded")))?;
        let (name, bytes) = file_part(multipart).await?;
        backend.upload(name, bytes.to_vec()).await?
    } else {
        let body = axum::body::to_bytes(request.into_body(), 64 * 1024).await.unwrap_or_default();
        let url = serde_json::from_slice::<Value>(&body).ok().and_then(|b| b.get("url")?.as_str().map(str::to_owned));
        let invalid = || ApiError(Error::new(ErrorCode::invalidYoutubeUrl, akapela_core::INVALID_YOUTUBE_URL_MESSAGE));
        let url = url.filter(|url| akapela_core::youtube_video_id(url).is_some()).ok_or_else(invalid)?;
        backend.import_link(url).await?
    };
    Ok((StatusCode::CREATED, Json(track)).into_response())
}

/// Replaces this Akapela's yt-dlp with the latest release: `{ version }`.
/// Refused where yt-dlp is not the app's to replace, as in a Docker image,
/// where rebuilding the image is still the answer.
pub async fn update_yt_dlp(State(backend): State<LocalBackend>) -> ApiResult<Response> {
    let version = backend.update_yt_dlp().await?;
    Ok(Json(serde_json::json!({ "version": version })).into_response())
}

async fn cover(State(backend): State<LocalBackend>, Path(id): Path<String>, headers: HeaderMap) -> ApiResult<Response> {
    let library = backend.clone();
    let path = tokio::task::spawn_blocking(move || library.library().cover_file(&TrackId(id)))
        .await
        .map_err(|e| ApiError(Error::unexpected(e.to_string())))??;
    files::send_file(&path, cover_content_type(&path.to_string_lossy()), &headers).await
}

/// What the Track page's poster paints below the cover, sampled here so the
/// Web App needs no canvas: `null` without a cover.
async fn poster_field(State(backend): State<LocalBackend>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(backend.poster_field(TrackId(id)).await?).into_response())
}

/// Replaces a Track's cover with a PNG, JPEG or WebP under the `file` field.
async fn replace_cover(
    State(backend): State<LocalBackend>,
    Path(id): Path<String>,
    multipart: Multipart,
) -> ApiResult<Response> {
    let id = TrackId(id);
    backend.track(id.clone()).await?;
    let (_, bytes) = file_part(multipart).await?;
    Ok(Json(backend.replace_cover(id, bytes.to_vec()).await?).into_response())
}

/// Renames a Track: `{ title, artist }`.
async fn details(State(backend): State<LocalBackend>, Path(id): Path<String>, body: Bytes) -> ApiResult<Response> {
    let id = TrackId(id);
    backend.track(id.clone()).await?;
    let details = TrackDetails::parse(&json_body(&body, akapela_core::INVALID_TRACK_DETAILS_MESSAGE)?)?;
    Ok(Json(backend.save_track_details(id, details).await?).into_response())
}

/// Imports a failed Track again. One that found nothing on YouTube takes `{ url }`.
async fn retry(State(backend): State<LocalBackend>, Path(id): Path<String>, body: Bytes) -> ApiResult<Response> {
    let url = serde_json::from_slice::<Value>(&body).ok().and_then(|b| b.get("url")?.as_str().map(str::to_owned));
    Ok(Json(backend.retry_import(TrackId(id), url).await?).into_response())
}
