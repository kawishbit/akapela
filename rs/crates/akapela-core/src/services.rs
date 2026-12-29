//! What the Library reaches outside itself for: Lyrics Providers, playlist
//! pages, Sources (yt-dlp) and images. Each sits behind a trait so tests
//! answer it with a fake and nothing in a test touches the network.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::{
    Error, ErrorCode, LyricsKind, LyricsLine, LyricsProviderName, PlaylistKind, PlaylistLink, Result, SongGuess,
    TrackSong,
};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What a Lyrics Provider is asked: a guessed Song, and the Backing Track's
/// length, which providers rank matches by.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongSearchQuery {
    #[serde(flatten)]
    pub guess: SongGuess,
    pub duration_ms: Option<i64>,
}

/// A Song a provider knows, with what helps pick between matches.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongMatch {
    #[serde(flatten)]
    pub song: TrackSong,
    pub album: Option<String>,
    pub duration_ms: Option<i64>,
    /// The provider says this recording has no vocals, so no words to offer.
    pub instrumental: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FetchedLyrics {
    pub kind: LyricsKind,
    pub lines: Vec<LyricsLine>,
}

/// Where Lyrics come from. A provider that needs a credential the self-hoster
/// has not configured is still listed, but not `available`.
pub trait LyricsProvider: Send + Sync {
    fn name(&self) -> LyricsProviderName;
    fn available(&self) -> bool;
    /// Songs matching the guess, best first.
    fn search_songs(&self, query: SongSearchQuery) -> BoxFuture<'_, Result<Vec<SongMatch>>>;
    /// The Lyrics of a confirmed Song, or `None` when the provider has none.
    fn fetch_lyrics(&self, song: TrackSong) -> BoxFuture<'_, Result<Option<FetchedLyrics>>>;
}

/// One song as a service lists it, before anything in Akapela is made of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistSong {
    /// The service's own id; a YouTube video's id.
    pub service_id: String,
    /// As the service writes it; a YouTube video's channel.
    pub artist: String,
    pub title: String,
    /// 0 when the listing did not say.
    pub duration_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Playlist {
    pub name: String,
    pub kind: PlaylistKind,
    /// How many songs the service says it has, when it said.
    pub total: Option<i64>,
    /// How many it listed that cannot be imported and are not in `songs`.
    pub left_out: i64,
    pub songs: Vec<PlaylistSong>,
}

/// Reads a playlist or album from another service.
pub trait PlaylistReader: Send + Sync {
    fn read(&self, link: PlaylistLink) -> BoxFuture<'_, Result<Playlist>>;
}

/// What a YouTube video says of itself, before its audio is fetched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceMetadata {
    pub title: String,
    pub duration_ms: Option<i64>,
    /// Its artwork, which becomes the Track's cover unless the singer picked one.
    pub thumbnail_url: Option<String>,
    /// The Song YouTube itself names for the video, when it names one. Never guessed.
    pub song: Option<SongGuess>,
}

/// One of YouTube's results for a search.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YoutubeSearchResult {
    pub url: String,
    pub title: String,
    pub uploader: Option<String>,
    pub duration_ms: Option<i64>,
}

/// Where a Track's audio comes from: yt-dlp, in the real thing. Each call
/// blocks, and runs on a Job's thread; `cancelled` is polled, and a cancel
/// stops whatever was started.
pub trait SourceFetcher: Send + Sync {
    fn fetch_metadata(&self, url: &str, cancelled: &dyn Fn() -> bool) -> Result<SourceMetadata>;
    /// Downloads the video's audio into `into` as `original.<ext>`, reporting the fraction done.
    fn download_audio(
        &self,
        url: &str,
        into: &std::path::Path,
        progress: &mut dyn FnMut(f64),
        cancelled: &dyn Fn() -> bool,
    ) -> Result<std::path::PathBuf>;
    /// YouTube's first results for a search, listings only.
    fn search_youtube(&self, query: &str, cancelled: &dyn Fn() -> bool) -> Result<Vec<YoutubeSearchResult>>;
    /// A playlist's listing as yt-dlp prints it, at most `limit` entries.
    fn list_playlist(&self, url: &str, limit: usize, cancelled: &dyn Fn() -> bool) -> Result<String>;
    /// Whether Settings may replace the yt-dlp behind this.
    fn updatable(&self) -> bool {
        false
    }
    /// Replaces yt-dlp with its latest release; answers the version that landed.
    fn update(&self) -> Result<String> {
        Err(Error::new(
            ErrorCode::ytDlpNotManaged,
            "This Akapela does not manage its own yt-dlp. Rebuild the image to update it.",
        ))
    }
}

