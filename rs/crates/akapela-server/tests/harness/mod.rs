//! Runs the real router in-process over a fresh Library in a temp folder,
//! with fakes for everything outside it, so no test touches the network.
//! The Rust counterpart of the Nuxt suite's `tests/api/harness.ts`: every
//! slice's API tests are written against it.

#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use akapela_core::{
    BoxFuture, FetchedImage, FetchedLyrics, Images, Library, LocalBackend, LyricsProvider, LyricsProviderName,
    Playlist, PlaylistLink, PlaylistReader, Result, Services, SongMatch, SongSearchQuery, SourceFetcher,
    SourceMetadata, TrackSong, YoutubeSearchResult,
};
use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

/// A Lyrics Provider standing in for a remote one. A search returns the
/// Songs whose title it was asked for, so a wrong reading of a video title
/// ("Yesterday - The Beatles" read artist first) comes back empty, as it would.
pub struct FakeLyricsProvider {
    pub name: LyricsProviderName,
    /// Every Song the fake knows.
    pub songs: Mutex<Vec<SongMatch>>,
    /// Lyrics per Song title, lower case. A Song not here has none.
    pub lyrics: Mutex<std::collections::HashMap<String, FetchedLyrics>>,
    /// When set, the matching call fails with it instead of answering.
    pub search_error: Mutex<Option<akapela_core::Error>>,
    pub fetch_error: Mutex<Option<akapela_core::Error>>,
    /// Whether it is configured here, as a token would decide.
    pub available: std::sync::atomic::AtomicBool,
    pub searched: Mutex<Vec<SongSearchQuery>>,
    /// When set, a search also needs the artist it was asked for to be the Song's.
    pub match_artist: std::sync::atomic::AtomicBool,
}

impl FakeLyricsProvider {
    pub fn new(name: LyricsProviderName) -> FakeLyricsProvider {
        FakeLyricsProvider {
            name,
            songs: Mutex::default(),
            lyrics: Mutex::default(),
            search_error: Mutex::default(),
            fetch_error: Mutex::default(),
            available: true.into(),
            searched: Mutex::default(),
            match_artist: false.into(),
        }
    }

    pub fn set_available(&self, available: bool) {
        self.available.store(available, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn knows(&self, songs: Vec<SongMatch>) {
        *self.songs.lock().unwrap() = songs;
    }

    pub fn has_lyrics(&self, title: &str, lyrics: FetchedLyrics) {
        self.lyrics.lock().unwrap().insert(title.to_lowercase(), lyrics);
    }

    /// A provider that cannot be reached, as `provider_unreachable` words it.
    pub fn unreachable(&self) -> akapela_core::Error {
        akapela_core::providers::provider_unreachable(self.name, "HTTP 503")
    }
}

impl LyricsProvider for FakeLyricsProvider {
    fn name(&self) -> LyricsProviderName {
        self.name
    }
    fn available(&self) -> bool {
        self.available.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn search_songs(&self, query: SongSearchQuery) -> BoxFuture<'_, Result<Vec<SongMatch>>> {
        let wanted = query.guess.title.trim().to_lowercase();
        let artist = query.guess.artist.trim().to_lowercase();
        let match_artist = self.match_artist.load(std::sync::atomic::Ordering::SeqCst);
        self.searched.lock().unwrap().push(query);
        let answer = match self.search_error.lock().unwrap().clone() {
            Some(error) => Err(error),
            None => Ok(self
                .songs
                .lock()
                .unwrap()
                .iter()
                .filter(|s| s.song.title.to_lowercase() == wanted)
                .filter(|s| !match_artist || s.song.artist.to_lowercase() == artist)
                .cloned()
                .collect()),
        };
        Box::pin(async move { answer })
    }
    fn fetch_lyrics(&self, song: TrackSong) -> BoxFuture<'_, Result<Option<FetchedLyrics>>> {
        let answer = match self.fetch_error.lock().unwrap().clone() {
            Some(error) => Err(error),
            None => Ok(self.lyrics.lock().unwrap().get(&song.title.to_lowercase()).cloned()),
        };
        Box::pin(async move { answer })
    }
}

/// A Song the fake knows, with the detail a real provider fills in.
pub fn song_match(artist: &str, title: &str, provider: LyricsProviderName) -> SongMatch {
    SongMatch {
        song: TrackSong {
            artist: artist.into(),
            title: title.into(),
            provider_ids: akapela_core::SongProviderIds::from([(provider, format!("{artist}:{title}"))]),
            album_art_url: None,
        },
        album: None,
        duration_ms: None,
        instrumental: false,
    }
}

/// Spotify: answers every read with `playlist`, or refuses with `error`.
/// A YouTube playlist goes through the real reader, over `FakeSources`.
#[derive(Default)]
pub struct FakePlaylistReader {
    pub playlist: Mutex<Option<Playlist>>,
    pub error: Mutex<Option<akapela_core::Error>>,
    pub read: Mutex<Vec<PlaylistLink>>,
}

impl PlaylistReader for FakePlaylistReader {
    fn read(&self, link: PlaylistLink) -> BoxFuture<'_, Result<Playlist>> {
        self.read.lock().unwrap().push(link);
        let answer = match self.error.lock().unwrap().clone() {
            Some(error) => Err(error),
            None => self
                .playlist
                .lock()
                .unwrap()
                .clone()
                .ok_or_else(|| akapela_core::Error::new(akapela_core::ErrorCode::playlistNotFound, "No playlist")),
        };
        Box::pin(async move { answer })
    }
}

