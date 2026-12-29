//! The boundary the UI talks to. `LocalBackend` is the Library on this
//! device; `RemoteBackend` is a Server over HTTP, and the Web App's only
//! option. Both answer with the same types.

use std::future::Future;

#[cfg(feature = "local")]
use crate::Audio;
use crate::cover::PosterField;
use crate::{
    Adjustments, Job, JobListEntry, Lyrics, LyricsFetch, LyricsProviderName, LyricsSettings, MixRequest, MixWithJob,
    NewTake, Result, SongGuess, SongSearch, Take, TakeId, TakeReviewUpdate, Track, TrackDetails, TrackId, TrackLyrics,
    TrackSong, TrackWithJob,
};
use crate::{PlaylistImportStart, PlaylistPreview, Preset, PresetCreate, QueueEntryWithTrack, StartedPlaylistImport};

/// What every backend offers. The futures are not `Send`, since the Web App's
/// HTTP calls cannot be; a caller that needs `Send` uses a concrete backend.
pub trait Backend: Clone + 'static {
    /// Every Track, newest first, with its Jobs, narrowed to titles or artists containing `query`.
    fn tracks(&self, query: String) -> impl Future<Output = Result<Vec<TrackWithJob>>>;
    fn track(&self, id: TrackId) -> impl Future<Output = Result<Track>>;
    /// One Track with its import Job, for the Track page.
    fn track_with_job(&self, id: TrackId) -> impl Future<Output = Result<TrackWithJob>>;
    fn delete_track(&self, id: TrackId) -> impl Future<Output = Result<()>>;
    /// Remembers the Adjustments last used on a Track, and answers with the Track.
    fn set_adjustments(&self, id: TrackId, adjustments: Adjustments) -> impl Future<Output = Result<Track>>;
    fn takes(&self, id: TrackId) -> impl Future<Output = Result<Vec<Take>>>;
    /// Takes an audio file in as a new Track, imported by an `import` Job.
    fn upload(&self, file_name: String, bytes: Vec<u8>) -> impl Future<Output = Result<TrackWithJob>>;
    /// Renames a Track.
    fn save_track_details(&self, id: TrackId, details: TrackDetails) -> impl Future<Output = Result<TrackWithJob>>;
    /// Gives a Track cover art the singer picked: a PNG, JPEG or WebP.
    fn replace_cover(&self, id: TrackId, bytes: Vec<u8>) -> impl Future<Output = Result<TrackWithJob>>;
    /// Starts importing a YouTube video as a new Track, imported by an `import` Job.
    fn import_link(&self, url: String) -> impl Future<Output = Result<TrackWithJob>>;
    /// Reads a playlist or album and says, song by song, whether importing it would make a new Track.
    fn preview_playlist(&self, url: String) -> impl Future<Output = Result<PlaylistPreview>>;
    /// Starts a Playlist Import of the songs ticked: a Track and an import Job each.
    fn start_playlist_import(&self, start: PlaylistImportStart) -> impl Future<Output = Result<StartedPlaylistImport>>;
    /// Cancels every unfinished Job of one Playlist Import; answers how many.
    fn cancel_playlist_import(&self, id: String) -> impl Future<Output = Result<usize>>;
    /// The Queue, first up first.
    fn queue(&self) -> impl Future<Output = Result<Vec<QueueEntryWithTrack>>>;
    /// Appends an entry: a Track that has imported, and who sings it, if anyone said.
    fn add_to_queue(
        &self,
        track_id: TrackId,
        singer_name: Option<String>,
    ) -> impl Future<Output = Result<QueueEntryWithTrack>>;
    /// Takes one entry out; `queueEntryGone` when another device did first.
    fn remove_queue_entry(&self, id: String) -> impl Future<Output = Result<()>>;
    /// Empties the Queue; answers how many entries went.
    fn clear_queue(&self) -> impl Future<Output = Result<usize>>;
    /// Moves an entry to `index`, counted from the top and clamped to the Queue.
    fn move_queue_entry(&self, id: String, index: i64) -> impl Future<Output = Result<QueueEntryWithTrack>>;
    /// Play next: moves an entry to the top.
    fn play_queue_entry_next(&self, id: String) -> impl Future<Output = Result<QueueEntryWithTrack>>;
    /// Changes who sings an entry; blank clears it.
    fn rename_queue_entry(
        &self,
        id: String,
        singer_name: Option<String>,
    ) -> impl Future<Output = Result<QueueEntryWithTrack>>;
    /// Replaces this Akapela's yt-dlp with the latest release; answers the version that landed.
    fn update_yt_dlp(&self) -> impl Future<Output = Result<String>>;
    /// Imports a failed Track again; one that found nothing on YouTube takes a link.
    fn retry_import(&self, id: TrackId, url: Option<String>) -> impl Future<Output = Result<TrackWithJob>>;
    /// What the Track page's poster paints below the cover; None without one.
    fn poster_field(&self, id: TrackId) -> impl Future<Output = Result<Option<PosterField>>>;

    /// The built-in Presets in the order they shipped, then the singer's own, newest first.
    fn presets(&self) -> impl Future<Output = Result<Vec<Preset>>>;
    /// Saves Adjustments under a name no other Preset has.
    fn create_preset(&self, input: PresetCreate) -> impl Future<Output = Result<Preset>>;
    /// Deletes one of the singer's Presets; a built-in is refused.
    fn delete_preset(&self, id: String) -> impl Future<Output = Result<()>>;

    /// Every Job worth a row on the Jobs page, oldest first.
    fn list_jobs(&self) -> impl Future<Output = Result<Vec<JobListEntry>>>;
    fn job(&self, id: String) -> impl Future<Output = Result<Job>>;
    /// Queues a Job by its type's name, as `POST /api/jobs` does.
    fn enqueue_job(&self, job_type: String, target_id: Option<String>) -> impl Future<Output = Result<Job>>;
    /// Stops a Job and puts what it was working on back the way it was.
    fn cancel_job(&self, id: String) -> impl Future<Output = Result<Job>>;
    /// Asks again for what a failed Job was doing; answers with the new Job.
    fn retry_job(&self, id: String) -> impl Future<Output = Result<Job>>;
    /// Clears finished Jobs off the Jobs page; answers how many went.
    fn clear_finished_jobs(&self) -> impl Future<Output = Result<usize>>;
    /// Whether any Job is queued or running.
    fn jobs_busy(&self) -> impl Future<Output = Result<bool>>;
    /// The Backing Track's master, decoded.
    #[cfg(feature = "local")]
    fn backing(&self, id: TrackId) -> impl Future<Output = Result<Audio>>;
    /// Stores a Take just sung, at 44.1 kHz, and answers with it.
    fn save_take(&self, id: TrackId, take: NewTake) -> impl Future<Output = Result<Take>>;
    /// Saves the Review screen's settings on a Take; a changed tempo is refused.
    fn update_take_review(
        &self,
        id: TrackId,
        take_id: TakeId,
        update: TakeReviewUpdate,
    ) -> impl Future<Output = Result<Take>>;
    /// Deletes a Take, its WAV and every Mix rendered from it.
    fn delete_take(&self, id: TrackId, take_id: TakeId) -> impl Future<Output = Result<()>>;
    /// A Take's dry vocal, decoded.
    #[cfg(feature = "local")]
    fn take_vocal(&self, id: TrackId, take_id: TakeId) -> impl Future<Output = Result<Audio>>;

    /// Every Mix of a Take, newest first, each with its render Job.
    fn mixes(&self, id: TrackId, take_id: TakeId) -> impl Future<Output = Result<Vec<MixWithJob>>>;
    /// Asks for a Mix, rendered by a `render` Job. Another tempo than the Take's is refused.
    fn request_mix(
        &self,
        id: TrackId,
        take_id: TakeId,
        request: MixRequest,
    ) -> impl Future<Output = Result<MixWithJob>>;
    /// Renders a Mix whose render failed again, on the same Mix.
    fn retry_mix(&self, id: TrackId, take_id: TakeId, mix_id: String) -> impl Future<Output = Result<MixWithJob>>;
    /// Deletes a Mix and its files.
    fn delete_mix(&self, id: TrackId, take_id: TakeId, mix_id: String) -> impl Future<Output = Result<()>>;
    /// A rendered Mix's MP3, or with `wav` its WAV, as stored: what a download saves.
    fn mix_audio(
        &self,
        id: TrackId,
        take_id: TakeId,
        mix_id: String,
        wav: bool,
    ) -> impl Future<Output = Result<Vec<u8>>>;

    /// A Track's Lyrics, when it has any.
    fn lyrics(&self, id: TrackId) -> impl Future<Output = Result<Option<Lyrics>>>;
    /// Fetches a Track's Lyrics again, or from another provider from now on.
    fn fetch_lyrics(&self, id: TrackId, fetch: LyricsFetch) -> impl Future<Output = Result<TrackLyrics>>;
    /// Puts Lyrics the singer typed on a Track, as Manual Plain Lyrics.
    fn save_manual_lyrics(&self, id: TrackId, text: String) -> impl Future<Output = Result<TrackLyrics>>;
    /// Saves the Lyrics Offset, in whole tenths of a second.
    fn save_lyrics_offset(&self, id: TrackId, offset_ms: i64) -> impl Future<Output = Result<Track>>;
    /// The Songs a Track might be: from its title, or from `requested` when it has a title.
    fn search_songs(&self, id: TrackId, requested: SongGuess) -> impl Future<Output = Result<SongSearch>>;
    /// Confirms the Song a Track represents and fetches its Lyrics.
    fn confirm_song(
        &self,
        id: TrackId,
        song: TrackSong,
        overwrite_manual: bool,
    ) -> impl Future<Output = Result<TrackLyrics>>;
    /// The provider new Tracks start on, and the ones on offer.
    fn lyrics_settings(&self) -> impl Future<Output = Result<LyricsSettings>>;
    /// Saves the provider new Tracks start on.
    fn set_default_lyrics_provider(&self, name: LyricsProviderName) -> impl Future<Output = Result<LyricsSettings>>;
    /// Everything Settings shows that the Server keeps, and the machine it runs on.
    fn settings(&self) -> impl Future<Output = Result<crate::AppSettings>>;
    /// Saves whichever choices changed; answers the settings as they now are.
    fn save_settings(&self, changes: crate::SettingsChanges) -> impl Future<Output = Result<crate::AppSettings>>;
    /// Every Memo whose name or note holds `query`, newest first.
    fn memos(&self, query: String) -> impl Future<Output = Result<Vec<crate::MemoWithJob>>>;
    fn memo(&self, id: String) -> impl Future<Output = Result<crate::MemoWithJob>>;
    /// Keeps a recording as a new Memo, dry.
    fn create_memo(
        &self,
        meta: crate::MemoMeta,
        audio: crate::Audio,
    ) -> impl Future<Output = Result<crate::MemoWithJob>>;
    fn update_memo(&self, id: String, update: crate::MemoUpdate) -> impl Future<Output = Result<crate::MemoWithJob>>;
    fn delete_memo(&self, id: String) -> impl Future<Output = Result<()>>;
    /// The dry recording, decoded.
    #[cfg(feature = "local")]
    fn memo_audio(&self, id: String) -> impl Future<Output = Result<Audio>>;
    /// Asks for an export, in `format` or the singer's Audio Format.
    fn export_memo(
        &self,
        id: String,
        format: Option<crate::AudioFormat>,
    ) -> impl Future<Output = Result<crate::MemoWithJob>>;
    /// The latest export's bytes; `memo_export_file_name` says what to call it.
    fn memo_export(&self, id: String) -> impl Future<Output = Result<Vec<u8>>>;
    fn memo_presets(&self) -> impl Future<Output = Result<Vec<crate::MemoPreset>>>;
    fn create_memo_preset(&self, preset: crate::MemoPresetCreate) -> impl Future<Output = Result<crate::MemoPreset>>;
    fn delete_memo_preset(&self, id: String) -> impl Future<Output = Result<()>>;
    /// Writes a backup of the whole Library to `to` on this device.
    fn save_backup(&self, to: std::path::PathBuf) -> impl Future<Output = Result<()>>;
    /// Replaces the whole Library with a backup's. Over a Library with a
    /// Track in it, only once the singer has `confirmed`.
    fn restore_backup(
        &self,
        file: crate::BackupFile,
        confirmed: bool,
    ) -> impl Future<Output = Result<crate::RestoreOutcome>>;
}

