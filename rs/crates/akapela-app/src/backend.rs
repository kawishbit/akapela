//! Which backend the app talks to: the Library on this device (Standalone),
//! or a Server (Connected). One enum rather than a trait object, so each call
//! is a plain match.

use std::path::PathBuf;

use akapela_core::{
    Adjustments, Audio, Backend, Library, LocalBackend, NewTake, RemoteBackend, Result, Services, Take, Track, TrackId,
};

#[derive(Clone, PartialEq)]
pub enum AppBackend {
    Local(LocalBackend),
    Remote(RemoteBackend),
}

impl AppBackend {
    /// A Server when `AKAPELA_SERVER` names one, else the Library in `data_dir`.
    pub fn choose(data_dir: PathBuf) -> std::result::Result<AppBackend, String> {
        if let Ok(origin) = std::env::var("AKAPELA_SERVER") {
            return Ok(AppBackend::Remote(RemoteBackend::new(origin)));
        }
        let library = Library::open(&data_dir)
            .map_err(|error| format!("Could not open the Library in {}: {error}", data_dir.display()))?;
        Ok(AppBackend::Local(LocalBackend::new(library, Services::offline())))
    }
}

macro_rules! each {
    ($self:ident, $backend:ident => $call:expr) => {
        match $self {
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
    async fn backing(&self, id: TrackId) -> Result<Audio> {
        each!(self, backend => backend.backing(id).await)
    }
    async fn import_file(&self, path: PathBuf) -> Result<Track> {
        each!(self, backend => backend.import_file(path).await)
    }
    async fn save_take(&self, id: TrackId, take: NewTake) -> Result<Take> {
        each!(self, backend => backend.save_take(id, take).await)
    }
}
