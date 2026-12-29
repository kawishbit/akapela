//! Which backend the app talks to: the Library on this device (Standalone),
//! or a Server (Connected). One enum rather than a trait object, so each call
//! is a plain match.

#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

use akapela_core::cover::PosterField;
use akapela_core::{
    Adjustments, Backend, Job, JobListEntry, RemoteBackend, Result, Take, Track, TrackDetails, TrackId, TrackWithJob,
};
#[cfg(not(target_arch = "wasm32"))]
use akapela_core::{Audio, Library, LocalBackend, Services};
use akapela_core::{MixRequest, MixWithJob, NewTake, Preset, PresetCreate, TakeId, TakeReviewUpdate};

#[derive(Clone, PartialEq)]
pub enum AppBackend {
    #[cfg(not(target_arch = "wasm32"))]
    Local(LocalBackend),
    Remote(RemoteBackend),
}

impl AppBackend {
    /// A Server when `AKAPELA_SERVER` names one, else the Library in `data_dir`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn choose(data_dir: PathBuf) -> std::result::Result<AppBackend, String> {
        if let Ok(origin) = std::env::var("AKAPELA_SERVER") {
            return Ok(AppBackend::Remote(RemoteBackend::new(origin)));
        }
        let library = Library::open(&data_dir)
            .map_err(|error| format!("Could not open the Library in {}: {error}", data_dir.display()))?;
        // The App keeps its own yt-dlp and Deno beside the Library, fetched the first time a link is imported.
        let tools = akapela_core::tools::ToolPaths::managed(data_dir.join(akapela_core::tools::TOOLS_DIRNAME));
        let backend = LocalBackend::new(library, Services::from_env(tools));
        // A Standalone App runs its own Jobs.
        backend.runner().start().map_err(|error| format!("Could not start the Jobs: {error}"))?;
        Ok(AppBackend::Local(backend))
    }

    /// The Web App's backend: the Server it was loaded from.
    #[cfg(target_arch = "wasm32")]
    pub fn choose() -> std::result::Result<AppBackend, String> {
        let origin = web_sys::window()
            .and_then(|window| window.location().origin().ok())
            .ok_or_else(|| "Could not tell which Server this page came from".to_string())?;
        Ok(AppBackend::Remote(RemoteBackend::new(origin)))
    }

    /// Where the page loads a Track's cover from: the Server's route, or,
    /// for the Library on this device, the App's own `covers` handler
    /// (`main.rs`). `updated_at` keeps a replaced cover from being cached.
    pub fn cover_url(&self, track: &Track) -> String {
        self.cover_url_of(&track.id, track.updated_at)
    }

    /// The cover of the Track with this id, keyed by when it last changed.
    pub fn cover_url_of(&self, id: &TrackId, updated_at: i64) -> String {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            AppBackend::Local(_) => format!("/covers/{id}?v={updated_at}"),
            AppBackend::Remote(remote) => format!("{}/api/tracks/{id}/cover?v={updated_at}", remote.origin()),
        }
    }

    /// Where the page plays a rendered Mix from: the Server's route, or, for
    /// the Library on this device, the App's own `mixes` handler (`main.rs`).
    pub fn mix_url(&self, track_id: &TrackId, take_id: &TakeId, mix_id: &str, wav: bool) -> String {
        let path = akapela_core::api::paths::take_mix_audio(&track_id.0, &take_id.0, mix_id, wav);
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            AppBackend::Local(_) => path.replacen("/api/tracks/", "/mixes/", 1),
            AppBackend::Remote(remote) => format!("{}{path}", remote.origin()),
        }
    }
    /// Where the Web App downloads a Memo's latest export from.
    pub fn memo_export_url(&self, id: &str) -> String {
        let path = akapela_core::api::paths::with_id(akapela_core::api::paths::MEMO_EXPORT, id);
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            AppBackend::Local(_) => path,
            AppBackend::Remote(remote) => format!("{}{path}", remote.origin()),
        }
    }

    /// Where the Web App downloads a backup from: the Server it is served by.
    pub fn backup_url(&self) -> String {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            AppBackend::Local(_) => akapela_core::api::paths::BACKUP.to_string(),
            AppBackend::Remote(remote) => format!("{}{}", remote.origin(), akapela_core::api::paths::BACKUP),
        }
    }
}