/// An image from the web: album art.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchedImage {
    pub content_type: String,
    pub bytes: Vec<u8>,
}

pub trait Images: Send + Sync {
    fn fetch(&self, url: String) -> BoxFuture<'_, Result<FetchedImage>>;
}

/// Everything outside the Library, together.
#[derive(Clone)]
pub struct Services {
    pub lyrics_providers: Vec<Arc<dyn LyricsProvider>>,
    pub playlist_reader: Arc<dyn PlaylistReader>,
    pub sources: Arc<dyn SourceFetcher>,
    pub images: Arc<dyn Images>,
    /// The machine Akapela runs on, which every Separation choice describes.
    pub hardware: crate::Hardware,
}

impl Services {
    /// No way out: every outside call is refused. What a Library has until
    /// the slices that reach out are built.
    pub fn offline() -> Services {
        Services {
            lyrics_providers: vec![],
            playlist_reader: Arc::new(Offline),
            sources: Arc::new(Offline),
            images: Arc::new(Offline),
            hardware: crate::Hardware::detect(),
        }
    }
}

struct Offline;

fn offline<T>(code: ErrorCode, what: &str) -> BoxFuture<'static, Result<T>> {
    let error = Error::new(code, format!("{what} is not available in this build yet."));
    Box::pin(async move { Err(error) })
}

impl PlaylistReader for Offline {
    fn read(&self, _: PlaylistLink) -> BoxFuture<'_, Result<Playlist>> {
        offline(ErrorCode::playlistUnreadable, "Reading playlists")
    }
}

fn no_youtube<T>() -> Result<T> {
    Err(Error::new(ErrorCode::ytDlpFailed, "Importing from YouTube is not available here."))
}

impl SourceFetcher for Offline {
    fn fetch_metadata(&self, _: &str, _: &dyn Fn() -> bool) -> Result<SourceMetadata> {
        no_youtube()
    }
    fn download_audio(
        &self,
        _: &str,
        _: &std::path::Path,
        _: &mut dyn FnMut(f64),
        _: &dyn Fn() -> bool,
    ) -> Result<std::path::PathBuf> {
        no_youtube()
    }
    fn search_youtube(&self, _: &str, _: &dyn Fn() -> bool) -> Result<Vec<YoutubeSearchResult>> {
        no_youtube()
    }
    fn list_playlist(&self, _: &str, _: usize, _: &dyn Fn() -> bool) -> Result<String> {
        no_youtube()
    }
}

impl Images for Offline {
    fn fetch(&self, _: String) -> BoxFuture<'_, Result<FetchedImage>> {
        offline(ErrorCode::unexpected, "Fetching images")
    }
}

impl Services {
    /// The Lyrics Provider of that name, when this Akapela can reach it: it was
    /// built, and has any credential it needs. Manual is never one.
    pub fn lyrics_provider(&self, name: LyricsProviderName) -> Option<Arc<dyn LyricsProvider>> {
        self.lyrics_providers.iter().find(|provider| provider.name() == name && provider.available()).cloned()
    }

    /// Whether a Track can be put on this provider. Manual always can.
    pub fn offers(&self, name: LyricsProviderName) -> bool {
        name == LyricsProviderName::Manual || self.lyrics_provider(name).is_some()
    }

    /// The providers this Akapela offers, and the default new Tracks start on,
    /// which falls back to LRCLIB when the one saved is no longer configured.
    pub fn lyrics_settings(&self, saved_default: LyricsProviderName) -> crate::LyricsSettings {
        let lyrics_providers: Vec<_> =
            LyricsProviderName::ALL.iter().copied().filter(|name| self.offers(*name)).collect();
        let default_lyrics_provider =
            if lyrics_providers.contains(&saved_default) { saved_default } else { LyricsProviderName::default() };
        crate::LyricsSettings { default_lyrics_provider, lyrics_providers, yt_dlp_updatable: self.sources.updatable() }
    }
}
