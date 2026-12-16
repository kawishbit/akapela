//! Akapela's core: the Library of Tracks and Takes, kept on this device.
//!
//! Every app holds its own Library (local-first). `Library` is the storage;
//! `Backend` is the boundary the UI talks to, so a Remote backend that syncs
//! with a server can stand in for the Local one later without the UI changing.

mod backend;
pub mod decode;
mod library;

pub use akapela_dsp::{Adjustments, Audio};
pub use backend::{Backend, LocalBackend};
pub use library::Library;

/// A Track's identifier: a UUIDv7, so ids sort by creation and never collide
/// across devices that sync.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TrackId(pub String);

/// A Take's identifier, made the same way as a `TrackId`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TakeId(pub String);

impl std::fmt::Display for TrackId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::fmt::Display for TakeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// An entry in the Library, created by importing one Source.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub id: TrackId,
    pub title: String,
    pub artist: Option<String>,
    /// Length of the Backing Track.
    pub duration_ms: u64,
    /// The original upload's file name. YouTube Sources come later.
    pub source_ref: String,
    /// The last Adjustments used on this Track, restored when it is opened again.
    pub adjustments: Adjustments,
    /// Milliseconds since the Unix epoch.
    pub created_at: i64,
}

/// One recorded attempt at singing a Track: the dry vocal, where in the
/// Backing Track it began, and the Adjustments heard while singing.
#[derive(Clone, Debug, PartialEq)]
pub struct Take {
    pub id: TakeId,
    pub track_id: TrackId,
    /// Backing Track position the first sample was sung at.
    pub start_position_ms: u64,
    pub duration_ms: u64,
    pub adjustments: Adjustments,
    pub created_at: i64,
}

/// A Take as the engine hands it over, before the Library stores it.
#[derive(Clone, Debug)]
pub struct NewTake {
    /// The dry vocal, at the microphone's own rate.
    pub audio: Audio,
    pub start_position_seconds: f64,
    pub adjustments: Adjustments,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no such Track")]
    TrackNotFound,
    #[error("could not read this audio: {0}")]
    Decode(String),
    #[error("database: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("file: {0}")]
    Io(#[from] std::io::Error),
    /// A WAV file could not be written or read back.
    #[error("WAV: {0}")]
    Wav(String),
}

impl Error {
    pub(crate) fn wav(error: impl std::fmt::Display) -> Error {
        Error::Wav(error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