macro_rules! each {
    ($self:ident, $backend:ident => $call:expr) => {
        match $self {
            #[cfg(not(target_arch = "wasm32"))]
            AppBackend::Local($backend) => $call,
            AppBackend::Remote($backend) => $call,
        }
    };
}

impl Backend for AppBackend {
    async fn tracks(&self, query: String) -> Result<Vec<TrackWithJob>> {
        each!(self, backend => backend.tracks(query).await)
    }
    async fn track(&self, id: TrackId) -> Result<Track> {
        each!(self, backend => backend.track(id).await)
    }
    async fn track_with_job(&self, id: TrackId) -> Result<TrackWithJob> {
        each!(self, backend => backend.track_with_job(id).await)
    }
    async fn poster_field(&self, id: TrackId) -> Result<Option<PosterField>> {
        each!(self, backend => backend.poster_field(id).await)
    }
    async fn delete_track(&self, id: TrackId) -> Result<()> {
        each!(self, backend => backend.delete_track(id).await)
    }
    async fn set_adjustments(&self, id: TrackId, adjustments: Adjustments) -> Result<Track> {
        each!(self, backend => backend.set_adjustments(id, adjustments).await)
    }
    async fn takes(&self, id: TrackId) -> Result<Vec<Take>> {
        each!(self, backend => backend.takes(id).await)
    }
    async fn upload(&self, file_name: String, bytes: Vec<u8>) -> Result<TrackWithJob> {
        each!(self, backend => backend.upload(file_name, bytes).await)
    }
    async fn save_track_details(&self, id: TrackId, details: TrackDetails) -> Result<TrackWithJob> {
        each!(self, backend => backend.save_track_details(id, details).await)
    }
    async fn replace_cover(&self, id: TrackId, bytes: Vec<u8>) -> Result<TrackWithJob> {
        each!(self, backend => backend.replace_cover(id, bytes).await)
    }
    async fn import_link(&self, url: String) -> Result<TrackWithJob> {
        each!(self, backend => backend.import_link(url).await)
    }
    async fn preview_playlist(&self, url: String) -> Result<akapela_core::PlaylistPreview> {
        each!(self, backend => backend.preview_playlist(url).await)
    }
    async fn start_playlist_import(
        &self,
        start: akapela_core::PlaylistImportStart,
    ) -> Result<akapela_core::StartedPlaylistImport> {
        each!(self, backend => backend.start_playlist_import(start).await)
    }
    async fn cancel_playlist_import(&self, id: String) -> Result<usize> {
        each!(self, backend => backend.cancel_playlist_import(id).await)
    }
    async fn queue(&self) -> Result<Vec<akapela_core::QueueEntryWithTrack>> {
        each!(self, backend => backend.queue().await)
    }
    async fn add_to_queue(
        &self,
        track_id: TrackId,
        singer_name: Option<String>,
    ) -> Result<akapela_core::QueueEntryWithTrack> {
        each!(self, backend => backend.add_to_queue(track_id, singer_name).await)
    }
    async fn remove_queue_entry(&self, id: String) -> Result<()> {
        each!(self, backend => backend.remove_queue_entry(id).await)
    }
    async fn clear_queue(&self) -> Result<usize> {
        each!(self, backend => backend.clear_queue().await)
    }
    async fn move_queue_entry(&self, id: String, index: i64) -> Result<akapela_core::QueueEntryWithTrack> {
        each!(self, backend => backend.move_queue_entry(id, index).await)
    }
    async fn play_queue_entry_next(&self, id: String) -> Result<akapela_core::QueueEntryWithTrack> {
        each!(self, backend => backend.play_queue_entry_next(id).await)
    }
    async fn rename_queue_entry(
        &self,
        id: String,
        singer_name: Option<String>,
    ) -> Result<akapela_core::QueueEntryWithTrack> {
        each!(self, backend => backend.rename_queue_entry(id, singer_name).await)
    }
    async fn update_yt_dlp(&self) -> Result<String> {
        each!(self, backend => backend.update_yt_dlp().await)
    }
    async fn retry_import(&self, id: TrackId, url: Option<String>) -> Result<TrackWithJob> {
        each!(self, backend => backend.retry_import(id, url).await)
    }
    async fn presets(&self) -> Result<Vec<Preset>> {
        each!(self, backend => backend.presets().await)
    }
    async fn create_preset(&self, input: PresetCreate) -> Result<Preset> {
        each!(self, backend => backend.create_preset(input).await)
    }
    async fn delete_preset(&self, id: String) -> Result<()> {
        each!(self, backend => backend.delete_preset(id).await)
    }
    async fn list_jobs(&self) -> Result<Vec<JobListEntry>> {
        each!(self, backend => backend.list_jobs().await)
    }
    async fn job(&self, id: String) -> Result<Job> {
        each!(self, backend => backend.job(id).await)
    }
    async fn enqueue_job(&self, job_type: String, target_id: Option<String>) -> Result<Job> {
        each!(self, backend => backend.enqueue_job(job_type, target_id).await)
    }
    async fn cancel_job(&self, id: String) -> Result<Job> {
        each!(self, backend => backend.cancel_job(id).await)
    }
    async fn retry_job(&self, id: String) -> Result<Job> {
        each!(self, backend => backend.retry_job(id).await)
    }
    async fn clear_finished_jobs(&self) -> Result<usize> {
        each!(self, backend => backend.clear_finished_jobs().await)
    }
    async fn jobs_busy(&self) -> Result<bool> {
        each!(self, backend => backend.jobs_busy().await)
    }
    #[cfg(not(target_arch = "wasm32"))]
    async fn backing(&self, id: TrackId) -> Result<Audio> {
        each!(self, backend => backend.backing(id).await)
    }
    async fn save_take(&self, id: TrackId, take: NewTake) -> Result<Take> {
        each!(self, backend => backend.save_take(id, take).await)
    }
    async fn update_take_review(&self, id: TrackId, take_id: TakeId, update: TakeReviewUpdate) -> Result<Take> {
        each!(self, backend => backend.update_take_review(id, take_id, update).await)
    }
    async fn delete_take(&self, id: TrackId, take_id: TakeId) -> Result<()> {
        each!(self, backend => backend.delete_take(id, take_id).await)
    }
    #[cfg(not(target_arch = "wasm32"))]
    async fn take_vocal(&self, id: TrackId, take_id: TakeId) -> Result<Audio> {
        each!(self, backend => backend.take_vocal(id, take_id).await)
    }
    async fn mixes(&self, id: TrackId, take_id: TakeId) -> Result<Vec<MixWithJob>> {
        each!(self, backend => backend.mixes(id, take_id).await)
    }
    async fn request_mix(&self, id: TrackId, take_id: TakeId, request: MixRequest) -> Result<MixWithJob> {
        each!(self, backend => backend.request_mix(id, take_id, request).await)
    }
    async fn retry_mix(&self, id: TrackId, take_id: TakeId, mix_id: String) -> Result<MixWithJob> {
        each!(self, backend => backend.retry_mix(id, take_id, mix_id).await)
    }
    async fn delete_mix(&self, id: TrackId, take_id: TakeId, mix_id: String) -> Result<()> {
        each!(self, backend => backend.delete_mix(id, take_id, mix_id).await)
    }
    async fn mix_audio(&self, id: TrackId, take_id: TakeId, mix_id: String, wav: bool) -> Result<Vec<u8>> {
        each!(self, backend => backend.mix_audio(id, take_id, mix_id, wav).await)
    }
    async fn lyrics(&self, id: TrackId) -> Result<Option<akapela_core::Lyrics>> {
        each!(self, backend => backend.lyrics(id).await)
    }
    async fn fetch_lyrics(&self, id: TrackId, fetch: akapela_core::LyricsFetch) -> Result<akapela_core::TrackLyrics> {
        each!(self, backend => backend.fetch_lyrics(id, fetch).await)
    }
    async fn save_manual_lyrics(&self, id: TrackId, text: String) -> Result<akapela_core::TrackLyrics> {
        each!(self, backend => backend.save_manual_lyrics(id, text).await)
    }
    async fn save_lyrics_offset(&self, id: TrackId, offset_ms: i64) -> Result<akapela_core::Track> {
        each!(self, backend => backend.save_lyrics_offset(id, offset_ms).await)
    }
    async fn search_songs(&self, id: TrackId, requested: akapela_core::SongGuess) -> Result<akapela_core::SongSearch> {
        each!(self, backend => backend.search_songs(id, requested).await)
    }
    async fn confirm_song(
        &self,
        id: TrackId,
        song: akapela_core::TrackSong,
        overwrite_manual: bool,
    ) -> Result<akapela_core::TrackLyrics> {
        each!(self, backend => backend.confirm_song(id, song, overwrite_manual).await)
    }
    async fn settings(&self) -> Result<akapela_core::AppSettings> {
        each!(self, backend => backend.settings().await)
    }
    async fn save_settings(&self, changes: akapela_core::SettingsChanges) -> Result<akapela_core::AppSettings> {
        each!(self, backend => backend.save_settings(changes).await)
    }
    async fn memos(&self, query: String) -> Result<Vec<akapela_core::MemoWithJob>> {
        each!(self, backend => backend.memos(query).await)
    }
    async fn memo(&self, id: String) -> Result<akapela_core::MemoWithJob> {
        each!(self, backend => backend.memo(id).await)
    }
    async fn create_memo(
        &self,
        meta: akapela_core::MemoMeta,
        audio: akapela_core::Audio,
    ) -> Result<akapela_core::MemoWithJob> {
        each!(self, backend => backend.create_memo(meta, audio).await)
    }
    async fn update_memo(&self, id: String, update: akapela_core::MemoUpdate) -> Result<akapela_core::MemoWithJob> {
        each!(self, backend => backend.update_memo(id, update).await)
    }
    async fn delete_memo(&self, id: String) -> Result<()> {
        each!(self, backend => backend.delete_memo(id).await)
    }
    #[cfg(not(target_arch = "wasm32"))]
    async fn memo_audio(&self, id: String) -> Result<akapela_core::Audio> {
        each!(self, backend => backend.memo_audio(id).await)
    }
    async fn export_memo(
        &self,
        id: String,
        format: Option<akapela_core::AudioFormat>,
    ) -> Result<akapela_core::MemoWithJob> {
        each!(self, backend => backend.export_memo(id, format).await)
    }
    async fn memo_export(&self, id: String) -> Result<Vec<u8>> {
        each!(self, backend => backend.memo_export(id).await)
    }
    async fn memo_presets(&self) -> Result<Vec<akapela_core::MemoPreset>> {
        each!(self, backend => backend.memo_presets().await)
    }
    async fn create_memo_preset(&self, preset: akapela_core::MemoPresetCreate) -> Result<akapela_core::MemoPreset> {
        each!(self, backend => backend.create_memo_preset(preset).await)
    }
    async fn delete_memo_preset(&self, id: String) -> Result<()> {
        each!(self, backend => backend.delete_memo_preset(id).await)
    }
    async fn save_backup(&self, to: std::path::PathBuf) -> Result<()> {
        each!(self, backend => backend.save_backup(to).await)
    }
    async fn restore_backup(
        &self,
        file: akapela_core::BackupFile,
        confirmed: bool,
    ) -> Result<akapela_core::RestoreOutcome> {
        each!(self, backend => backend.restore_backup(file, confirmed).await)
    }
    async fn lyrics_settings(&self) -> Result<akapela_core::LyricsSettings> {
        each!(self, backend => backend.lyrics_settings().await)
    }
    async fn set_default_lyrics_provider(
        &self,
        name: akapela_core::LyricsProviderName,
    ) -> Result<akapela_core::LyricsSettings> {
        each!(self, backend => backend.set_default_lyrics_provider(name).await)
    }
}
