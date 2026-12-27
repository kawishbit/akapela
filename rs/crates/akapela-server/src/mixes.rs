//! A Take's Mixes: `GET` lists them, `POST` asks for one; one Mix is
//! deleted with `DELETE`, rendered again with `/retry`, and heard or
//! downloaded at `/audio` (`?format=wav` for its WAV).

use akapela_core::{Backend, Error, INVALID_MIX_REQUEST_MESSAGE, LocalBackend, MixRequest, TakeId, TrackId};
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;

use crate::{ApiError, ApiResult, json_body};

pub fn routes() -> Router<LocalBackend> {
    Router::new()
        .route("/api/tracks/{id}/takes/{take_id}/mixes", get(list).post(request))
        .route("/api/tracks/{id}/takes/{take_id}/mixes/{mix_id}", axum::routing::delete(delete))
        .route("/api/tracks/{id}/takes/{take_id}/mixes/{mix_id}/retry", post(retry))
        .route("/api/tracks/{id}/takes/{take_id}/mixes/{mix_id}/audio", get(audio))
}

/// Every Mix of a Take, newest first, each with its render Job.
async fn list(State(backend): State<LocalBackend>, Path((id, take_id)): Path<(String, String)>) -> ApiResult<Response> {
    Ok(Json(backend.mixes(TrackId(id), TakeId(take_id)).await?).into_response())
}

/// Asks for a Mix. The Take's tempo travels along; a request naming another
/// is refused as `tempoLocked`, and Stems on a Track without them as
/// `noStems`. Answers 201 with the Mix and its queued render Job.
async fn request(
    State(backend): State<LocalBackend>,
    Path((id, take_id)): Path<(String, String)>,
    body: Bytes,
) -> ApiResult<Response> {
    let (id, take_id) = (TrackId(id), TakeId(take_id));
    backend.library().take(&id, &take_id)?;
    let request = MixRequest::parse(&json_body(&body, INVALID_MIX_REQUEST_MESSAGE)?)?;
    Ok((StatusCode::CREATED, Json(backend.request_mix(id, take_id, request).await?)).into_response())
}

/// Renders a Mix whose render failed again, on the same Mix.
async fn retry(
    State(backend): State<LocalBackend>,
    Path((id, take_id, mix_id)): Path<(String, String, String)>,
) -> ApiResult<Response> {
    Ok(Json(backend.retry_mix(TrackId(id), TakeId(take_id), mix_id).await?).into_response())
}

/// Removes a Mix: its row, and its files once rendered. Answers 204.
async fn delete(
    State(backend): State<LocalBackend>,
    Path((id, take_id, mix_id)): Path<(String, String, String)>,
) -> ApiResult<Response> {
    backend.delete_mix(TrackId(id), TakeId(take_id), mix_id).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Deserialize)]
struct AudioQuery {
    format: Option<String>,
}

/// A Mix's MP3, or its WAV under `?format=wav`. A 404 covers both "no such
/// Mix" and "that file was never rendered for it".
async fn audio(
    State(backend): State<LocalBackend>,
    Path((id, take_id, mix_id)): Path<(String, String, String)>,
    Query(query): Query<AudioQuery>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let wav = query.format.as_deref() == Some("wav");
    let path =
        tokio::task::spawn_blocking(move || backend.library().mix_file(&TrackId(id), &TakeId(take_id), &mix_id, wav))
            .await
            .map_err(|e| ApiError(Error::unexpected(e.to_string())))??;
    crate::files::send_file(&path, if wav { "audio/wav" } else { "audio/mpeg" }, &headers).await
}
