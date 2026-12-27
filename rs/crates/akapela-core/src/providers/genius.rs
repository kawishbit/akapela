//! Genius: text usually more accurate than LRCLIB's, and album art with it.
//! Searching and reading a Song go through the API with a token; the words
//! themselves are on the song page, which only `genius_page` knows how to read.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;

use super::{Http, genius_page::lyrics_from_genius_page, provider_unreachable};
use crate::{
    BoxFuture, Error, FetchedLyrics, LyricsKind, LyricsLine, LyricsProvider, LyricsProviderName, Result, SongMatch,
    SongProviderIds, SongSearchQuery, TrackSong,
};

const DEFAULT_API_URL: &str = "https://api.genius.com";

/// The top few; more is a wall of remixes and covers.
const MAX_MATCHES: usize = 5;

/// The song page is a public web page, and Genius answers a plain client
/// with the page a browser would get.
const PAGE_USER_AGENT: &str =
    concat!("Mozilla/5.0 (compatible; Akapela/", env!("CARGO_PKG_VERSION"), "; self-hosted karaoke)");

/// One song as the Genius search and song endpoints describe it.
#[derive(Clone, Deserialize)]
struct GeniusSong {
    id: i64,
    title: String,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    song_art_image_url: Option<String>,
    #[serde(default)]
    primary_artist: Option<Named>,
    #[serde(default)]
    artist_names: Option<String>,
    #[serde(default)]
    album: Option<Album>,
}

#[derive(Clone, Deserialize)]
struct Named {
    name: Option<String>,
}

#[derive(Clone, Deserialize)]
struct Album {
    name: Option<String>,
    cover_art_url: Option<String>,
}

pub struct Genius {
    http: Arc<dyn Http>,
    token: String,
    api_url: String,
}

fn fail(detail: &str) -> Error {
    provider_unreachable(LyricsProviderName::Genius, detail)
}

impl Genius {
    /// Genius with this API token; without one it is listed but not available.
    pub fn new(http: Arc<dyn Http>, token: String) -> Genius {
        Genius::at(http, token, DEFAULT_API_URL)
    }

    pub fn at(http: Arc<dyn Http>, token: String, api_url: &str) -> Genius {
        Genius { http, token: token.trim().to_owned(), api_url: api_url.trim_end_matches('/').to_owned() }
    }

    fn require_token(&self) -> Result<()> {
        if self.token.is_empty() { Err(fail("no API token is configured")) } else { Ok(()) }
    }

    /// A GET whose body is JSON, or `None` when Genius has nothing there.
    async fn api(&self, path: &str, params: &[(&str, &str)]) -> Result<Option<Value>> {
        self.require_token()?;
        let mut url = url::Url::parse(&format!("{}{path}", self.api_url)).map_err(|e| fail(&e.to_string()))?;
        if !params.is_empty() {
            url.query_pairs_mut().extend_pairs(params);
        }
        let headers =
            vec![("authorization", format!("Bearer {}", self.token)), ("accept", "application/json".to_owned())];
        let response = self.http.get(url.into(), headers).await.map_err(|error| fail(&error))?;
        if response.status == 404 {
            return Ok(None);
        }
        if !response.ok() {
            return Err(fail(&format!("HTTP {}", response.status)));
        }
        serde_json::from_slice(&response.body).map(Some).map_err(|_| fail("the answer was not JSON"))
    }

    /// The songs Genius returns for a free-text query, ranked as it ranks them.
    async fn search(&self, query: &str) -> Result<Vec<GeniusSong>> {
        let body = self.api("/search", &[("q", query)]).await?;
        let hits = body.as_ref().and_then(|body| body.pointer("/response/hits")).and_then(Value::as_array);
        Ok(hits
            .into_iter()
            .flatten()
            .filter(|hit| hit.get("type").and_then(Value::as_str) == Some("song"))
            .filter_map(|hit| serde_json::from_value(hit.get("result")?.clone()).ok())
            .collect())
    }

    /// The full record of one song, which is where the album and page URL are.
    async fn song_by_id(&self, id: &str) -> Result<Option<GeniusSong>> {
        let mut path = url::Url::parse("http://x/songs").unwrap();
        path.path_segments_mut().unwrap().push(id);
        let body = self.api(path.path(), &[]).await?;
        Ok(body.and_then(|body| serde_json::from_value(body.pointer("/response/song")?.clone()).ok()))
    }

