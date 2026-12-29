//! Settings that the Server keeps, for every device on it: `GET` and `PUT /api/settings`.

use akapela_core::api::paths;
use akapela_core::{Backend, LocalBackend, NOTHING_TO_SAVE_MESSAGE, SettingsChanges};
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};

use crate::{ApiResult, json_body};

pub fn routes() -> Router<LocalBackend> {
    Router::new().route(paths::SETTINGS, get(settings).put(save_settings))
}

/// The choices that apply to every Track and every device, the Lyrics
/// Providers this Akapela can offer, and the machine it runs on.
async fn settings(State(backend): State<LocalBackend>) -> ApiResult<Response> {
    Ok(Json(backend.settings().await?).into_response())
}

/// Saves whichever of the choices changed: each is optional, so a control is
/// saved on its own without resending the others.
async fn save_settings(State(backend): State<LocalBackend>, body: Bytes) -> ApiResult<Response> {
    let changes = SettingsChanges::parse(&json_body(&body, NOTHING_TO_SAVE_MESSAGE)?)?;
    Ok(Json(backend.save_settings(changes).await?).into_response())
}
