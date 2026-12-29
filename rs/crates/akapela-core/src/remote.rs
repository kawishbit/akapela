//! A Server over HTTP: what a Connected App and the Web App talk to.

use reqwest::{Client, Method, RequestBuilder, Response};
use serde::de::DeserializeOwned;

#[cfg(feature = "local")]
use crate::Audio;
use crate::api::{ErrorBody, VersionInfo, paths};
use crate::{
    Adjustments, Backend, Error, Job, JobListEntry, NewTake, Result, Take, TakeId, TakeReviewUpdate, Track,
    TrackDetails, TrackId, TrackWithJob,
};

#[derive(Clone)]
pub struct RemoteBackend {
    /// The Server's origin, such as `http://192.168.1.20:3000`, with no trailing slash.
    origin: String,
    client: Client,
}

impl PartialEq for RemoteBackend {
    fn eq(&self, other: &Self) -> bool {
        self.origin == other.origin
    }
}

impl RemoteBackend {
    pub fn new(origin: impl Into<String>) -> RemoteBackend {
        let origin = origin.into().trim_end_matches('/').to_owned();
        RemoteBackend { origin, client: Client::new() }
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }

    /// Which app and Release answers at this origin.
    pub async fn version(&self) -> Result<VersionInfo> {
        self.json(self.request(Method::GET, paths::VERSION)).await
    }

    /// One of a Track's audio files as the Server stores it, undecoded: the
    /// Web App decodes with the browser's own decoder.
    pub async fn audio_file(&self, id: &TrackId, file: crate::TrackAudioFile) -> Result<Vec<u8>> {
        let response = self.send(self.request(Method::GET, &file.path(&id.0))).await?;
        let bytes = response
            .bytes()
            .await
            .map_err(|error| Error::unexpected(format!("The Backing Track did not arrive whole: {error}")))?;
        Ok(bytes.to_vec())
    }

    /// A Memo's dry recording as the Server stores it, undecoded.
    pub async fn memo_file(&self, id: &str) -> Result<Vec<u8>> {
        let response = self.send(self.request(Method::GET, &paths::with_id(paths::MEMO_AUDIO, id))).await?;
        let bytes = response
            .bytes()
            .await
            .map_err(|error| Error::unexpected(format!("The Memo did not arrive whole: {error}")))?;
        Ok(bytes.to_vec())
    }

    /// A Take's dry vocal WAV as the Server stores it, undecoded.
    pub async fn take_audio(&self, id: &TrackId, take_id: &TakeId) -> Result<Vec<u8>> {
        let response = self.send(self.request(Method::GET, &paths::track_take_audio(&id.0, &take_id.0))).await?;
        let bytes = response
            .bytes()
            .await
            .map_err(|error| Error::unexpected(format!("The Take did not arrive whole: {error}")))?;
        Ok(bytes.to_vec())
    }

    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.client.request(method, format!("{}{path}", self.origin))
    }

    /// Sends a request, turning a refusal into the core Error it was raised as.
    async fn send(&self, request: RequestBuilder) -> Result<Response> {
        let response = request
            .send()
            .await
            .map_err(|error| Error::unexpected(format!("Could not reach the Server at {}: {error}", self.origin)))?;
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        Err(match serde_json::from_str::<ErrorBody>(&text) {
            Ok(body) => body.into_error(),
            Err(_) => Error::unexpected(format!("The Server answered {status}: {text}")),
        })
    }

    async fn json<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<T> {
        let response = self.send(request).await?;
        response.json().await.map_err(|error| Error::unexpected(format!("The Server's answer was unreadable: {error}")))
    }
}

impl Backend for RemoteBackend {
    async fn tracks(&self, query: String) -> Result<Vec<TrackWithJob>> {
        let request = self.request(Method::GET, paths::TRACKS);
        let request = if query.trim().is_empty() { request } else { request.query(&[("q", query)]) };
        self.json(request).await
    }

    async fn track(&self, id: TrackId) -> Result<Track> {
        self.json(self.request(Method::GET, &paths::track(&id.0))).await
    }

    async fn delete_track(&self, id: TrackId) -> Result<()> {
        self.send(self.request(Method::DELETE, &paths::track(&id.0))).await.map(|_| ())
    }

    async fn set_adjustments(&self, id: TrackId, adjustments: Adjustments) -> Result<Track> {
        self.json(self.request(Method::PUT, &paths::track_adjustments(&id.0)).json(&adjustments)).await
    }