    async fn search_songs(&self, query: SongSearchQuery) -> Result<Vec<SongMatch>> {
        self.require_token()?;
        let title = query.guess.title.trim();
        if title.is_empty() {
            return Ok(vec![]);
        }
        let text = format!("{} {title}", query.guess.artist.trim());
        let mut matches = Vec::new();
        for hit in self.search(text.trim()).await?.into_iter().take(MAX_MATCHES) {
            // The hit names the Song but not its album, which tells two
            // recordings apart, so each is read in full. An album is worth an
            // extra call, not a failure.
            let details = self.song_by_id(&hit.id.to_string()).await.ok().flatten();
            matches.push(to_song_match(hit, details));
        }
        Ok(matches)
    }

    /// The words on the Song's Genius page. A Song confirmed through another
    /// provider has no Genius id, so it is searched for first.
    async fn fetch_lyrics(&self, song: TrackSong) -> Result<Option<FetchedLyrics>> {
        self.require_token()?;
        let id = match song.provider_ids.get(&LyricsProviderName::Genius) {
            Some(id) => id.clone(),
            None => match self.search(format!("{} {}", song.artist, song.title).trim()).await?.first() {
                Some(hit) => hit.id.to_string(),
                None => return Ok(None),
            },
        };
        let Some(url) = self.song_by_id(&id).await?.and_then(|found| found.url) else {
            return Ok(None);
        };
        let headers = vec![("user-agent", PAGE_USER_AGENT.to_owned()), ("accept", "text/html".to_owned())];
        let response = self.http.get(url, headers).await.map_err(|error| fail(&error))?;
        if response.status == 404 {
            return Ok(None);
        }
        if !response.ok() {
            return Err(fail(&format!("HTTP {}", response.status)));
        }
        let lines = lyrics_from_genius_page(&String::from_utf8_lossy(&response.body));
        // Genius has no timings, so its Lyrics are always Plain.
        Ok((!lines.is_empty()).then(|| FetchedLyrics {
            kind: LyricsKind::Plain,
            lines: lines.into_iter().map(LyricsLine::plain).collect(),
        }))
    }
}

impl LyricsProvider for Genius {
    fn name(&self) -> LyricsProviderName {
        LyricsProviderName::Genius
    }

    fn available(&self) -> bool {
        !self.token.is_empty()
    }

    fn search_songs(&self, query: SongSearchQuery) -> BoxFuture<'_, Result<Vec<SongMatch>>> {
        Box::pin(Genius::search_songs(self, query))
    }

    fn fetch_lyrics(&self, song: TrackSong) -> BoxFuture<'_, Result<Option<FetchedLyrics>>> {
        Box::pin(Genius::fetch_lyrics(self, song))
    }
}

