//! The Queue routes: one Queue per install, shared by every device using it.

use akapela_core::api::paths;
use akapela_core::{Backend, LocalBackend, parse_queue_add, parse_queue_move, singer_name_field};
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use serde_json::{Value, json};

use crate::{ApiResult, json_body};

pub fn routes() -> Router<LocalBackend> {
    Router::new()
        .route(paths::QUEUE, get(list).post(add))
        .route(paths::QUEUE_CLEAR, post(clear))
        .route(paths::QUEUE_ENTRY, patch(rename).delete(remove))
        .route(paths::QUEUE_MOVE, post(move_entry))
        .route(paths::QUEUE_PLAY_NEXT, post(play_next))
}

/// The Queue, first up first, each entry with what its row renders.
async fn list(State(backend): State<LocalBackend>) -> ApiResult<Response> {
    Ok(Json(backend.queue().await?).into_response())
}

/// Appends an entry: a Track, and optionally who will sing it. A Track that
/// is separating can be queued, but one that has not imported cannot.
async fn add(State(backend): State<LocalBackend>, body: Bytes) -> ApiResult<Response> {
    let (track_id, singer_name) = parse_queue_add(&json_body(&body, "Say which Track to queue")?)?;
    let entry = backend.add_to_queue(track_id, singer_name).await?;
    Ok((StatusCode::CREATED, Json(entry)).into_response())
}

/// Empties the Queue.
async fn clear(State(backend): State<LocalBackend>) -> ApiResult<Response> {
    Ok(Json(json!({ "cleared": backend.clear_queue().await? })).into_response())
}

/// Takes one entry out of the Queue.
async fn remove(State(backend): State<LocalBackend>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    backend.remove_queue_entry(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Changes who is singing an entry. Blank clears it.
async fn rename(State(backend): State<LocalBackend>, Path(id): Path<String>, body: Bytes) -> ApiResult<Response> {
    let body = if body.is_empty() { Value::Null } else { json_body(&body, "A singer's name is text")? };
    let singer_name = singer_name_field(&body)?;
    Ok(Json(backend.rename_queue_entry(id, singer_name).await?).into_response())
}

/// Moves an entry to a new place, counted from the top.
async fn move_entry(State(backend): State<LocalBackend>, Path(id): Path<String>, body: Bytes) -> ApiResult<Response> {
    let index = parse_queue_move(&json_body(&body, "Say where in the Queue to move it")?)?;
    Ok(Json(backend.move_queue_entry(id, index).await?).into_response())
}

/// Moves an entry to the top.
async fn play_next(State(backend): State<LocalBackend>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(backend.play_queue_entry_next(id).await?).into_response())
}