/// yt-dlp: answers `metadata` for any link, and writes `audio` as the
/// original where it is asked to, reporting progress on the way.
pub struct FakeSources {
    pub metadata: Mutex<SourceMetadata>,
    pub audio: Mutex<Vec<u8>>,
    /// The original's extension.
    pub extension: Mutex<String>,
    /// When set, the matching step fails with it instead.
    pub metadata_error: Mutex<Option<akapela_core::Error>>,
    pub download_error: Mutex<Option<akapela_core::Error>>,
    /// Links asked about, in order: metadata and download alike.
    pub fetched: Mutex<Vec<String>>,
    pub results: Mutex<Vec<YoutubeSearchResult>>,
    pub searched: Mutex<Vec<String>>,
    /// What `-J --flat-playlist` prints for any playlist; none is "does not exist".
    pub playlist: Mutex<Option<String>>,
    /// Playlist links listed, in order.
    pub listed: Mutex<Vec<String>>,
    pub updatable: std::sync::atomic::AtomicBool,
    /// Holds the download until it is cleared, so a test can cancel mid-download.
    pub hold: std::sync::atomic::AtomicBool,
}

impl Default for FakeSources {
    fn default() -> Self {
        FakeSources {
            metadata: Mutex::new(SourceMetadata {
                title: "Fake Video".into(),
                duration_ms: Some(1000),
                thumbnail_url: None,
                song: None,
            }),
            audio: Mutex::default(),
            extension: Mutex::new("wav".into()),
            metadata_error: Mutex::default(),
            download_error: Mutex::default(),
            fetched: Mutex::default(),
            results: Mutex::default(),
            searched: Mutex::default(),
            playlist: Mutex::default(),
            listed: Mutex::default(),
            updatable: false.into(),
            hold: false.into(),
        }
    }
}

impl SourceFetcher for FakeSources {
    fn fetch_metadata(&self, url: &str, _: &dyn Fn() -> bool) -> Result<SourceMetadata> {
        self.fetched.lock().unwrap().push(url.to_owned());
        if let Some(error) = self.metadata_error.lock().unwrap().clone() {
            return Err(error);
        }
        Ok(self.metadata.lock().unwrap().clone())
    }

