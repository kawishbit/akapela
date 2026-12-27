//! LRCLIB: a public API with no key that answers with both Synced and Plain
//! Lyrics, and has no album art to offer.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;

use super::{Http, provider_unreachable};
use crate::{
    BoxFuture, FetchedLyrics, LyricsKind, LyricsProvider, LyricsProviderName, Result, SongMatch, SongProviderIds,
    SongSearchQuery, TrackSong, parse_lrc, parse_plain_lyrics,
};

const DEFAULT_BASE_URL: &str = "https://lrclib.net";

/// LRCLIB asks clients to say who they are; it has no key and no accounts.
const USER_AGENT: &str = concat!("Akapela/", env!("CARGO_PKG_VERSION"), " (self-hosted karaoke)");

/// The top few; more is a wall of near-identical releases.
const MAX_MATCHES: usize = 5;

/// One record as LRCLIB's search and get endpoints return it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    id: i64,
    track_name: String,
    artist_name: String,
    album_name: Option<String>,
    /// Seconds, whole or fractional.
    duration: Option<f64>,
    #[serde(default)]
    instrumental: bool,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
}

pub struct Lrclib {
    http: Arc<dyn Http>,
    base_url: String,
}

impl Lrclib {
    pub fn new(http: Arc<dyn Http>) -> Lrclib {
        Lrclib::at(http, DEFAULT_BASE_URL)
    }

    pub fn at(http: Arc<dyn Http>, base_url: &str) -> Lrclib {
        Lrclib { http, base_url: base_url.trim_end_matches('/').to_owned() }
    }

    fn url(&self, path: &str, params: &[(&str, &str)]) -> String {
        let mut url = url::Url::parse(&format!("{}{path}", self.base_url)).expect("LRCLIB's base URL parses");
        if !params.is_empty() {
            url.query_pairs_mut().extend_pairs(params);
        }
        url.into()
    }

    /// A JSON answer, or `None` when LRCLIB says 404: it simply has nothing.
    async fn request(&self, url: String) -> Result<Option<Value>> {
        let fail = |detail: &str| provider_unreachable(LyricsProviderName::Lrclib, detail);
        let headers = vec![("user-agent", USER_AGENT.to_owned()), ("accept", "application/json".to_owned())];
        let response = self.http.get(url, headers).await.map_err(|error| fail(&error))?;
        if response.status == 404 {
            return Ok(None);
        }
        if !response.ok() {
            return Err(fail(&format!("HTTP {}", response.status)));
        }
        serde_json::from_slice(&response.body).map(Some).map_err(|_| fail("the answer was not JSON"))
    }

    async fn search(&self, query: SongSearchQuery) -> Result<Vec<SongMatch>> {
        let title = query.guess.title.trim();
        if title.is_empty() {
            return Ok(vec![]);
        }
        let artist = query.guess.artist.trim();
        // With an artist the fielded search is far more precise; without one it is free text.
        let url = if artist.is_empty() {
            self.url("/api/search", &[("q", title)])
        } else {
            self.url("/api/search", &[("track_name", title), ("artist_name", artist)])
        };
        let Some(Value::Array(records)) = self.request(url).await? else {
            return Ok(vec![]);
        };
        let matches = records.into_iter().filter_map(|record| serde_json::from_value(record).ok()).map(to_song_match);
        let mut matches = by_closest_duration(matches.collect(), query.duration_ms);
        matches.truncate(MAX_MATCHES);
        Ok(matches)
    }

    async fn lyrics(&self, song: TrackSong) -> Result<Option<FetchedLyrics>> {
        let url = match song.provider_ids.get(&LyricsProviderName::Lrclib) {
            Some(id) => {
                let mut url = url::Url::parse(&self.url("/api/get", &[])).expect("LRCLIB's URL parses");
                url.path_segments_mut().expect("an http URL has a path").push(id);
                url.into()
            }
            None => self.url("/api/get", &[("track_name", &song.title), ("artist_name", &song.artist)]),
        };
        let Some(body) = self.request(url).await? else {
            return Ok(None);
        };
        Ok(serde_json::from_value(body).ok().and_then(to_lyrics))
    }
}

impl LyricsProvider for Lrclib {
    fn name(&self) -> LyricsProviderName {
        LyricsProviderName::Lrclib
    }

    /// LRCLIB needs no account, so it is always there.
    fn available(&self) -> bool {
        true
    }

    fn search_songs(&self, query: SongSearchQuery) -> BoxFuture<'_, Result<Vec<SongMatch>>> {
        Box::pin(self.search(query))
    }

    fn fetch_lyrics(&self, song: TrackSong) -> BoxFuture<'_, Result<Option<FetchedLyrics>>> {
        Box::pin(self.lyrics(song))
    }
}

