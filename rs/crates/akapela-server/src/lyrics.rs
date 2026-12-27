//! The Lyrics and Song routes: a Track's Lyrics, where they come from, the
//! Song it represents, its Lyrics Offset, and the default provider for new
//! Tracks.

use akapela_core::api::paths;
use akapela_core::{
    Backend, INVALID_LYRICS_OFFSET_MESSAGE, INVALID_LYRICS_PROVIDER_MESSAGE, INVALID_MANUAL_LYRICS_MESSAGE,
    INVALID_SONG_MESSAGE, LocalBackend, LyricsFetch, LyricsProviderName, SongGuess, TrackId, parse_lyrics_offset,
    parse_song,
};
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::Value;

use crate::{ApiError, ApiResult, json_body};

pub fn routes() -> Router<LocalBackend> {
    Router::new()
        .route("/api/tracks/{id}/lyrics", get(lyrics).post(fetch).put(save_manual))
        .route("/api/tracks/{id}/lyrics-offset", put(save_offset))
        .route("/api/tracks/{id}/songs", get(songs))
        .route("/api/tracks/{id}/song", put(confirm_song))
        .route(paths::SETTINGS, get(settings).put(save_settings))
}

/// A body that may be empty, read as `{}`.
fn optional_body(body: &Bytes, invalid_message: &str) -> ApiResult<Value> {
    if body.iter().all(u8::is_ascii_whitespace) {
        Ok(Value::Object(Default::default()))
    } else {
        json_body(body, invalid_message)
    }
}

/// The Track's Lyrics, or `null` when it has none.
async fn lyrics(State(backend): State<LocalBackend>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(backend.lyrics(TrackId(id)).await?).into_response())
}

/// Fetches the Track's Lyrics: `{ provider }` to look somewhere else from
/// now on, or an empty body to ask its own provider again. Lyrics the singer
/// typed are only replaced when the body says `overwriteManual`.
async fn fetch(State(backend): State<LocalBackend>, Path(id): Path<String>, body: Bytes) -> ApiResult<Response> {
    let body = optional_body(&body, INVALID_LYRICS_PROVIDER_MESSAGE)?;
    let provider = match body.get("provider") {
        None | Some(Value::Null) => None,
        Some(name) => Some(LyricsProviderName::parse_value(name)?),
    };
    let overwrite_manual = body.get("overwriteManual") == Some(&Value::Bool(true));
    Ok(Json(backend.fetch_lyrics(TrackId(id), LyricsFetch { provider, overwrite_manual }).await?).into_response())
}

/// Puts the Lyrics the singer typed on the Track: `{ text }`, one line per line sung.
async fn save_manual(State(backend): State<LocalBackend>, Path(id): Path<String>, body: Bytes) -> ApiResult<Response> {
    let id = TrackId(id);
    backend.track(id.clone()).await?;
    let body = json_body(&body, INVALID_MANUAL_LYRICS_MESSAGE)?;
    let text = akapela_core::parse_manual_lyrics_text(body.get("text").unwrap_or(&Value::Null))
        .map(|_| body["text"].as_str().unwrap_or_default().to_owned())?;
    Ok(Json(backend.save_manual_lyrics(id, text).await?).into_response())
}

/// Saves the Lyrics Offset: `{ offsetMs }`, a whole tenth of a second.
async fn save_offset(State(backend): State<LocalBackend>, Path(id): Path<String>, body: Bytes) -> ApiResult<Response> {
    let id = TrackId(id);
    backend.track(id.clone()).await?;
    let body = json_body(&body, INVALID_LYRICS_OFFSET_MESSAGE)?;
    let offset_ms = parse_lyrics_offset(body.get("offsetMs").unwrap_or(&Value::Null))?;
    Ok(Json(backend.save_lyrics_offset(id, offset_ms).await?).into_response())
}

#[derive(Deserialize)]
struct SongsQuery {
    #[serde(default)]
    artist: String,
    #[serde(default)]
    title: String,
}

/// The Songs this Track might be: guessed from its title, or `?artist=&title=`
/// for what the singer typed. The guess that found them comes back with them.
async fn songs(
    State(backend): State<LocalBackend>,
    Path(id): Path<String>,
    Query(query): Query<SongsQuery>,
) -> ApiResult<Response> {
    let guess = SongGuess { artist: query.artist, title: query.title };
    Ok(Json(backend.search_songs(TrackId(id), guess).await?).into_response())
}

/// Confirms the Song the Track represents, tapped from the matches or typed,
/// and fetches its Lyrics. A Song another Track has is refused, naming it.
async fn confirm_song(State(backend): State<LocalBackend>, Path(id): Path<String>, body: Bytes) -> ApiResult<Response> {
    let id = TrackId(id);
    backend.track(id.clone()).await?;
    let body = json_body(&body, INVALID_SONG_MESSAGE)?;
    let song = parse_song(&body)?;
    let overwrite_manual = body.get("overwriteManual") == Some(&Value::Bool(true));
    Ok(Json(backend.confirm_song(id, song, overwrite_manual).await?).into_response())
}

/// The Lyrics settings: the provider new Tracks start on, and those on offer.
async fn settings(State(backend): State<LocalBackend>) -> ApiResult<Response> {
    Ok(Json(backend.lyrics_settings().await?).into_response())
}

/// Saves `{ defaultLyricsProvider }`.
async fn save_settings(State(backend): State<LocalBackend>, body: Bytes) -> ApiResult<Response> {
    let body = json_body(&body, INVALID_LYRICS_PROVIDER_MESSAGE)?;
    let name =
        LyricsProviderName::parse_value(body.get("defaultLyricsProvider").unwrap_or(&Value::Null)).map_err(ApiError)?;
    Ok(Json(backend.set_default_lyrics_provider(name).await?).into_response())
}
