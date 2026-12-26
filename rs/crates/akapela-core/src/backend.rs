//! The boundary the UI talks to. `LocalBackend` is the Library on this
//! device; `RemoteBackend` is a Server over HTTP, and the Web App's only
//! option. Both answer with the same types.

use std::future::Future;
#[cfg(feature = "local")]
use std::path::PathBuf;

use crate::{Adjustments, Result, Take, Track, TrackId};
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
    use crate::{Error, Library, Services};

    /// The Library on this device. Decoding, file writes and SQLite all block,
    /// so each call runs on its own thread and the caller only awaits the answer.
    #[derive(Clone)]
    pub struct LocalBackend {
        library: Arc<Library>,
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
            LocalBackend { library: Arc::new(library), services }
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
