//! The real things behind `Services`: LRCLIB and Genius as Lyrics Providers,
//! and album art from the web. Each speaks HTTP through `Http`, so a test
//! hands it canned answers and only `ReqwestHttp` ever touches the network.

mod genius;
mod genius_page;
mod lrclib;

use std::sync::Arc;

pub use genius::Genius;
pub use genius_page::lyrics_from_genius_page;
pub use lrclib::Lrclib;

use crate::{BoxFuture, CodedFailure, Error, ErrorCode, FetchedImage, Images, LyricsProviderName, Result, Services};

/// The environment variable that turns Genius on, as it did for the Nuxt app.
pub const GENIUS_TOKEN_VARIABLE: &str = "AKAPELA_GENIUS_TOKEN";

/// What came back from a GET.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    /// The `content-type` without its parameters, lower case; empty when absent.
    pub content_type: String,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// A GET over the network. `Err` is the request not getting an answer at
/// all, worded for the Details under a failure.
pub trait Http: Send + Sync {
    fn get(
        &self,
        url: String,
        headers: Vec<(&'static str, String)>,
    ) -> BoxFuture<'_, std::result::Result<HttpResponse, String>>;
}

/// `Http` over reqwest.
pub struct ReqwestHttp {
    client: reqwest::Client,
}

impl Default for ReqwestHttp {
    fn default() -> Self {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .build()
            .expect("an HTTP client with a timeout builds");
        ReqwestHttp { client }
    }
}

impl Http for ReqwestHttp {
    fn get(
        &self,
        url: String,
        headers: Vec<(&'static str, String)>,
    ) -> BoxFuture<'_, std::result::Result<HttpResponse, String>> {
        Box::pin(async move {
            let mut request = self.client.get(&url);
            for (name, value) in headers {
                request = request.header(name, value);
            }
            let response = request.send().await.map_err(|error| error.to_string())?;
            let status = response.status().as_u16();
            let content_type = response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .map(media_type)
                .unwrap_or_default();
            let body = response.bytes().await.map_err(|error| error.to_string())?.to_vec();
            Ok(HttpResponse { status, content_type, body })
        })
    }
}

/// `image/jpeg; charset=x` as `image/jpeg`.
pub fn media_type(header: &str) -> String {
    header.split(';').next().unwrap_or_default().trim().to_lowercase()
}

/// A provider that is reachable but unhappy, or not reachable at all, so the
/// singer sees why rather than a blank list.
pub fn provider_unreachable(provider: LyricsProviderName, detail: &str) -> Error {
    let label = provider.label();
    Error::coded(
        CodedFailure::new(ErrorCode::lyricsProviderUnreachable).with("provider", label),
        format!("{label} could not be reached: {detail}"),
    )
}

/// Album art, fetched over `Http`.
pub struct HttpImages {
    http: Arc<dyn Http>,
}

impl HttpImages {
    pub fn new(http: Arc<dyn Http>) -> HttpImages {
        HttpImages { http }
    }
}

impl Images for HttpImages {
    fn fetch(&self, url: String) -> BoxFuture<'_, Result<FetchedImage>> {
        Box::pin(async move {
            let response = self
                .http
                .get(url, vec![("accept", "image/*".into())])
                .await
                .map_err(|error| Error::unexpected(format!("The album art could not be fetched: {error}")))?;
            if !response.ok() {
                return Err(Error::unexpected(format!("The album art answered HTTP {}", response.status)));
            }
            Ok(FetchedImage { content_type: response.content_type, bytes: response.body })
        })
    }
}

impl Services {
    /// The real services: LRCLIB always, Genius when `genius_token` is set,
    /// album art from the web, yt-dlp where `tools` says, and playlists from
    /// Spotify's embed pages and from yt-dlp.
    pub fn live(genius_token: Option<String>, tools: crate::tools::ToolPaths) -> Services {
        let http: Arc<dyn Http> = Arc::new(ReqwestHttp::default());
        let sources: Arc<dyn crate::SourceFetcher> = Arc::new(crate::ytdlp::YtDlp::new(tools));
        Services {
            lyrics_providers: vec![
                Arc::new(Lrclib::new(http.clone())),
                Arc::new(Genius::new(http.clone(), genius_token.unwrap_or_default())),
            ],
            playlist_reader: Arc::new(crate::playlists::ServicePlaylistReader {
                spotify: Arc::new(crate::playlists::SpotifyEmbedReader::new(http.clone())),
                youtube: Arc::new(crate::playlists::YoutubePlaylistReader::new(sources.clone())),
            }),
            images: Arc::new(HttpImages::new(http)),
            sources,
            hardware: crate::Hardware::detect(),
        }
    }

    /// `live`, with the Genius token from `AKAPELA_GENIUS_TOKEN`.
    pub fn from_env(tools: crate::tools::ToolPaths) -> Services {
        Services::live(std::env::var(GENIUS_TOKEN_VARIABLE).ok(), tools)
    }
}

#[cfg(test)]
pub(crate) mod fake {
    use std::sync::Mutex;

    use super::*;

    /// A GET as the fake was asked it: the URL and its headers.
    pub type Asked = (String, Vec<(&'static str, String)>);

    /// An `Http` that answers every GET with the next canned response, and
    /// remembers what it was asked.
    #[derive(Default)]
    pub struct FakeHttp {
        pub answers: Mutex<Vec<std::result::Result<HttpResponse, String>>>,
        pub asked: Mutex<Vec<Asked>>,
    }

    impl FakeHttp {
        pub fn answering(answers: Vec<std::result::Result<HttpResponse, String>>) -> Arc<FakeHttp> {
            Arc::new(FakeHttp { answers: Mutex::new(answers), asked: Mutex::default() })
        }

        pub fn urls(&self) -> Vec<String> {
            self.asked.lock().unwrap().iter().map(|(url, _)| url.clone()).collect()
        }
    }

    pub fn json(status: u16, body: serde_json::Value) -> std::result::Result<HttpResponse, String> {
        Ok(HttpResponse { status, content_type: "application/json".into(), body: body.to_string().into_bytes() })
    }

    pub fn html(status: u16, body: &str) -> std::result::Result<HttpResponse, String> {
        Ok(HttpResponse { status, content_type: "text/html".into(), body: body.as_bytes().to_vec() })
    }

    impl Http for FakeHttp {
        fn get(
            &self,
            url: String,
            headers: Vec<(&'static str, String)>,
        ) -> BoxFuture<'_, std::result::Result<HttpResponse, String>> {
            self.asked.lock().unwrap().push((url, headers));
            let mut answers = self.answers.lock().unwrap();
            let answer = if answers.is_empty() { Err("no answer canned".into()) } else { answers.remove(0) };
            Box::pin(async move { answer })
        }
    }

    /// Runs a provider's future to its end, as a test has no runtime of its own.
    pub fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(future)
    }
}
