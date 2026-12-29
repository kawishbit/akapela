//! Akapela's core: the domain, and the Library of Tracks and Takes.
//!
//! The domain modules (Adjustments, Tracks, Takes, Lyrics, links, error codes
//! and the parsers for every request) have no storage, so they compile for
//! the Web App too. The `local` feature adds the Library on this device:
//! SQLite with the Nuxt app's schema and migration history, audio decoding,
//! and `LocalBackend`, the boundary the UI talks to.

mod adjustments;
pub mod api;
mod backend;
mod backing;
mod backup;
#[cfg(feature = "local")]
pub mod bring_over;
pub mod cover;
mod error;
pub mod format;
pub mod i18n;
mod job_list;
mod library_types;
pub mod library_view;
mod links;
mod lyrics;
mod memo;
pub mod navigation;
mod parse;
mod playlist_import;
pub mod prefs;
mod queue;
mod records;
#[cfg(feature = "remote")]
mod remote;
mod services;
mod settings;
mod song;
pub mod song_time;
mod take;
mod track;
mod typed_number;
mod youtube_match;

#[cfg(feature = "local")]
pub mod audio_files;
#[cfg(feature = "local")]
pub mod decode;
pub mod env_file;
#[cfg(feature = "local")]
pub mod jobs;
#[cfg(feature = "local")]
pub(crate) mod library;
#[cfg(feature = "local")]
pub mod migrate;
#[cfg(feature = "local")]
pub mod playlists;
#[cfg(feature = "local")]
pub mod providers;
#[cfg(feature = "local")]
pub mod tools;
#[cfg(feature = "local")]
pub mod ytdlp;

pub use adjustments::*;
pub use akapela_dsp::Audio;
pub use backend::Backend;
pub use backing::*;
pub use backup::*;
pub use error::*;
pub use job_list::*;
pub use library_types::*;
pub use links::*;
pub use lyrics::*;
pub use memo::*;
pub use playlist_import::*;
pub use queue::*;
pub use records::*;
#[cfg(feature = "remote")]
pub use remote::RemoteBackend;
pub use services::*;
pub use settings::*;
pub use song::*;
pub use take::*;
pub use track::*;
pub use typed_number::*;
pub use youtube_match::*;

#[cfg(feature = "local")]
pub use backend::LocalBackend;
#[cfg(feature = "local")]
pub use library::{BACKING_BASENAME, DATABASE_FILE, INSTRUMENTAL_BASENAME, Library, VOCALS_BASENAME};
