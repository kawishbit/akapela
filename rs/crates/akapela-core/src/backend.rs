//! The boundary the UI talks to. `LocalBackend` is the Library on this
//! device; `RemoteBackend` is a Server over HTTP, and the Web App's only
//! option. Both answer with the same types.

use std::future::Future;
#[cfg(feature = "local")]
use std::path::PathBuf;

use crate::{Adjustments, Job, JobListEntry, Result, Take, Track, TrackId};
#[cfg(feature = "local")]
use crate::{Audio, NewTake};

/// What every backend offers. The futures are not `Send`, since the Web App's
/// HTTP calls cannot be; a caller that needs `Send` uses a concrete backend.
pub trait Backend: Clone + 'static {
    /// Every Track, newest first, narrowed to titles or artists containing `query`.
    fn tracks(&self, query: String) -> impl Future<Output = Result<Vec<Track>>>;
    fn track(&self, id: TrackId) -> impl Future<Output = Result<Track>>;
    fn delete_track(&self, id: TrackId) -> impl Future<Output = Result<()>>;
    /// Remembers the Adjustments last used on a Track, and answers with the Track.
    fn set_adjustments(&self, id: TrackId, adjustments: Adjustments) -> impl Future<Output = Result<Track>>;
    fn takes(&self, id: TrackId) -> impl Future<Output = Result<Vec<Take>>>;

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
    #[cfg(feature = "local")]
    fn import_file(&self, path: PathBuf) -> impl Future<Output = Result<Track>>;
    #[cfg(feature = "local")]
    fn save_take(&self, id: TrackId, take: NewTake) -> impl Future<Output = Result<Take>>;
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
        async fn tracks(&self, query: String) -> Result<Vec<Track>> {
            self.run(move |library| {
                Ok(library.tracks()?.into_iter().filter(|track| crate::api::track_matches(track, &query)).collect())
            })
            .await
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
        async fn import_file(&self, path: PathBuf) -> Result<Track> {
            self.run(move |library| library.import_file(&path)).await
        }
        async fn save_take(&self, id: TrackId, take: NewTake) -> Result<Take> {
            self.run(move |library| library.save_take(&id, take)).await
        }
    }
}
