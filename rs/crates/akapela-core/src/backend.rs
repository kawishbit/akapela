//! The boundary the UI talks to. Today there is one implementation, the Local
//! Library on this device; a Remote one (a self-hosted server, and the web
//! app's only option) will implement the same trait.

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;

use crate::{Adjustments, Audio, Error, Library, NewTake, Result, Take, Track, TrackId};

pub trait Backend: Clone + Send + Sync + 'static {
    fn tracks(&self) -> impl Future<Output = Result<Vec<Track>>> + Send;
    fn track(&self, id: TrackId) -> impl Future<Output = Result<Track>> + Send;
    fn import_file(&self, path: PathBuf) -> impl Future<Output = Result<Track>> + Send;
    fn delete_track(&self, id: TrackId) -> impl Future<Output = Result<()>> + Send;
    fn backing(&self, id: TrackId) -> impl Future<Output = Result<Audio>> + Send;
    fn set_adjustments(&self, id: TrackId, adjustments: Adjustments) -> impl Future<Output = Result<()>> + Send;
    fn takes(&self, id: TrackId) -> impl Future<Output = Result<Vec<Take>>> + Send;
    fn save_take(&self, id: TrackId, take: NewTake) -> impl Future<Output = Result<Take>> + Send;
}

/// The Library on this device. Decoding, WAV writes and SQLite all block, so
/// each call runs on its own thread and the UI only awaits the answer.
#[derive(Clone)]
pub struct LocalBackend {
    library: Arc<Library>,
}

/// Two handles are equal when they share one Library.
impl PartialEq for LocalBackend {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.library, &other.library)
    }
}

impl LocalBackend {
    pub fn new(library: Library) -> LocalBackend {
        LocalBackend { library: Arc::new(library) }
    }

    pub fn library(&self) -> &Library {
        &self.library
    }

    async fn run<T: Send + 'static>(&self, work: impl FnOnce(&Library) -> Result<T> + Send + 'static) -> Result<T> {
        let library = self.library.clone();
        let (reply, answer) = tokio::sync::oneshot::channel();
        std::thread::Builder::new()
            .name("akapela-library".into())
            .spawn(move || {
                let _ = reply.send(work(&library));
            })?;
        answer.await.map_err(|_| Error::Io(std::io::Error::other("library worker stopped")))?
    }
}

impl Backend for LocalBackend {
    async fn tracks(&self) -> Result<Vec<Track>> {
        self.run(|library| library.tracks()).await
    }
    async fn track(&self, id: TrackId) -> Result<Track> {
        self.run(move |library| library.track(&id)).await
    }
    async fn import_file(&self, path: PathBuf) -> Result<Track> {
        self.run(move |library| library.import_file(&path)).await
    }
    async fn delete_track(&self, id: TrackId) -> Result<()> {
        self.run(move |library| library.delete_track(&id)).await
    }
    async fn backing(&self, id: TrackId) -> Result<Audio> {
        self.run(move |library| library.backing(&id)).await
    }
    async fn set_adjustments(&self, id: TrackId, adjustments: Adjustments) -> Result<()> {
        self.run(move |library| library.set_adjustments(&id, adjustments)).await
    }
    async fn takes(&self, id: TrackId) -> Result<Vec<Take>> {
        self.run(move |library| library.takes(&id)).await
    }
    async fn save_take(&self, id: TrackId, take: NewTake) -> Result<Take> {
        self.run(move |library| library.save_take(&id, take)).await
    }
}