#[cfg(feature = "local")]
pub use local::LocalBackend;

#[cfg(feature = "local")]
mod local {
    use std::sync::Arc;

    use super::*;
    use crate::jobs::{Jobs, NewJob};
    use crate::library::lyrics;
    use crate::{Error, JobType, Library, Services};

    /// The Library on this device. Decoding, file writes and SQLite all block,
    /// so each call runs on its own thread and the caller only awaits the answer.
    #[derive(Clone)]
    pub struct LocalBackend {
        library: Arc<Library>,
        jobs: Arc<Jobs>,
        services: Services,
    }

    /// Two handles are equal when they share one Library.
    impl PartialEq for LocalBackend {
        fn eq(&self, other: &Self) -> bool {
            Arc::ptr_eq(&self.library, &other.library)
        }
    }

    impl LocalBackend {
        pub fn new(library: Library, services: Services) -> LocalBackend {
            let library = Arc::new(library);
            let jobs = Arc::new(Jobs::with_services(library.clone(), services.clone()));
            LocalBackend { library, jobs, services }
        }

        /// The Job runner over this Library: `start` it once, where the Library lives.
        pub fn runner(&self) -> &Arc<Jobs> {
            &self.jobs
        }

        pub fn library(&self) -> &Library {
            &self.library
        }