    async fn takes(&self, id: TrackId) -> Result<Vec<Take>> {
        self.json(self.request(Method::GET, &paths::track_takes(&id.0))).await
    }

    async fn upload(&self, file_name: String, bytes: Vec<u8>) -> Result<TrackWithJob> {
        let part = reqwest::multipart::Part::bytes(bytes).file_name(file_name);
        let form = reqwest::multipart::Form::new().part("file", part);
        self.json(self.request(Method::POST, paths::TRACKS).multipart(form)).await
    }

    async fn save_track_details(&self, id: TrackId, details: TrackDetails) -> Result<TrackWithJob> {
        let path = paths::with_id(paths::TRACK_DETAILS, &id.0);
        self.json(self.request(Method::PUT, &path).json(&details)).await
    }

    async fn replace_cover(&self, id: TrackId, bytes: Vec<u8>) -> Result<TrackWithJob> {
        let form =
            reqwest::multipart::Form::new().part("file", reqwest::multipart::Part::bytes(bytes).file_name("cover"));
        self.json(self.request(Method::PUT, &paths::with_id(paths::TRACK_COVER, &id.0)).multipart(form)).await
    }

    async fn track_with_job(&self, id: TrackId) -> Result<TrackWithJob> {
        self.json(self.request(Method::GET, &paths::track(&id.0))).await
    }

    async fn presets(&self) -> Result<Vec<crate::Preset>> {
        self.json(self.request(Method::GET, paths::PRESETS)).await
    }

    async fn create_preset(&self, input: crate::PresetCreate) -> Result<crate::Preset> {
        self.json(self.request(Method::POST, paths::PRESETS).json(&input)).await
    }

    async fn delete_preset(&self, id: String) -> Result<()> {
        self.send(self.request(Method::DELETE, &paths::with_id(paths::PRESET, &id))).await?;
        Ok(())
    }

    async fn poster_field(&self, id: TrackId) -> Result<Option<crate::cover::PosterField>> {
        self.json(self.request(Method::GET, &paths::with_id(paths::TRACK_POSTER_FIELD, &id.0))).await
    }

    async fn import_link(&self, url: String) -> Result<TrackWithJob> {
        self.json(self.request(Method::POST, paths::TRACKS).json(&serde_json::json!({ "url": url }))).await
    }

    async fn preview_playlist(&self, url: String) -> Result<crate::PlaylistPreview> {
        let body = serde_json::json!({ "url": url });
        self.json(self.request(Method::POST, paths::PLAYLIST_IMPORT_PREVIEW).json(&body)).await
    }

    async fn start_playlist_import(&self, start: crate::PlaylistImportStart) -> Result<crate::StartedPlaylistImport> {
        self.json(self.request(Method::POST, paths::PLAYLIST_IMPORTS).json(&start)).await
    }

    async fn cancel_playlist_import(&self, id: String) -> Result<usize> {
        #[derive(serde::Deserialize)]
        struct Cancelled {
            cancelled: usize,
        }
        let path = paths::with_id(paths::PLAYLIST_IMPORT_CANCEL, &id);
        let cancelled: Cancelled = self.json(self.request(Method::POST, &path)).await?;
        Ok(cancelled.cancelled)
    }

    async fn queue(&self) -> Result<Vec<crate::QueueEntryWithTrack>> {
        self.json(self.request(Method::GET, paths::QUEUE)).await
    }

    async fn add_to_queue(&self, track_id: TrackId, singer_name: Option<String>) -> Result<crate::QueueEntryWithTrack> {
        let body = serde_json::json!({ "trackId": track_id.0, "singerName": singer_name });
        self.json(self.request(Method::POST, paths::QUEUE).json(&body)).await
    }

    async fn remove_queue_entry(&self, id: String) -> Result<()> {
        self.send(self.request(Method::DELETE, &paths::with_id(paths::QUEUE_ENTRY, &id))).await?;
        Ok(())
    }

    async fn clear_queue(&self) -> Result<usize> {
        #[derive(serde::Deserialize)]
        struct Cleared {
            cleared: usize,
        }
        let answer: Cleared = self.json(self.request(Method::POST, paths::QUEUE_CLEAR)).await?;
        Ok(answer.cleared)
    }