fn to_song_match(hit: GeniusSong, details: Option<GeniusSong>) -> SongMatch {
    let album = details.and_then(|details| details.album);
    let album_art_url = album.as_ref().and_then(|album| album.cover_art_url.clone()).or(hit.song_art_image_url);
    SongMatch {
        song: TrackSong {
            artist: hit.primary_artist.and_then(|artist| artist.name).or(hit.artist_names).unwrap_or_default(),
            title: hit.title,
            provider_ids: SongProviderIds::from([(LyricsProviderName::Genius, hit.id.to_string())]),
            album_art_url,
        },
        album: album.and_then(|album| album.name),
        // Genius describes the work, not a recording, so it has no duration to rank by.
        duration_ms: None,
        instrumental: false,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use serde_json::json;

    use super::*;
    use crate::providers::HttpResponse;
    use crate::providers::fake::{block_on, html, json};
    use crate::{ErrorCode, SongGuess};

    const TOKEN: &str = "genius-token";
    const PAGE_URL: &str = "https://genius.com/The-beatles-yesterday-lyrics";
    const PAGE: &str = "<div data-lyrics-container=\"true\">Yesterday<br>All my troubles</div>";

    type Answer = std::result::Result<HttpResponse, String>;

    /// Answers each GET from a table keyed by a fragment of the URL, 404 for
    /// anything else, and remembers each URL with its authorization header.
    struct Routed {
        routes: Vec<(&'static str, Answer)>,
        calls: Mutex<Vec<(String, Option<String>)>>,
    }

    impl Http for Routed {
        fn get(&self, url: String, headers: Vec<(&'static str, String)>) -> BoxFuture<'_, Answer> {
            let authorization = headers.into_iter().find(|(name, _)| *name == "authorization").map(|(_, v)| v);
            let answer = self
                .routes
                .iter()
                .find(|(fragment, _)| url.contains(fragment))
                .map_or_else(|| json(404, json!(null)), |(_, a)| a.clone());
            self.calls.lock().unwrap().push((url, authorization));
            Box::pin(async move { answer })
        }
    }

    fn routed(routes: Vec<(&'static str, Answer)>) -> Arc<Routed> {
        Arc::new(Routed { routes, calls: Mutex::default() })
    }

    fn hit() -> Value {
        json!({
            "id": 1234, "title": "Yesterday", "url": PAGE_URL,
            "song_art_image_url": "https://images.genius.com/art.jpg", "primary_artist": { "name": "The Beatles" },
        })
    }

    fn search_answer() -> Answer {
        json(200, json!({ "response": { "hits": [{ "type": "song", "result": hit() }] } }))
    }

    fn song_answer() -> Answer {
        let mut detail = hit();
        detail["album"] = json!({ "name": "Help!", "cover_art_url": "https://images.genius.com/help.jpg" });
        json(200, json!({ "response": { "song": detail } }))
    }

    fn query(artist: &str, title: &str) -> SongSearchQuery {
        SongSearchQuery { guess: SongGuess { artist: artist.into(), title: title.into() }, duration_ms: None }
    }

    fn confirmed(ids: SongProviderIds) -> TrackSong {
        TrackSong { artist: "The Beatles".into(), title: "Yesterday".into(), provider_ids: ids, album_art_url: None }
    }

    fn genius_id() -> SongProviderIds {
        SongProviderIds::from([(LyricsProviderName::Genius, "1234".to_owned())])
    }

    fn found(album: Option<&str>, art: &str) -> SongMatch {
        SongMatch {
            song: TrackSong { album_art_url: Some(art.into()), ..confirmed(genius_id()) },
            album: album.map(str::to_owned),
            duration_ms: None,
            instrumental: false,
        }
    }

    #[test]
    fn without_a_token_genius_is_unavailable_and_says_why() {
        let http = routed(vec![]);
        assert!(!Genius::new(http.clone(), String::new()).available());
        assert!(Genius::new(http.clone(), TOKEN.into()).available());
        let genius = Genius::new(http.clone(), "  ".into());
        let error = block_on(LyricsProvider::search_songs(&genius, query("The Beatles", "Yesterday"))).unwrap_err();
        assert_eq!(error.code(), ErrorCode::lyricsProviderUnreachable);
        let error = block_on(LyricsProvider::fetch_lyrics(&genius, confirmed(genius_id()))).unwrap_err();
        assert!(error.message.contains("token"), "{}", error.message);
        assert!(http.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn a_search_sends_the_token_and_reads_each_songs_album() {
        let http = routed(vec![("/search", search_answer()), ("/songs/1234", song_answer())]);
        let genius = Genius::new(http.clone(), TOKEN.into());
        let matches = block_on(LyricsProvider::search_songs(&genius, query("The Beatles", "Yesterday"))).unwrap();
        let calls = http.calls.lock().unwrap();
        assert_eq!(calls[0].0, "https://api.genius.com/search?q=The+Beatles+Yesterday");
        assert_eq!(calls[0].1.as_deref(), Some("Bearer genius-token"));
        assert_eq!(matches, vec![found(Some("Help!"), "https://images.genius.com/help.jpg")]);
    }

    #[test]
    fn a_song_whose_album_cannot_be_read_is_still_a_match() {
        let http = routed(vec![("/search", search_answer()), ("/songs/1234", json(503, json!(null)))]);
        let matches =
            block_on(LyricsProvider::search_songs(&Genius::new(http, TOKEN.into()), query("The Beatles", "Yesterday")))
                .unwrap();
        assert_eq!(matches, vec![found(None, "https://images.genius.com/art.jpg")]);
    }

    #[test]
    fn hits_that_are_not_songs_are_left_out_and_an_empty_title_asks_nothing() {
        let hits = json!({ "response": { "hits": [{ "type": "lyric", "result": hit() }, { "type": "song", "result": hit() }] } });
        let http = routed(vec![("/search", json(200, hits)), ("/songs/1234", song_answer())]);
        let genius = Genius::new(http.clone(), TOKEN.into());
        assert_eq!(block_on(LyricsProvider::search_songs(&genius, query("", "Yesterday"))).unwrap().len(), 1);
        http.calls.lock().unwrap().clear();
        assert_eq!(block_on(LyricsProvider::search_songs(&genius, query("The Beatles", "  "))).unwrap(), vec![]);
        assert!(http.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn an_unhappy_api_is_a_failure_not_no_matches() {
        let http = routed(vec![("/search", json(401, json!(null)))]);
        let error =
            block_on(LyricsProvider::search_songs(&Genius::new(http, TOKEN.into()), query("The Beatles", "Yesterday")))
                .unwrap_err();
        assert_eq!(error.message, "Genius could not be reached: HTTP 401");
    }

    #[test]
    fn lyrics_are_read_off_the_page_the_api_points_at_without_the_token() {
        let http = routed(vec![("/songs/1234", song_answer()), ("genius.com/The-beatles", html(200, PAGE))]);
        let lyrics =
            block_on(LyricsProvider::fetch_lyrics(&Genius::new(http.clone(), TOKEN.into()), confirmed(genius_id())))
                .unwrap()
                .unwrap();
        assert_eq!(
            lyrics,
            FetchedLyrics {
                kind: LyricsKind::Plain,
                lines: vec![LyricsLine::plain("Yesterday"), LyricsLine::plain("All my troubles")]
            }
        );
        let calls = http.calls.lock().unwrap();
        assert_eq!(
            calls.iter().map(|(url, _)| url.as_str()).collect::<Vec<_>>(),
            ["https://api.genius.com/songs/1234", PAGE_URL]
        );
        assert_eq!(calls[1].1, None);
    }

    #[test]
    fn a_song_confirmed_elsewhere_is_searched_for_first() {
        let http = routed(vec![
            ("/search", search_answer()),
            ("/songs/1234", song_answer()),
            ("genius.com/The-beatles", html(200, PAGE)),
        ]);
        let lrclib_only = SongProviderIds::from([(LyricsProviderName::Lrclib, "99".to_owned())]);
        let lyrics =
            block_on(LyricsProvider::fetch_lyrics(&Genius::new(http.clone(), TOKEN.into()), confirmed(lrclib_only)))
                .unwrap()
                .unwrap();
        assert_eq!(lyrics.lines.len(), 2);
        assert!(http.calls.lock().unwrap()[0].0.contains("/search?"));
    }

    #[test]
    fn unknown_songs_and_wordless_pages_have_no_lyrics_and_a_broken_page_fails() {
        let none = json(200, json!({ "response": { "hits": [] } }));
        let http = routed(vec![("/search", none)]);
        assert_eq!(
            block_on(LyricsProvider::fetch_lyrics(&Genius::new(http, TOKEN.into()), confirmed(SongProviderIds::new())))
                .unwrap(),
            None
        );

        let page = "<html><body><p>Something else entirely</p></body></html>";
        let http = routed(vec![("/songs/1234", song_answer()), ("genius.com/The-beatles", html(200, page))]);
        assert_eq!(
            block_on(LyricsProvider::fetch_lyrics(&Genius::new(http, TOKEN.into()), confirmed(genius_id()))).unwrap(),
            None
        );

        let http = routed(vec![("/songs/1234", song_answer()), ("genius.com/The-beatles", html(503, ""))]);
        let error = block_on(LyricsProvider::fetch_lyrics(&Genius::new(http, TOKEN.into()), confirmed(genius_id())))
            .unwrap_err();
        assert_eq!(error.message, "Genius could not be reached: HTTP 503");
    }
}
