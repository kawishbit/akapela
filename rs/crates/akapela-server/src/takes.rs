//! A Track's Takes: `GET` lists them, `POST` uploads one just sung; one
//! Take is reviewed with `PUT`, deleted with `DELETE`, and heard at `/audio`.

use akapela_core::{
    Backend, Error, ErrorCode, INVALID_TAKE_META_MESSAGE, INVALID_TAKE_REVIEW_MESSAGE, LocalBackend, TakeId,
    TakeReviewUpdate, TakeUploadMeta, TrackId,
};
use axum::extract::{DefaultBodyLimit, Multipart, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::{ApiError, ApiResult};

/// Room for a long Take: 44.1 kHz stereo float is about 21 MB a minute.
const MAX_TAKE_BYTES: usize = 1024 * 1024 * 1024;

pub fn routes() -> Router<LocalBackend> {
    Router::new()
        .route("/api/tracks/{id}/takes", get(list).post(upload).layer(DefaultBodyLimit::max(MAX_TAKE_BYTES)))
        .route("/api/tracks/{id}/takes/{take_id}", axum::routing::put(review).delete(delete))
        .route("/api/tracks/{id}/takes/{take_id}/audio", get(audio))
}

/// Saves the Review screen's settings. A tempo other than the Take's own is `tempoLocked`.
async fn review(
    State(backend): State<LocalBackend>,
    Path((id, take_id)): Path<(String, String)>,
    body: Option<Json<Value>>,
) -> ApiResult<Response> {
    let (id, take_id) = (TrackId(id), TakeId(take_id));
    backend.library().take(&id, &take_id)?;
    let body = body.map(|Json(body)| body).ok_or_else(|| ApiError(Error::invalid(INVALID_TAKE_REVIEW_MESSAGE)))?;
    let update = TakeReviewUpdate::parse(&body)?;
    Ok(Json(backend.update_take_review(id, take_id, update).await?).into_response())
}

/// Deletes a Take and every Mix rendered from it. Answers 204.
async fn delete(
    State(backend): State<LocalBackend>,
    Path((id, take_id)): Path<(String, String)>,
) -> ApiResult<Response> {
    backend.delete_take(TrackId(id), TakeId(take_id)).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// A Take's dry vocal WAV, range-enabled like the Backing Track.
async fn audio(
    State(backend): State<LocalBackend>,
    Path((id, take_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let library = backend.library();
    let take = library.take(&TrackId(id), &TakeId(take_id))?;
    crate::files::send_file(&library.take_path(&take), "audio/wav", &headers).await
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