    async fn move_queue_entry(&self, id: String, index: i64) -> Result<crate::QueueEntryWithTrack> {
        let path = paths::with_id(paths::QUEUE_MOVE, &id);
        self.json(self.request(Method::POST, &path).json(&serde_json::json!({ "index": index }))).await
    }

    async fn play_queue_entry_next(&self, id: String) -> Result<crate::QueueEntryWithTrack> {
        self.json(self.request(Method::POST, &paths::with_id(paths::QUEUE_PLAY_NEXT, &id))).await
    }

    async fn rename_queue_entry(&self, id: String, singer_name: Option<String>) -> Result<crate::QueueEntryWithTrack> {
        let path = paths::with_id(paths::QUEUE_ENTRY, &id);
        let body = serde_json::json!({ "singerName": singer_name });
        self.json(self.request(Method::PATCH, &path).json(&body)).await
    }

    async fn update_yt_dlp(&self) -> Result<String> {
        #[derive(serde::Deserialize)]
        struct Updated {
            version: String,
        }
        let updated: Updated = self.json(self.request(Method::POST, paths::TOOLS_YT_DLP)).await?;
        Ok(updated.version)
    }

    async fn retry_import(&self, id: TrackId, url: Option<String>) -> Result<TrackWithJob> {
        let request = self.request(Method::POST, &paths::with_id(paths::TRACK_RETRY, &id.0));
        let request = match url {
            Some(url) => request.json(&serde_json::json!({ "url": url })),
            None => request,
        };
        self.json(request).await
    }

    async fn list_jobs(&self) -> Result<Vec<JobListEntry>> {
        self.json(self.request(Method::GET, paths::JOBS)).await
    }

    async fn job(&self, id: String) -> Result<Job> {
        self.json(self.request(Method::GET, &paths::with_id(paths::JOB, &id))).await
    }

    async fn enqueue_job(&self, job_type: String, target_id: Option<String>) -> Result<Job> {
        let body = serde_json::json!({ "type": job_type, "targetId": target_id });
        self.json(self.request(Method::POST, paths::JOBS).json(&body)).await
    }

    async fn cancel_job(&self, id: String) -> Result<Job> {
        self.json(self.request(Method::POST, &paths::with_id(paths::JOB_CANCEL, &id))).await
    }

    async fn retry_job(&self, id: String) -> Result<Job> {
        self.json(self.request(Method::POST, &paths::with_id(paths::JOB_RETRY, &id))).await
    }

    async fn clear_finished_jobs(&self) -> Result<usize> {
        #[derive(serde::Deserialize)]
        struct Cleared {
            cleared: usize,
        }
        let answer: Cleared = self.json(self.request(Method::POST, paths::JOBS_CLEAR)).await?;
        Ok(answer.cleared)
    }

    async fn jobs_busy(&self) -> Result<bool> {
        #[derive(serde::Deserialize)]
        struct Busy {
            busy: bool,
        }
        let answer: Busy = self.json(self.request(Method::GET, paths::JOBS_BUSY)).await?;
        Ok(answer.busy)
    }

    #[cfg(feature = "local")]
    async fn backing(&self, id: TrackId) -> Result<Audio> {
        crate::decode::bytes(self.audio_file(&id, crate::TrackAudioFile::Original).await?)
    }

    async fn update_take_review(&self, id: TrackId, take_id: TakeId, update: TakeReviewUpdate) -> Result<Take> {
        self.json(self.request(Method::PUT, &paths::track_take(&id.0, &take_id.0)).json(&update)).await
    }

    async fn delete_take(&self, id: TrackId, take_id: TakeId) -> Result<()> {
        self.send(self.request(Method::DELETE, &paths::track_take(&id.0, &take_id.0))).await?;
        Ok(())
    }

    #[cfg(feature = "local")]
    async fn take_vocal(&self, id: TrackId, take_id: TakeId) -> Result<Audio> {
        crate::decode::bytes(self.take_audio(&id, &take_id).await?)
    }

    async fn mixes(&self, id: TrackId, take_id: TakeId) -> Result<Vec<crate::MixWithJob>> {
        self.json(self.request(Method::GET, &paths::take_mixes(&id.0, &take_id.0))).await
    }

    async fn request_mix(&self, id: TrackId, take_id: TakeId, request: crate::MixRequest) -> Result<crate::MixWithJob> {
        self.json(self.request(Method::POST, &paths::take_mixes(&id.0, &take_id.0)).json(&request)).await
    }

