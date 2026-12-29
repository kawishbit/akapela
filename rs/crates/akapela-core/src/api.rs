//! The HTTP API between a Server and its clients: paths, the shapes that
//! cross the wire, and refusals. The Server's routes and the Remote backend
//! both use these, so the two cannot drift apart.

use serde::{Deserialize, Serialize};

use crate::{CodedFailure, Error, ErrorCode};

/// The app name a Server answers `/api/version` with, which is how a client
/// tells an Akapela from any other web server at that address.
pub const APP_NAME: &str = "akapela";

/// This build's Release.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionInfo {
    pub app: String,
    pub version: String,
}

impl VersionInfo {
    pub fn this_build() -> VersionInfo {
        VersionInfo { app: APP_NAME.into(), version: VERSION.into() }
    }
}

/// A refused request as the Nuxt Server sent it: the English `statusMessage`
/// for logs and anyone calling by hand, and the code and its parameters in
/// `data`, which is what a client puts into the singer's Language.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorBody {
    pub status_code: u16,
    pub status_message: String,
    pub data: CodedFailure,
}

impl ErrorBody {
    pub fn from_error(error: &Error) -> ErrorBody {
        ErrorBody {
            status_code: error.code().http_status(),
            status_message: error.message.clone(),
            data: error.failure.clone(),
        }
    }

    pub fn into_error(self) -> Error {
        Error::coded(self.data, self.status_message)
    }
}

/// The refusals reading a playlist answers with a status of their own.
/// Anything else about reaching the service is the service's trouble, not
/// the request's, and is answered 502 with its code and its English.
pub fn playlist_refusal_status(code: ErrorCode) -> u16 {
    use ErrorCode::*;
    match code {
        invalidPlaylistLink
        | unsupportedYoutubeList
        | invalidRequest
        | playlistNotFound
        | playlistTooLong
        | playlistUnreadable => code.http_status(),
        _ => 502,
    }
}

impl ErrorCode {
    /// The status a refusal with this code is sent with.
    pub fn http_status(self) -> u16 {
        use ErrorCode::*;
        match self {
            trackNotFound | takeNotFound | mixNotFound | presetNotFound | jobNotFound | queueEntryGone
            | fileNotFound | sourceNotFound | playlistNotFound | mixNotReady | memoNotFound | memoNotExported
            | memoPresetNotFound => 404,
            alreadySeparating
            | notRetryable
            | jobFinished
            | jobTargetGone
            | noStems
            | trackNotImported
            | coverWhileImporting
            | presetNameTaken
            | presetBuiltIn
            | memoPresetNameTaken
            | memoPresetBuiltIn
            | manualLyricsOverwrite
            | songInLibrary
            | restoreNeedsConfirmation
            | ytDlpNotManaged
            | youtubeLinkNeeded => 409,
            coverTooLarge => 413,
            playlistTooLong => 422,
            unsupportedUpload | unsupportedCover => 415,
            unexpected | diskFull | toolMissing | jsRuntimeMissing | jsRuntimeFailed | ytDlpFailed
            | modelDownloadFailed => 500,
            lyricsProviderUnreachable | ytDlpDownloadFailed | playlistUnreadable => 502,
            lyricsProviderUnavailable => 503,
            _ => 400,
        }
    }
}

/// Where each resource lives on a Server, relative to its origin.
pub mod paths {
    pub const VERSION: &str = "/api/version";
    pub const TRACKS: &str = "/api/tracks";

    pub fn track(id: &str) -> String {
        format!("/api/tracks/{id}")
    }

    pub fn track_adjustments(id: &str) -> String {
        format!("/api/tracks/{id}/adjustments")
    }

    pub fn track_takes(id: &str) -> String {
        format!("/api/tracks/{id}/takes")
    }

    pub fn track_take(id: &str, take_id: &str) -> String {
        format!("/api/tracks/{id}/takes/{take_id}")
    }

    pub fn track_take_audio(id: &str, take_id: &str) -> String {
        format!("/api/tracks/{id}/takes/{take_id}/audio")
    }

    pub fn take_mixes(id: &str, take_id: &str) -> String {
        format!("/api/tracks/{id}/takes/{take_id}/mixes")
    }

    pub fn take_mix(id: &str, take_id: &str, mix_id: &str) -> String {
        format!("/api/tracks/{id}/takes/{take_id}/mixes/{mix_id}")
    }

    pub fn take_mix_retry(id: &str, take_id: &str, mix_id: &str) -> String {
        format!("/api/tracks/{id}/takes/{take_id}/mixes/{mix_id}/retry")
    }

    /// A Mix's MP3, or with `wav` its WAV, for playing and downloading.
    pub fn take_mix_audio(id: &str, take_id: &str, mix_id: &str, wav: bool) -> String {
        let format = if wav { "?format=wav" } else { "" };
        format!("/api/tracks/{id}/takes/{take_id}/mixes/{mix_id}/audio{format}")
    }

    pub fn track_lyrics(id: &str) -> String {
        format!("/api/tracks/{id}/lyrics")
    }