    fn download_audio(
        &self,
        url: &str,
        into: &std::path::Path,
        progress: &mut dyn FnMut(f64),
        cancelled: &dyn Fn() -> bool,
    ) -> Result<std::path::PathBuf> {
        self.fetched.lock().unwrap().push(url.to_owned());
        progress(0.5);
        while self.hold.load(std::sync::atomic::Ordering::SeqCst) {
            if cancelled() {
                return Err(akapela_core::Error::unexpected("cancelled"));
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if let Some(error) = self.download_error.lock().unwrap().clone() {
            return Err(error);
        }
        let path = into.join(format!("original.{}", self.extension.lock().unwrap()));
        std::fs::write(&path, self.audio.lock().unwrap().as_slice())?;
        progress(1.0);
        Ok(path)
    }

    fn search_youtube(&self, query: &str, _: &dyn Fn() -> bool) -> Result<Vec<YoutubeSearchResult>> {
        self.searched.lock().unwrap().push(query.to_owned());
        Ok(self.results.lock().unwrap().clone())
    }

    fn list_playlist(&self, url: &str, _: usize, _: &dyn Fn() -> bool) -> Result<String> {
        self.listed.lock().unwrap().push(url.to_owned());
        self.playlist.lock().unwrap().clone().ok_or_else(|| {
            akapela_core::Error::new(akapela_core::ErrorCode::ytDlpFailed, "YouTube said: The playlist does not exist.")
        })
    }

    fn updatable(&self) -> bool {
        self.updatable.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn update(&self) -> Result<String> {
        if self.updatable() {
            Ok("2099.01.01".into())
        } else {
            Err(akapela_core::Error::new(akapela_core::ErrorCode::ytDlpNotManaged, "not managed"))
        }
    }
}

/// The web as far as cover art is concerned.
pub struct FakeImages {
    pub requested: Mutex<Vec<String>>,
    pub image: Mutex<FetchedImage>,
    /// When set, every fetch fails, as art that will not load does.
    pub fail: std::sync::atomic::AtomicBool,
}

impl Default for FakeImages {
    fn default() -> Self {
        FakeImages {
            requested: Mutex::default(),
            fail: false.into(),
            image: Mutex::new(FetchedImage {
                content_type: "image/jpeg".into(),
                bytes: vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46],
            }),
        }
    }
}

impl Images for FakeImages {
    fn fetch(&self, url: String) -> BoxFuture<'_, Result<FetchedImage>> {
        self.requested.lock().unwrap().push(url);
        let image = self.image.lock().unwrap().clone();
        let fail = self.fail.load(std::sync::atomic::Ordering::SeqCst);
        Box::pin(async move {
            if fail { Err(akapela_core::Error::unexpected("The album art answered HTTP 503")) } else { Ok(image) }
        })
    }
}

pub struct TestApi {
    pub dir: tempfile::TempDir,
    pub backend: LocalBackend,
    pub lrclib: Arc<FakeLyricsProvider>,
    pub genius: Arc<FakeLyricsProvider>,
    /// Spotify, faked as a reader.
    pub spotify: Arc<FakePlaylistReader>,
    pub sources: Arc<FakeSources>,
    pub images: Arc<FakeImages>,
    router: Router,
}

pub struct TestResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl TestResponse {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|e| panic!("not JSON ({e}): {:?}", String::from_utf8_lossy(&self.body)))
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|value| value.to_str().ok())
    }
}

impl TestApi {
    /// On a machine like the Nuxt tests' own: eight cores, no GPU.
    pub fn new() -> TestApi {
        TestApi::on(akapela_core::Hardware { cores: 8, gpu: None })
    }

    /// On a machine with this hardware.
    pub fn on(hardware: akapela_core::Hardware) -> TestApi {
        let dir = tempfile::tempdir().unwrap();
        let lrclib = Arc::new(FakeLyricsProvider::new(LyricsProviderName::Lrclib));
        let genius = Arc::new(FakeLyricsProvider::new(LyricsProviderName::Genius));
        let spotify = Arc::new(FakePlaylistReader::default());
        let sources = Arc::new(FakeSources::default());
        let images = Arc::new(FakeImages::default());
        let services = Services {
            lyrics_providers: vec![lrclib.clone(), genius.clone()],
            playlist_reader: Arc::new(akapela_core::playlists::ServicePlaylistReader {
                spotify: spotify.clone(),
                youtube: Arc::new(akapela_core::playlists::YoutubePlaylistReader::new(sources.clone())),
            }),
            sources: sources.clone(),
            images: images.clone(),
            hardware,
        };
        let backend = LocalBackend::new(Library::open(dir.path()).unwrap(), services);
        let router = akapela_server::router(backend.clone());
        TestApi { dir, backend, lrclib, genius, spotify, sources, images, router }
    }

