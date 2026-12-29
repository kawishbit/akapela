//! The Playlist Import routes: the checklist, starting one, and Cancel all.

use akapela_core::api::{ErrorBody, paths, playlist_refusal_status};
use akapela_core::{Backend, Error, LocalBackend, PlaylistImportStart};
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{Value, json};

use crate::json_body;

pub fn routes() -> Router<LocalBackend> {
    Router::new()
        .route(paths::PLAYLIST_IMPORT_PREVIEW, post(preview))
        .route(paths::PLAYLIST_IMPORTS, post(start))
        .route(paths::PLAYLIST_IMPORT_CANCEL, post(cancel))
}

/// A refusal to read a playlist keeps its code and status; anything else
/// about reaching the service answers 502, with its code and its English.
fn refusal(error: Error) -> Response {
    let mut body = ErrorBody::from_error(&error);
    body.status_code = playlist_refusal_status(error.code());
    let status = StatusCode::from_u16(body.status_code).unwrap_or(StatusCode::BAD_GATEWAY);
    (status, Json(body)).into_response()
}

/// The checklist for a Playlist Import: the playlist's name and songs, each
/// saying whether importing it would make a new Track, and what a Separation
/// costs here, for the estimate. `{ url }` in, nothing created.
async fn preview(State(backend): State<LocalBackend>, body: Bytes) -> Response {
    let url = serde_json::from_slice::<Value>(&body).ok().and_then(|b| b.get("url")?.as_str().map(str::to_owned));
    match backend.preview_playlist(url.unwrap_or_default()).await {
        Ok(preview) => Json(preview).into_response(),
        Err(error) => refusal(error),
    }
}

/// Starts a Playlist Import: `{ url, serviceIds, separate? }`, the songs
/// ticked and whether to separate each once imported, which is on unless it
/// is `false`. Answers the Playlist Import's id, the Tracks it created, and
/// the songs it skipped because they are in the Library by now.
async fn start(State(backend): State<LocalBackend>, body: Bytes) -> Response {
    let start = json_body(&body, "serviceIds must list at least one song")
        .map_err(|error| error.0)
        .and_then(|body| PlaylistImportStart::parse(&body));
    match start {
        Ok(start) => match backend.start_playlist_import(start).await {
            Ok(started) => Json(started).into_response(),
            Err(error) => refusal(error),
        },
        Err(error) => refusal(error),
    }
}

/// Cancel all: every queued or running Job of one Playlist Import, each the
/// ordinary way. Tracks that already finished importing stay. Answers how
/// many were cancelled, which is zero once nothing is left to cancel.
async fn cancel(State(backend): State<LocalBackend>, Path(id): Path<String>) -> Response {
    match backend.cancel_playlist_import(id).await {
        Ok(cancelled) => Json(json!({ "cancelled": cancelled })).into_response(),
        Err(error) => crate::ApiError(error).into_response(),
    }
}