/// LRCLIB returns a row per release, so one Song comes back many times. The
/// one as long as this Track's Backing Track has timings that fit, so it goes
/// first; the rest keep LRCLIB's order.
fn by_closest_duration(mut matches: Vec<SongMatch>, duration_ms: Option<i64>) -> Vec<SongMatch> {
    let Some(duration_ms) = duration_ms.filter(|ms| *ms > 0) else {
        return matches;
    };
    matches.sort_by_key(|found| found.duration_ms.map_or(i64::MAX, |ms| (ms - duration_ms).abs()));
    matches
}

fn to_song_match(record: Record) -> SongMatch {
    SongMatch {
        song: TrackSong {
            artist: record.artist_name,
            title: record.track_name,
            provider_ids: SongProviderIds::from([(LyricsProviderName::Lrclib, record.id.to_string())]),
            album_art_url: None,
        },
        album: record.album_name,
        duration_ms: record.duration.map(|seconds| (seconds * 1000.0).round() as i64),
        instrumental: record.instrumental,
    }
}

fn to_lyrics(record: Record) -> Option<FetchedLyrics> {
    let synced = record.synced_lyrics.as_deref().map(parse_lrc).unwrap_or_default();
    if !synced.is_empty() {
        return Some(FetchedLyrics { kind: LyricsKind::Synced, lines: synced });
    }
    let plain = record.plain_lyrics.as_deref().map(parse_plain_lyrics).unwrap_or_default();
    (!plain.is_empty()).then_some(FetchedLyrics { kind: LyricsKind::Plain, lines: plain })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::providers::fake::{FakeHttp, block_on, json};
    use crate::{ErrorCode, LyricsLine, SongGuess};

    fn yesterday() -> Value {
        json!({
            "id": 3396226, "trackName": "Yesterday", "artistName": "The Beatles", "albumName": "Help!",
            "duration": 125, "instrumental": false,
            "plainLyrics": "Yesterday\nAll my troubles seemed so far away",
            "syncedLyrics": "[00:12.34]Yesterday\n[00:15.00]All my troubles seemed so far away",
        })
    }

    fn with(changes: Value) -> Value {
        let mut record = yesterday();
        record.as_object_mut().unwrap().extend(changes.as_object().unwrap().clone());
        record
    }

    fn query(artist: &str, title: &str, duration_ms: Option<i64>) -> SongSearchQuery {
        SongSearchQuery { guess: SongGuess { artist: artist.into(), title: title.into() }, duration_ms }
    }

    fn song(ids: SongProviderIds) -> TrackSong {
        TrackSong { artist: "The Beatles".into(), title: "Yesterday".into(), provider_ids: ids, album_art_url: None }
    }

    fn lrclib_id() -> SongProviderIds {
        SongProviderIds::from([(LyricsProviderName::Lrclib, "3396226".to_owned())])
    }

    #[test]
    fn a_search_asks_for_the_artist_and_title_and_says_who_is_asking() {
        let http = FakeHttp::answering(vec![json(200, json!([yesterday()]))]);
        let matches =
            block_on(Lrclib::new(http.clone()).search_songs(query("The Beatles", "Yesterday", Some(125_000)))).unwrap();
        assert_eq!(http.urls(), ["https://lrclib.net/api/search?track_name=Yesterday&artist_name=The+Beatles"]);
        let headers = &http.asked.lock().unwrap()[0].1;
        assert!(headers.iter().any(|(name, value)| *name == "user-agent" && value.starts_with("Akapela/")));
        assert_eq!(
            matches,
            vec![SongMatch {
                song: song(lrclib_id()),
                album: Some("Help!".into()),
                duration_ms: Some(125_000),
                instrumental: false
            }]
        );
    }

    #[test]
    fn the_release_as_long_as_the_backing_track_comes_first() {
        let records = json!([
            with(json!({ "id": 1, "albumName": "a live album", "duration": 240 })),
            with(json!({ "id": 2, "albumName": "no length known", "duration": null })),
            with(json!({ "id": 3, "albumName": "the single", "duration": 126 })),
        ]);
        let albums = |duration_ms| {
            let http = FakeHttp::answering(vec![json(200, records.clone())]);
            let found =
                block_on(Lrclib::new(http).search_songs(query("The Beatles", "Yesterday", duration_ms))).unwrap();
            found.into_iter().map(|found| found.album.unwrap()).collect::<Vec<_>>()
        };
        assert_eq!(albums(Some(125_000)), ["the single", "a live album", "no length known"]);
        assert_eq!(albums(None), ["a live album", "no length known", "the single"]);
    }

    #[test]
    fn a_guess_with_no_artist_is_a_free_text_search() {
        let http = FakeHttp::answering(vec![json(200, json!([]))]);
        block_on(Lrclib::new(http.clone()).search_songs(query("", "Yesterday", None))).unwrap();
        assert_eq!(http.urls(), ["https://lrclib.net/api/search?q=Yesterday"]);
    }

    #[test]
    fn nothing_found_is_no_matches_and_a_broken_lrclib_is_a_failure() {
        let http = FakeHttp::answering(vec![json(404, json!(null))]);
        assert_eq!(block_on(Lrclib::new(http).search_songs(query("", "Nope", None))).unwrap(), vec![]);

        let http = FakeHttp::answering(vec![json(503, json!(null))]);
        let error = block_on(Lrclib::new(http).search_songs(query("", "Yesterday", None))).unwrap_err();
        assert_eq!(error.code(), ErrorCode::lyricsProviderUnreachable);
        assert_eq!(error.message, "LRCLIB could not be reached: HTTP 503");

        let http = FakeHttp::answering(vec![Err("connection refused".into())]);
        let error = block_on(Lrclib::new(http).search_songs(query("", "Yesterday", None))).unwrap_err();
        assert_eq!(error.message, "LRCLIB could not be reached: connection refused");
    }

    #[test]
    fn lyrics_are_fetched_by_lrclibs_id_and_synced_ones_are_preferred() {
        let http = FakeHttp::answering(vec![json(200, yesterday())]);
        let lyrics = block_on(Lrclib::new(http.clone()).fetch_lyrics(song(lrclib_id()))).unwrap().unwrap();
        assert_eq!(http.urls(), ["https://lrclib.net/api/get/3396226"]);
        assert_eq!(
            lyrics,
            FetchedLyrics {
                kind: LyricsKind::Synced,
                lines: vec![
                    LyricsLine::synced("Yesterday", 12_340),
                    LyricsLine::synced("All my troubles seemed so far away", 15_000)
                ]
            }
        );
    }

    #[test]
    fn a_song_typed_by_hand_is_fetched_by_artist_and_title() {
        let http = FakeHttp::answering(vec![json(200, yesterday())]);
        block_on(Lrclib::new(http.clone()).fetch_lyrics(song(SongProviderIds::new()))).unwrap();
        assert_eq!(http.urls(), ["https://lrclib.net/api/get?track_name=Yesterday&artist_name=The+Beatles"]);
    }

    #[test]
    fn plain_lyrics_stand_in_and_a_record_without_words_has_none() {
        let fetch = |record: Value, status| {
            block_on(Lrclib::new(FakeHttp::answering(vec![json(status, record)])).fetch_lyrics(song(lrclib_id())))
        };
        assert_eq!(
            fetch(with(json!({ "syncedLyrics": null })), 200).unwrap().unwrap(),
            FetchedLyrics {
                kind: LyricsKind::Plain,
                lines: vec![LyricsLine::plain("Yesterday"), LyricsLine::plain("All my troubles seemed so far away")]
            }
        );
        assert_eq!(fetch(with(json!({ "syncedLyrics": null, "plainLyrics": null })), 200).unwrap(), None);
        assert_eq!(
            fetch(with(json!({ "instrumental": true, "syncedLyrics": null, "plainLyrics": "" })), 200).unwrap(),
            None
        );
        assert_eq!(fetch(json!(null), 404).unwrap(), None);
        assert_eq!(fetch(json!(null), 500).unwrap_err().code(), ErrorCode::lyricsProviderUnreachable);
    }

    /// The acceptance check against the real service: `cargo test -p
    /// akapela-core lrclib -- --ignored`. Ignored by default, so the suite
    /// never needs the network.
    #[test]
    #[ignore = "reaches lrclib.net"]
    fn the_real_lrclib_finds_a_song_and_its_synced_lyrics() {
        let lrclib = Lrclib::new(Arc::new(super::super::ReqwestHttp::default()));
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let matches = runtime.block_on(lrclib.search_songs(query("The Beatles", "Yesterday", Some(125_000)))).unwrap();
        let first = matches.first().expect("LRCLIB knows Yesterday");
        assert_eq!(first.song.title.to_lowercase(), "yesterday");
        let lyrics = runtime.block_on(lrclib.fetch_lyrics(first.song.clone())).unwrap().expect("it has words");
        assert!(lyrics.lines.len() > 5, "{lyrics:?}");
    }
}
