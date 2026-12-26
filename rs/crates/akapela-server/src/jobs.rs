//! The Jobs routes: the Jobs page's list, and what the singer can do to a Job.

use akapela_core::api::paths;
use akapela_core::{Backend, LocalBackend};
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};

use crate::{ApiResult, json_body};

pub fn routes() -> Router<LocalBackend> {
    Router::new()
        .route(paths::JOBS, get(list).post(enqueue))
        .route(paths::JOBS_BUSY, get(busy))
        .route(paths::JOBS_CLEAR, post(clear))
        .route(paths::JOB, get(job))
        .route(paths::JOB_CANCEL, post(cancel))
        .route(paths::JOB_RETRY, post(retry))
}

/// Every Job worth a row on the Jobs page, each named by its Track (and, for a Mix, its Take).
async fn list(State(backend): State<LocalBackend>) -> ApiResult<Response> {
    Ok(Json(backend.list_jobs().await?).into_response())
}

/// Queues a Job by type. What tests and tools use; the app's own Jobs are queued by what starts them.
async fn enqueue(State(backend): State<LocalBackend>, body: Bytes) -> ApiResult<Response> {
    let body = json_body(&body, "Unknown job type")?;
    let job_type = body.get("type").and_then(Value::as_str).unwrap_or_default().to_owned();
    let target = body.get("targetId").and_then(Value::as_str).map(str::to_owned);
    Ok((StatusCode::CREATED, Json(backend.enqueue_job(job_type, target).await?)).into_response())
}

async fn job(State(backend): State<LocalBackend>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(backend.job(id).await?).into_response())
}

/// Stops a Job, and puts whatever it was working on back the way it was before it was asked for.
async fn cancel(State(backend): State<LocalBackend>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(backend.cancel_job(id).await?).into_response())
}

/// Asks again for what a failed Job was doing. Answers with the new Job; the failed one keeps its error.
async fn retry(State(backend): State<LocalBackend>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(backend.retry_job(id).await?).into_response())
}

/// Clears finished Jobs off the Jobs page, keeping any failure a Track still shows the error of.
async fn clear(State(backend): State<LocalBackend>) -> ApiResult<Response> {
    Ok(Json(json!({ "cleared": backend.clear_finished_jobs().await? })).into_response())
}

/// Whether anything is queued or running: what a Desktop App asks before it
/// restarts into an Update, since restarting mid-Separation starts it over.
async fn busy(State(backend): State<LocalBackend>) -> ApiResult<Response> {
    Ok(Json(json!({ "busy": backend.jobs_busy().await? })).into_response())
}