    /// Also serves the Web App built into `dir`, as `--web` does.
    pub fn with_web(mut self, dir: &std::path::Path) -> TestApi {
        self.router = akapela_server::with_web(self.router, dir);
        self
    }

    /// Runs `hook` after a restore, as `main` does to exit for its supervisor.
    pub fn with_after_restore(mut self, hook: impl Fn() + Send + Sync + 'static) -> TestApi {
        self.router = self.router.layer(axum::Extension(akapela_server::AfterRestore(Arc::new(hook))));
        self
    }

    pub fn library(&self) -> &Library {
        self.backend.library()
    }

    pub async fn request(
        &self,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> TestResponse {
        let mut request = Request::builder().method(method).uri(path);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let body = match body {
            Some(json) => {
                request = request.header("content-type", "application/json");
                Body::from(json.to_string())
            }
            None => Body::empty(),
        };
        let response = self.router.clone().oneshot(request.body(body).unwrap()).await.unwrap();
        let (parts, body) = response.into_parts();
        TestResponse {
            status: parts.status,
            headers: parts.headers,
            body: body.collect().await.unwrap().to_bytes().to_vec(),
        }
    }

    pub async fn get(&self, path: &str) -> TestResponse {
        self.request(Method::GET, path, &[], None).await
    }

    pub async fn put(&self, path: &str, body: Value) -> TestResponse {
        self.request(Method::PUT, path, &[], Some(body)).await
    }

    pub async fn post(&self, path: &str, body: Value) -> TestResponse {
        self.request(Method::POST, path, &[], Some(body)).await
    }

    /// A multipart body with these `(name, file name, bytes)` parts, as a
    /// browser's FormData sends it.
    pub async fn multipart(&self, method: Method, path: &str, parts: &[(&str, Option<&str>, &[u8])]) -> TestResponse {
        const BOUNDARY: &str = "akapela-test-boundary";
        let mut body = Vec::new();
        for (name, file_name, bytes) in parts {
            body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
            let file = file_name.map(|f| format!("; filename=\"{f}\"")).unwrap_or_default();
            body.extend_from_slice(format!("Content-Disposition: form-data; name=\"{name}\"{file}\r\n\r\n").as_bytes());
            body.extend_from_slice(bytes);
            body.extend_from_slice(b"\r\n");
        }
        body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", format!("multipart/form-data; boundary={BOUNDARY}"))
            .body(Body::from(body))
            .unwrap();
        let response = self.router.clone().oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        TestResponse {
            status: parts.status,
            headers: parts.headers,
            body: body.collect().await.unwrap().to_bytes().to_vec(),
        }
    }

    /// Uploads a Take the way the Nuxt app's Sing page did.
    pub async fn upload_take(&self, track_id: &str, wav: &[u8], meta: &Value) -> TestResponse {
        let meta = meta.to_string();
        self.multipart(
            Method::POST,
            &format!("/api/tracks/{track_id}/takes"),
            &[("file", Some("take.wav"), wav), ("meta", None, meta.as_bytes())],
        )
        .await
    }

    pub async fn del(&self, path: &str) -> TestResponse {
        self.request(Method::DELETE, path, &[], None).await
    }

    /// Serves the router on a real port, for a Remote backend to talk to.
    /// Answers the origin; the server stops with the test's runtime.
    pub async fn serve(&self) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let router = self.router.clone();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        origin
    }
}

/// A second of a 440 Hz tone, for Tracks that need real audio.
pub fn tone(seconds: f32, rate: u32, channels: usize) -> akapela_core::Audio {
    let frames = (seconds * rate as f32) as usize;
    let samples = (0..frames)
        .flat_map(|i| {
            let s = (i as f32 / rate as f32 * 440.0 * std::f32::consts::TAU).sin() * 0.5;
            std::iter::repeat_n(s, channels)
        })
        .collect();
    akapela_core::Audio { samples, sample_rate: rate, channels }
}
