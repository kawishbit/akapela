//! Which backend the app talks to: the Library on this device (Standalone),
//! or a Server (Connected). One enum rather than a trait object, so each call
//! is a plain match.

#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

use akapela_core::{Adjustments, Backend, Job, JobListEntry, RemoteBackend, Result, Take, Track, TrackId};
#[cfg(not(target_arch = "wasm32"))]
use akapela_core::{Audio, Library, LocalBackend, NewTake, Services};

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
        let backend = LocalBackend::new(library, Services::offline());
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
    async fn tracks(&self, query: String) -> Result<Vec<Track>> {
        each!(self, backend => backend.tracks(query).await)
    }
    async fn track(&self, id: TrackId) -> Result<Track> {
        each!(self, backend => backend.track(id).await)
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
    #[cfg(not(target_arch = "wasm32"))]
    async fn import_file(&self, path: PathBuf) -> Result<Track> {
        each!(self, backend => backend.import_file(path).await)
    }
    #[cfg(not(target_arch = "wasm32"))]
    async fn save_take(&self, id: TrackId, take: NewTake) -> Result<Take> {
        each!(self, backend => backend.save_take(id, take).await)
    }
}
