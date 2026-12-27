//! Presets: `GET /api/presets`, `POST /api/presets`, `DELETE /api/presets/{id}`.

use akapela_core::api::paths;
use akapela_core::{Backend, INVALID_PRESET_MESSAGE, LocalBackend, PresetCreate};
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get};
use axum::{Json, Router};

use crate::{ApiResult, json_body};

pub fn routes() -> Router<LocalBackend> {
    Router::new().route(paths::PRESETS, get(list).post(create)).route(paths::PRESET, delete(remove))
}

async fn list(State(backend): State<LocalBackend>) -> ApiResult<Response> {
    Ok(Json(backend.presets().await?).into_response())
}

/// Saves `{ name, adjustments }`; answers 201 with the Preset.
async fn create(State(backend): State<LocalBackend>, body: Bytes) -> ApiResult<Response> {
    let input = PresetCreate::parse(&json_body(&body, INVALID_PRESET_MESSAGE)?)?;
    Ok((StatusCode::CREATED, Json(backend.create_preset(input).await?)).into_response())
}

async fn remove(State(backend): State<LocalBackend>, Path(id): Path<String>) -> ApiResult<Response> {
    backend.delete_preset(id).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