        pub fn services(&self) -> &Services {
            &self.services
        }

        async fn run<T: Send + 'static>(&self, work: impl FnOnce(&Library) -> Result<T> + Send + 'static) -> Result<T> {
            let library = self.library.clone();
            let (reply, answer) = tokio::sync::oneshot::channel();
            std::thread::Builder::new().name("akapela-library".into()).spawn(move || {
                let _ = reply.send(work(&library));
            })?;
            answer.await.map_err(|_| Error::unexpected("The library worker stopped."))?
        }

        /// Like `run`, for work that also waits on the network: it runs on its
        /// own thread, under a runtime of its own, so it needs nothing of the caller's.
        async fn run_async<T, F>(&self, work: impl FnOnce(Arc<Library>, Services) -> F + Send + 'static) -> Result<T>
        where
            T: Send + 'static,
            F: Future<Output = Result<T>>,
        {
            let (library, services) = (self.library.clone(), self.services.clone());
            let (reply, answer) = tokio::sync::oneshot::channel();
            std::thread::Builder::new().name("akapela-lyrics".into()).spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
                let result = match runtime {
                    Ok(runtime) => runtime.block_on(work(library, services)),
                    Err(error) => Err(Error::unexpected(format!("No runtime for the network: {error}"))),
                };
                let _ = reply.send(result);
            })?;
            answer.await.map_err(|_| Error::unexpected("The library worker stopped."))?
        }
    }

    impl Backend for LocalBackend {
        async fn tracks(&self, query: String) -> Result<Vec<TrackWithJob>> {
            self.run(move |library| library.tracks_with_jobs(&query)).await
        }
        async fn track(&self, id: TrackId) -> Result<Track> {
            self.run(move |library| library.track(&id)).await
        }
        async fn delete_track(&self, id: TrackId) -> Result<()> {
            self.run(move |library| library.delete_track(&id)).await
        }
        async fn set_adjustments(&self, id: TrackId, adjustments: Adjustments) -> Result<Track> {
            self.run(move |library| {
                library.set_adjustments(&id, &adjustments)?;
                library.track(&id)
            })
            .await
        }
        async fn takes(&self, id: TrackId) -> Result<Vec<Take>> {
            self.run(move |library| {
                library.track(&id)?;
                library.takes(&id)
            })
            .await
        }
        async fn upload(&self, file_name: String, bytes: Vec<u8>) -> Result<TrackWithJob> {
            let track = self.run(move |library| library.start_upload(&file_name, &bytes)).await?;
            self.jobs.wake();
            Ok(track)
        }
        async fn save_track_details(&self, id: TrackId, details: TrackDetails) -> Result<TrackWithJob> {
            self.run(move |library| library.save_track_details(&id, &details)).await
        }
        async fn replace_cover(&self, id: TrackId, bytes: Vec<u8>) -> Result<TrackWithJob> {
            self.run(move |library| library.replace_cover_with_upload(&id, &bytes)).await
        }
        async fn import_link(&self, url: String) -> Result<TrackWithJob> {
            let track = self.run(move |library| library.start_youtube(&url)).await?;
            self.jobs.wake();
            Ok(track)
        }
        async fn preview_playlist(&self, url: String) -> Result<PlaylistPreview> {
            let link = crate::require_playlist_link(&url)?;
            self.run_async(move |library, services| async move {
                let playlist = services.playlist_reader.read(link.clone()).await?;
                library.preview_playlist(&link, playlist)
            })
            .await
        }
        async fn start_playlist_import(&self, start: PlaylistImportStart) -> Result<StartedPlaylistImport> {
            if start.service_ids.is_empty() {
                return Err(Error::invalid("serviceIds must list at least one song"));
            }
            let link = crate::require_playlist_link(&start.url)?;
            let started = self
                .run_async(move |library, services| async move {
                    let playlist = services.playlist_reader.read(link.clone()).await?;
                    library.start_playlist_import(&link, playlist, &start.service_ids, start.separate)
                })
                .await?;
            self.jobs.wake();
            Ok(started)
        }
        async fn cancel_playlist_import(&self, id: String) -> Result<usize> {
            let jobs = self.jobs.clone();
            self.run(move |_| jobs.cancel_playlist_import(&id)).await
        }
        async fn queue(&self) -> Result<Vec<QueueEntryWithTrack>> {
            self.run(|library| library.list_queue()).await
        }
        async fn add_to_queue(&self, track_id: TrackId, singer_name: Option<String>) -> Result<QueueEntryWithTrack> {
            self.run(move |library| library.add_to_queue(&track_id, singer_name.as_deref())).await
        }
        async fn remove_queue_entry(&self, id: String) -> Result<()> {
            self.run(move |library| library.remove_from_queue(&id)).await
        }
        async fn clear_queue(&self) -> Result<usize> {
            self.run(|library| library.clear_queue()).await
        }
        async fn move_queue_entry(&self, id: String, index: i64) -> Result<QueueEntryWithTrack> {
            self.run(move |library| library.move_queue_entry(&id, index)).await
        }
        async fn play_queue_entry_next(&self, id: String) -> Result<QueueEntryWithTrack> {
            self.run(move |library| library.move_queue_entry(&id, 0)).await
        }
        async fn rename_queue_entry(&self, id: String, singer_name: Option<String>) -> Result<QueueEntryWithTrack> {
            self.run(move |library| library.rename_queue_entry(&id, singer_name.as_deref())).await
        }
        async fn update_yt_dlp(&self) -> Result<String> {
            let services = self.services.clone();
            self.run(move |_| services.sources.update()).await
        }
        async fn retry_import(&self, id: TrackId, url: Option<String>) -> Result<TrackWithJob> {
            let track = self.run(move |library| library.retry_import(&id, url.as_deref())).await?;
            self.jobs.wake();
            Ok(track)
        }
        async fn track_with_job(&self, id: TrackId) -> Result<TrackWithJob> {
            self.run(move |library| library.track_with_job(&id)).await
        }
        async fn poster_field(&self, id: TrackId) -> Result<Option<PosterField>> {
            self.run(move |library| library.poster_field(&id)).await
        }
        async fn presets(&self) -> Result<Vec<Preset>> {
            self.run(|library| library.presets()).await
        }
        async fn create_preset(&self, input: PresetCreate) -> Result<Preset> {
            self.run(move |library| library.create_preset(&input)).await
        }
        async fn delete_preset(&self, id: String) -> Result<()> {
            self.run(move |library| library.delete_preset(&id)).await
        }
        async fn list_jobs(&self) -> Result<Vec<JobListEntry>> {
            self.run(|library| library.list_jobs()).await
        }
        async fn job(&self, id: String) -> Result<Job> {
            self.run(move |library| library.job(&id)).await
        }
        async fn enqueue_job(&self, job_type: String, target_id: Option<String>) -> Result<Job> {
            let jobs = self.jobs.clone();
            self.run(move |_| {
                jobs.enqueue(NewJob { job_type: JobType::parse(&job_type), target_id, ..NewJob::default() })
            })
            .await
        }
        async fn cancel_job(&self, id: String) -> Result<Job> {
            let jobs = self.jobs.clone();
            self.run(move |_| jobs.cancel(&id)).await
        }
        async fn retry_job(&self, id: String) -> Result<Job> {
            let jobs = self.jobs.clone();
            self.run(move |_| jobs.retry(&id)).await
        }
        async fn clear_finished_jobs(&self) -> Result<usize> {
            self.run(|library| library.clear_finished_jobs()).await
        }
        async fn jobs_busy(&self) -> Result<bool> {
            self.run(|library| library.jobs_busy()).await
        }
        async fn backing(&self, id: TrackId) -> Result<Audio> {
            self.run(move |library| library.backing(&id)).await
        }
        async fn save_take(&self, id: TrackId, take: NewTake) -> Result<Take> {
            self.run(move |library| library.save_take(&id, take)).await
        }
        async fn update_take_review(&self, id: TrackId, take_id: TakeId, update: TakeReviewUpdate) -> Result<Take> {
            self.run(move |library| library.update_take_review(&id, &take_id, update)).await
        }
        async fn delete_take(&self, id: TrackId, take_id: TakeId) -> Result<()> {
            self.run(move |library| library.delete_take(&id, &take_id)).await
        }
        async fn take_vocal(&self, id: TrackId, take_id: TakeId) -> Result<Audio> {
            self.run(move |library| library.take_vocal(&id, &take_id)).await
        }
        async fn mixes(&self, id: TrackId, take_id: TakeId) -> Result<Vec<MixWithJob>> {
            self.run(move |library| library.mixes_with_jobs(&id, &take_id)).await
        }
        async fn request_mix(&self, id: TrackId, take_id: TakeId, request: MixRequest) -> Result<MixWithJob> {
            let mix = self.run(move |library| library.request_mix(&id, &take_id, &request)).await?;
            self.jobs.wake();
            Ok(mix)
        }
        async fn retry_mix(&self, id: TrackId, take_id: TakeId, mix_id: String) -> Result<MixWithJob> {
            let mix = self.run(move |library| library.retry_mix(&id, &take_id, &mix_id)).await?;
            self.jobs.wake();
            Ok(mix)
        }
        async fn delete_mix(&self, id: TrackId, take_id: TakeId, mix_id: String) -> Result<()> {
            self.run(move |library| library.delete_mix(&id, &take_id, &mix_id)).await
        }
        async fn mix_audio(&self, id: TrackId, take_id: TakeId, mix_id: String, wav: bool) -> Result<Vec<u8>> {
            self.run(move |library| Ok(std::fs::read(library.mix_file(&id, &take_id, &mix_id, wav)?)?)).await
        }

        async fn lyrics(&self, id: TrackId) -> Result<Option<Lyrics>> {
            self.run(move |library| library.track_lyrics_only(&id)).await
        }
        async fn fetch_lyrics(&self, id: TrackId, fetch: LyricsFetch) -> Result<TrackLyrics> {
            self.run_async(move |library, services| async move {
                lyrics::fetch_lyrics(&library, &services, &id, fetch).await
            })
            .await
        }
        async fn save_manual_lyrics(&self, id: TrackId, text: String) -> Result<TrackLyrics> {
            self.run(move |library| library.save_manual_lyrics(&id, &serde_json::Value::String(text))).await
        }
        async fn save_lyrics_offset(&self, id: TrackId, offset_ms: i64) -> Result<Track> {
            crate::parse_lyrics_offset(&offset_ms.into())?;
            self.run(move |library| library.save_lyrics_offset(&id, offset_ms)).await
        }
        async fn search_songs(&self, id: TrackId, requested: SongGuess) -> Result<SongSearch> {
            self.run_async(move |library, services| async move {
                lyrics::search_songs(&library, &services, &id, requested).await
            })
            .await
        }
        async fn confirm_song(&self, id: TrackId, song: TrackSong, overwrite_manual: bool) -> Result<TrackLyrics> {
            self.run_async(move |library, services| async move {
                lyrics::confirm_song(&library, &services, &id, song, overwrite_manual).await
            })
            .await
        }
        async fn lyrics_settings(&self) -> Result<LyricsSettings> {
            let services = self.services.clone();
            self.run(move |library| lyrics::lyrics_settings(library, &services)).await
        }
        async fn set_default_lyrics_provider(&self, name: LyricsProviderName) -> Result<LyricsSettings> {
            let services = self.services.clone();
            self.run(move |library| lyrics::set_default_lyrics_provider(library, &services, name)).await
        }
        async fn settings(&self) -> Result<crate::AppSettings> {
            let services = self.services.clone();
            self.run(move |library| library.app_settings(&services)).await
        }
        async fn save_settings(&self, changes: crate::SettingsChanges) -> Result<crate::AppSettings> {
            let services = self.services.clone();
            self.run(move |library| library.save_settings(&services, &changes)).await
        }
        async fn save_backup(&self, to: std::path::PathBuf) -> Result<()> {
            self.run(move |library| library.write_backup(&to)).await
        }
        async fn memos(&self, query: String) -> Result<Vec<crate::MemoWithJob>> {
            self.run(move |library| library.memos(&query)).await
        }
        async fn memo(&self, id: String) -> Result<crate::MemoWithJob> {
            self.run(move |library| library.memo_with_job(&id)).await
        }
        async fn create_memo(&self, meta: crate::MemoMeta, audio: Audio) -> Result<crate::MemoWithJob> {
            self.run(move |library| library.create_memo(&meta, &audio)).await
        }
        async fn update_memo(&self, id: String, update: crate::MemoUpdate) -> Result<crate::MemoWithJob> {
            self.run(move |library| library.update_memo(&id, &update)).await
        }
        async fn delete_memo(&self, id: String) -> Result<()> {
            self.run(move |library| library.delete_memo(&id)).await
        }
        async fn memo_audio(&self, id: String) -> Result<Audio> {
            self.run(move |library| library.memo_audio(&id)).await
        }
        async fn export_memo(&self, id: String, format: Option<crate::AudioFormat>) -> Result<crate::MemoWithJob> {
            let memo = self.run(move |library| library.request_memo_export(&id, format)).await?;
            self.jobs.wake();
            Ok(memo)
        }
        async fn memo_export(&self, id: String) -> Result<Vec<u8>> {
            self.run(move |library| Ok(std::fs::read(library.memo_export(&id)?.0)?)).await
        }
        async fn memo_presets(&self) -> Result<Vec<crate::MemoPreset>> {
            self.run(|library| library.memo_presets()).await
        }
        async fn create_memo_preset(&self, preset: crate::MemoPresetCreate) -> Result<crate::MemoPreset> {
            self.run(move |library| library.create_memo_preset(&preset)).await
        }
        async fn delete_memo_preset(&self, id: String) -> Result<()> {
            self.run(move |library| library.delete_memo_preset(&id)).await
        }
        async fn restore_backup(&self, file: crate::BackupFile, confirmed: bool) -> Result<crate::RestoreOutcome> {
            let jobs = self.jobs.clone();
            self.run(move |library| {
                if !confirmed && library.has_tracks()? {
                    return Err(crate::restore_needs_confirmation());
                }
                match file {
                    crate::BackupFile::Path(path) => library.stage_restore(&path)?,
                    crate::BackupFile::Bytes(bytes) => {
                        let upload = library.dir().join(".restore-upload.tar.gz");
                        std::fs::write(&upload, bytes)?;
                        let staged = library.stage_restore(&upload);
                        let _ = std::fs::remove_file(&upload);
                        staged?
                    }
                }
                // No Job may run against the files as they move; the restored ones start afresh.
                jobs.while_held(|| library.apply_staged_restore())
            })
            .await?;
            Ok(crate::RestoreOutcome { restarting: false })
        }
    }
}