    async fn retry_mix(&self, id: TrackId, take_id: TakeId, mix_id: String) -> Result<crate::MixWithJob> {
        self.json(self.request(Method::POST, &paths::take_mix_retry(&id.0, &take_id.0, &mix_id))).await
    }

    async fn delete_mix(&self, id: TrackId, take_id: TakeId, mix_id: String) -> Result<()> {
        self.send(self.request(Method::DELETE, &paths::take_mix(&id.0, &take_id.0, &mix_id))).await?;
        Ok(())
    }

    async fn mix_audio(&self, id: TrackId, take_id: TakeId, mix_id: String, wav: bool) -> Result<Vec<u8>> {
        let response =
            self.send(self.request(Method::GET, &paths::take_mix_audio(&id.0, &take_id.0, &mix_id, wav))).await?;
        let bytes = response
            .bytes()
            .await
            .map_err(|error| Error::unexpected(format!("The Mix did not arrive whole: {error}")))?;
        Ok(bytes.to_vec())
    }

    async fn lyrics(&self, id: TrackId) -> Result<Option<crate::Lyrics>> {
        self.json(self.request(Method::GET, &paths::track_lyrics(&id.0))).await
    }

    async fn fetch_lyrics(&self, id: TrackId, fetch: crate::LyricsFetch) -> Result<crate::TrackLyrics> {
        self.json(self.request(Method::POST, &paths::track_lyrics(&id.0)).json(&fetch)).await
    }

    async fn save_manual_lyrics(&self, id: TrackId, text: String) -> Result<crate::TrackLyrics> {
        let body = serde_json::json!({ "text": text });
        self.json(self.request(Method::PUT, &paths::track_lyrics(&id.0)).json(&body)).await
    }

    async fn save_lyrics_offset(&self, id: TrackId, offset_ms: i64) -> Result<Track> {
        let body = serde_json::json!({ "offsetMs": offset_ms });
        self.json(self.request(Method::PUT, &paths::track_lyrics_offset(&id.0)).json(&body)).await
    }

    async fn search_songs(&self, id: TrackId, requested: crate::SongGuess) -> Result<crate::SongSearch> {
        let mut request = self.request(Method::GET, &paths::track_songs(&id.0));
        if !requested.title.trim().is_empty() {
            request = request.query(&[("artist", requested.artist), ("title", requested.title)]);
        }
        self.json(request).await
    }

    async fn confirm_song(
        &self,
        id: TrackId,
        song: crate::TrackSong,
        overwrite_manual: bool,
    ) -> Result<crate::TrackLyrics> {
        let mut body = serde_json::to_value(&song)?;
        body["overwriteManual"] = overwrite_manual.into();
        self.json(self.request(Method::PUT, &paths::track_song(&id.0)).json(&body)).await
    }

    async fn lyrics_settings(&self) -> Result<crate::LyricsSettings> {
        self.json(self.request(Method::GET, paths::SETTINGS)).await
    }

    async fn set_default_lyrics_provider(&self, name: crate::LyricsProviderName) -> Result<crate::LyricsSettings> {
        let body = serde_json::json!({ "defaultLyricsProvider": name });
        self.json(self.request(Method::PUT, paths::SETTINGS).json(&body)).await
    }

    async fn settings(&self) -> Result<crate::AppSettings> {
        self.json(self.request(Method::GET, paths::SETTINGS)).await
    }

    async fn save_settings(&self, changes: crate::SettingsChanges) -> Result<crate::AppSettings> {
        self.json(self.request(Method::PUT, paths::SETTINGS).json(&changes)).await
    }

    async fn memos(&self, query: String) -> Result<Vec<crate::MemoWithJob>> {
        let request = self.request(Method::GET, paths::MEMOS);
        let request = if query.trim().is_empty() { request } else { request.query(&[("q", query)]) };
        self.json(request).await
    }

    async fn memo(&self, id: String) -> Result<crate::MemoWithJob> {
        self.json(self.request(Method::GET, &paths::with_id(paths::MEMO, &id))).await
    }

    async fn create_memo(&self, meta: crate::MemoMeta, audio: crate::Audio) -> Result<crate::MemoWithJob> {
        let bytes = akapela_dsp::wav::to_bytes(&audio).map_err(|e| Error::unexpected(format!("WAV: {e}")))?;
        let form = reqwest::multipart::Form::new()
            .part("file", reqwest::multipart::Part::bytes(bytes).file_name("memo.wav").mime_str("audio/wav").unwrap())
            .text("meta", serde_json::to_string(&meta)?);
        self.json(self.request(Method::POST, paths::MEMOS).multipart(form)).await
    }