    pub fn track_lyrics_offset(id: &str) -> String {
        format!("/api/tracks/{id}/lyrics-offset")
    }

    pub fn track_songs(id: &str) -> String {
        format!("/api/tracks/{id}/songs")
    }

    pub fn track_song(id: &str) -> String {
        format!("/api/tracks/{id}/song")
    }

    pub const SETTINGS: &str = "/api/settings";
    pub const BACKUP: &str = "/api/backup";
    pub const BACKUP_RESTORE: &str = "/api/backup/restore";
    /// Replaces this Akapela's yt-dlp with the latest release.
    pub const TOOLS_YT_DLP: &str = "/api/tools/yt-dlp";

    pub fn track_backing(id: &str) -> String {
        format!("/api/tracks/{id}/backing")
    }

    pub const TRACK_COVER: &str = "/api/tracks/{id}/cover";
    pub const TRACK_DETAILS: &str = "/api/tracks/{id}/details";
    pub const TRACK_RETRY: &str = "/api/tracks/{id}/retry";
    pub const TRACK_POSTER_FIELD: &str = "/api/tracks/{id}/poster-field";

    pub const PRESETS: &str = "/api/presets";
    pub const PRESET: &str = "/api/presets/{id}";

    pub const JOBS: &str = "/api/jobs";
    pub const JOBS_BUSY: &str = "/api/jobs/busy";
    pub const JOBS_CLEAR: &str = "/api/jobs/clear";
    /// The routes naming one Job, as the Server matches them; `with_id` fills them in.
    pub const JOB: &str = "/api/jobs/{id}";
    pub const JOB_CANCEL: &str = "/api/jobs/{id}/cancel";
    pub const JOB_RETRY: &str = "/api/jobs/{id}/retry";

    /// The checklist for a Playlist Import: `{ url }` in, nothing created.
    pub const PLAYLIST_IMPORT_PREVIEW: &str = "/api/playlist-imports/preview";
    /// Starts a Playlist Import: `{ url, serviceIds, separate? }`.
    pub const PLAYLIST_IMPORTS: &str = "/api/playlist-imports";
    /// Cancel all: every unfinished Job of one Playlist Import.
    pub const PLAYLIST_IMPORT_CANCEL: &str = "/api/playlist-imports/{id}/cancel";

    /// The Queue, first up first; `POST` appends `{ trackId, singerName? }`.
    pub const QUEUE: &str = "/api/queue";
    pub const QUEUE_CLEAR: &str = "/api/queue/clear";
    /// One entry: `DELETE` takes it out, `PATCH { singerName }` renames it.
    pub const QUEUE_ENTRY: &str = "/api/queue/{id}";
    /// Moves an entry: `{ index }`, counted from the top.
    pub const QUEUE_MOVE: &str = "/api/queue/{id}/move";
    pub const QUEUE_PLAY_NEXT: &str = "/api/queue/{id}/play-next";

    /// A route pattern with its `{id}` filled in.
    /// Memos: `GET ?q=` lists them, newest first; `POST` keeps a recording (multipart `file` and `meta`).
    pub const MEMOS: &str = "/api/memos";
    pub const MEMO: &str = "/api/memos/{id}";
    /// The dry recording.
    pub const MEMO_AUDIO: &str = "/api/memos/{id}/audio";
    /// `POST { format? }` asks for an export; `GET` downloads the latest.
    pub const MEMO_EXPORT: &str = "/api/memos/{id}/export";
    pub const MEMO_PRESETS: &str = "/api/memo-presets";
    pub const MEMO_PRESET: &str = "/api/memo-presets/{id}";

    pub fn with_id(pattern: &str, id: &str) -> String {
        pattern.replace("{id}", id)
    }
}

/// Whether a Track's title or artist contains `query`, ignoring case: the
/// Library's search box, and the Server's `?q=`.
pub fn track_matches(track: &crate::Track, query: &str) -> bool {
    let needle = query.trim().to_lowercase();
    needle.is_empty()
        || track.title.to_lowercase().contains(&needle)
        || track.artist.as_deref().is_some_and(|artist| artist.to_lowercase().contains(&needle))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_round_trips_with_its_code_and_parameters() {
        let error = Error::coded(CodedFailure::new(ErrorCode::coverTooLarge).with("megabytes", 10), "Cover too large");
        let body = ErrorBody::from_error(&error);
        let wire = serde_json::to_value(&body).unwrap();
        assert_eq!(
            wire,
            serde_json::json!({
                "statusCode": 413,
                "statusMessage": "Cover too large",
                "data": { "code": "coverTooLarge", "params": { "megabytes": 10 } }
            })
        );
        assert_eq!(serde_json::from_value::<ErrorBody>(wire).unwrap().into_error(), error);
    }

    #[test]
    fn this_build_is_the_release_the_nuxt_app_was() {
        let nuxt = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../package.json");
        if let Ok(package) = std::fs::read_to_string(nuxt) {
            let package: serde_json::Value = serde_json::from_str(&package).unwrap();
            assert_eq!(package["version"], VERSION, "rs/Cargo.toml's workspace version follows package.json");
        }
    }
}
