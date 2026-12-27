//! The boundary the UI talks to. `LocalBackend` is the Library on this
//! device; `RemoteBackend` is a Server over HTTP, and the Web App's only
//! option. Both answer with the same types.

use std::future::Future;

#[cfg(feature = "local")]
use crate::Audio;
use crate::cover::PosterField;
use crate::{
    Adjustments, Job, JobListEntry, MixRequest, MixWithJob, NewTake, Result, Take, TakeId, TakeReviewUpdate, Track,
    TrackDetails, TrackId, TrackWithJob,
};
use crate::{Preset, PresetCreate};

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
}

#[cfg(feature = "local")]
pub use local::LocalBackend;

#[cfg(feature = "local")]
mod local {
    use std::sync::Arc;

    use super::*;
    use crate::jobs::{Jobs, NewJob};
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
            let jobs = Arc::new(Jobs::new(library.clone()));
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
    }
}
