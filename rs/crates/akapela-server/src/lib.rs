//! The Server's HTTP API, over one Library. Each route is a thin layer over
//! the core: it reads the request with the core's parsers, calls
//! `LocalBackend`, and answers with the core's types, so a Remote backend
//! reads back exactly what the Local one returns.

mod backup;
pub mod files;
mod jobs;
mod lyrics;
mod memos;
mod mixes;
mod playlist_imports;
mod presets;
mod queue;
mod settings;
mod takes;
mod tracks;

use akapela_core::api::{ErrorBody, VersionInfo, paths};
use akapela_core::{Adjustments, AudioFormat, Backend, Error, LocalBackend, TrackId};
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::Value;

/// A refusal, sent in the Nuxt Server's shape: the English `statusMessage`
/// and `data: { code, params }`.
#[derive(Debug)]
pub struct ApiError(pub Error);

impl From<Error> for ApiError {
    fn from(error: Error) -> ApiError {
        ApiError(error)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = ErrorBody::from_error(&self.0);
        let status = StatusCode::from_u16(body.status_code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        (status, Json(body)).into_response()
    }
}

pub use backup::AfterRestore;

type ApiResult<T> = Result<T, ApiError>;

/// Every route, over `backend`.
pub fn router(backend: LocalBackend) -> Router {
    Router::new()
        .route(paths::VERSION, get(version))
        .route(paths::TRACKS, get(tracks))
        .route("/api/tracks/{id}", get(track).delete(delete_track))
        .route("/api/tracks/{id}/adjustments", axum::routing::put(set_adjustments))
        .route("/api/tracks/{id}/backing", get(backing))
        .merge(backup::routes())
        .merge(jobs::routes())
        .merge(lyrics::routes())
        .merge(memos::routes())
        .merge(mixes::routes())
        .merge(playlist_imports::routes())
        .merge(presets::routes())
        .merge(queue::routes())
        .merge(settings::routes())
        .merge(takes::routes())
        .merge(tracks::routes())
        .with_state(backend)
}

/// Also serves the Web App built into `dir` (`scripts/build-web.sh`): its
/// files, and its page for any other path that is not the API. Every answer
/// carries COOP/COEP, so the page is cross-origin isolated, which its shared
/// memory needs.
pub fn with_web(router: Router, dir: &std::path::Path) -> Router {
    use axum::http::{HeaderName, HeaderValue};
    use tower_http::services::{ServeDir, ServeFile};
    use tower_http::set_header::SetResponseHeaderLayer;

    let page = ServeDir::new(dir).fallback(ServeFile::new(dir.join("index.html")));
    router
        .route("/api/{*rest}", axum::routing::any(|| async { StatusCode::NOT_FOUND }))
        .fallback_service(page)
        .layer(SetResponseHeaderLayer::overriding(
            HeaderName::from_static("cross-origin-opener-policy"),
            HeaderValue::from_static("same-origin"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            HeaderName::from_static("cross-origin-embedder-policy"),
            HeaderValue::from_static("require-corp"),
        ))
}

/// A JSON body, or a refusal saying what the route needed instead.
fn json_body(body: &Bytes, invalid_message: &str) -> ApiResult<Value> {
    serde_json::from_slice(body).map_err(|_| ApiError(Error::invalid(invalid_message)))
}

/// Which app this is, and which Release: what a Connected App asks before it
/// loads anything. Cheap on purpose; it touches nothing.
async fn version() -> Json<VersionInfo> {
    Json(VersionInfo::this_build())
}

#[derive(Deserialize)]
struct TracksQuery {
    #[serde(default)]
    q: String,
}

/// The library: every Track, newest first. `?q=` narrows by title or artist.
async fn tracks(State(backend): State<LocalBackend>, Query(query): Query<TracksQuery>) -> ApiResult<Response> {
    Ok(Json(backend.tracks(query.q).await?).into_response())
}

/// One Track, with its import and Separation Jobs, as the Library lists it.
async fn track(State(backend): State<LocalBackend>, Path(id): Path<String>) -> ApiResult<Response> {
    let track = tokio::task::spawn_blocking(move || backend.library().track_with_job(&TrackId(id)))
        .await
        .map_err(|e| ApiError(Error::unexpected(e.to_string())))??;
    Ok(Json(track).into_response())
}

/// Removes a Track: its rows and every file under its directory.
async fn delete_track(State(backend): State<LocalBackend>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    backend.delete_track(TrackId(id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Saves the Adjustments last used on a Track. The body is the whole parameter object.
async fn set_adjustments(
    State(backend): State<LocalBackend>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<Response> {
    let id = TrackId(id);
    backend.track(id.clone()).await?;
    let adjustments = Adjustments::parse(&json_body(&body, akapela_core::INVALID_ADJUSTMENTS_MESSAGE)?)?;
    Ok(Json(backend.set_adjustments(id, adjustments).await?).into_response())
}

/// The Backing Track's master, in whichever Audio Format it was stored.
async fn backing(
    State(backend): State<LocalBackend>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let id = TrackId(id);
    backend.track(id.clone()).await?;
    let dir = backend.library().track_dir(&id);
    for format in AudioFormat::ALL {
        let path = dir.join(format!("backing.{}", format.as_str()));
        if path.exists() {
            return files::send_file(&path, content_type(*format), &headers).await;
        }
    }
    Err(ApiError(Error::new(akapela_core::ErrorCode::fileNotFound, "File not found")))
}

fn content_type(format: AudioFormat) -> &'static str {
    match format {
        AudioFormat::Wav => "audio/wav",
        AudioFormat::Flac => "audio/flac",
        AudioFormat::Mp3 => "audio/mpeg",
    }
}