    async fn update_memo(&self, id: String, update: crate::MemoUpdate) -> Result<crate::MemoWithJob> {
        self.json(self.request(Method::PUT, &paths::with_id(paths::MEMO, &id)).json(&update)).await
    }

    async fn delete_memo(&self, id: String) -> Result<()> {
        self.send(self.request(Method::DELETE, &paths::with_id(paths::MEMO, &id))).await?;
        Ok(())
    }

    #[cfg(feature = "local")]
    async fn memo_audio(&self, id: String) -> Result<Audio> {
        crate::decode::bytes(self.memo_file(&id).await?)
    }

    async fn export_memo(&self, id: String, format: Option<crate::AudioFormat>) -> Result<crate::MemoWithJob> {
        let body = crate::MemoExportRequest { format };
        self.json(self.request(Method::POST, &paths::with_id(paths::MEMO_EXPORT, &id)).json(&body)).await
    }

    async fn memo_export(&self, id: String) -> Result<Vec<u8>> {
        let response = self.send(self.request(Method::GET, &paths::with_id(paths::MEMO_EXPORT, &id))).await?;
        let bytes = response
            .bytes()
            .await
            .map_err(|error| Error::unexpected(format!("The export did not arrive whole: {error}")))?;
        Ok(bytes.to_vec())
    }

    async fn memo_presets(&self) -> Result<Vec<crate::MemoPreset>> {
        self.json(self.request(Method::GET, paths::MEMO_PRESETS)).await
    }

    async fn create_memo_preset(&self, preset: crate::MemoPresetCreate) -> Result<crate::MemoPreset> {
        self.json(self.request(Method::POST, paths::MEMO_PRESETS).json(&preset)).await
    }

    async fn delete_memo_preset(&self, id: String) -> Result<()> {
        self.send(self.request(Method::DELETE, &paths::with_id(paths::MEMO_PRESET, &id))).await?;
        Ok(())
    }

    /// The browser downloads a backup through a link of its own; there is no file to write to here.
    #[cfg(target_arch = "wasm32")]
    async fn save_backup(&self, _to: std::path::PathBuf) -> Result<()> {
        Err(Error::unexpected("The browser downloads a backup itself."))
    }

    #[cfg(not(target_arch = "wasm32"))]
    async fn save_backup(&self, to: std::path::PathBuf) -> Result<()> {
        use std::io::Write;
        let mut response = self.send(self.request(Method::GET, paths::BACKUP)).await?;
        let mut file = std::io::BufWriter::new(std::fs::File::create(&to)?);
        let arrived = async {
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|error| Error::unexpected(format!("The backup did not arrive whole: {error}")))?
            {
                file.write_all(&chunk)?;
            }
            file.flush()?;
            Ok(())
        }
        .await;
        if arrived.is_err() {
            drop(file);
            let _ = std::fs::remove_file(&to);
        }
        arrived
    }

    async fn restore_backup(&self, file: crate::BackupFile, confirmed: bool) -> Result<crate::RestoreOutcome> {
        let bytes = match file {
            crate::BackupFile::Bytes(bytes) => bytes,
            crate::BackupFile::Path(path) => std::fs::read(path)?,
        };
        let part = reqwest::multipart::Part::bytes(bytes)
            .file_name(crate::BACKUP_FILE_NAME)
            .mime_str("application/gzip")
            .map_err(|error| Error::unexpected(error.to_string()))?;
        let form = reqwest::multipart::Form::new().part("file", part).text("confirm", confirmed.to_string());
        self.json(self.request(Method::POST, paths::BACKUP_RESTORE).multipart(form)).await
    }

    async fn save_take(&self, id: TrackId, take: NewTake) -> Result<Take> {
        let (meta, bytes) = take.encode()?;
        let form = reqwest::multipart::Form::new()
            .part("file", reqwest::multipart::Part::bytes(bytes).file_name("take.wav").mime_str("audio/wav").unwrap())
            .text("meta", serde_json::to_string(&meta)?);
        self.json(self.request(Method::POST, &paths::track_takes(&id.0)).multipart(form)).await
    }
}
