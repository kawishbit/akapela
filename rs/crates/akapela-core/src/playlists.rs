//! Reading a playlist or album from another service, which is where a
//! Playlist Import starts. Spotify is read from its public embed page, which
//! is unofficial and can change without warning, so every read sits behind
//! `PlaylistReader`, and a page that no longer has the shape it had is its
//! own failure, `playlistUnreadable`. A YouTube playlist is listed by yt-dlp,
//! through `SourceFetcher::list_playlist`.

use std::sync::{Arc, LazyLock};

use regex::Regex;
use serde_json::Value;

use crate::playlist_import::playlist_too_long;
use crate::providers::Http;
use crate::{
    BoxFuture, Error, ErrorCode, MAX_PLAYLIST_SONGS, Playlist, PlaylistLink, PlaylistReader, PlaylistService,
    PlaylistSong, Result, SourceFetcher, playlist_url,
};

/// Spotify serves the page it means for a browser to a browser.
fn browser_headers() -> Vec<(&'static str, String)> {
    vec![
        (
            "user-agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36"
                .into(),
        ),
        ("accept", "text/html".into()),
        ("accept-language", "en".into()),
    ]
}

static NEXT_DATA: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?s)<script[^>]*\bid="__NEXT_DATA__"[^>]*>(.*?)</script>"#).unwrap());
static SONG_COUNT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"<meta[^>]*\bname="music:song_count"[^>]*\bcontent="(\d+)"[^>]*>|<meta[^>]*\bcontent="(\d+)"[^>]*\bname="music:song_count"[^>]*>"#)
        .unwrap()
});

/// The Spotify embed page (`open.spotify.com/embed/<kind>/<id>`), read
/// without a login: its `__NEXT_DATA__` JSON carries the name and up to 100
/// songs, but not how many there are in all. That comes from the regular
/// page's `music:song_count` meta tag. With neither saying there are more, a
/// list of exactly 100 might still be the first 100 of more, so it is refused too.
pub struct SpotifyEmbedReader {
    http: Arc<dyn Http>,
}

impl SpotifyEmbedReader {
    pub fn new(http: Arc<dyn Http>) -> SpotifyEmbedReader {
        SpotifyEmbedReader { http }
    }

    async fn page(&self, url: String) -> Result<crate::providers::HttpResponse> {
        self.http
            .get(url, browser_headers())
            .await
            .map_err(|error| Error::unexpected(format!("Spotify could not be reached: {error}")))
    }

    /// The total from the regular page, or `None` when it could not be had:
    /// the embed page is what decides whether there is a playlist at all.
    async fn song_count(&self, link: &PlaylistLink) -> Option<i64> {
        let page = self.page(playlist_url(link)).await.ok().filter(|page| page.ok())?;
        let body = String::from_utf8_lossy(&page.body);
        let found = SONG_COUNT.captures(&body)?;
        found.get(1).or_else(|| found.get(2))?.as_str().parse().ok()
    }
}

impl PlaylistReader for SpotifyEmbedReader {
    fn read(&self, link: PlaylistLink) -> BoxFuture<'_, Result<Playlist>> {
        Box::pin(async move {
            let kind = link.kind.as_str();
            let embed = self.page(format!("https://open.spotify.com/embed/{kind}/{}", link.id)).await?;
            if matches!(embed.status, 400 | 404) {
                return Err(Error::new(ErrorCode::playlistNotFound, format!("Spotify has no {kind} {}", link.id)));
            }
            if !embed.ok() {
                return Err(Error::unexpected(format!(
                    "Spotify answered HTTP {} for {kind} {}",
                    embed.status, link.id
                )));
            }
            let (name, songs) = read_embed(&String::from_utf8_lossy(&embed.body), &link)?;
            let total = self.song_count(&link).await;
            let listed = songs.len() as i64;
            match total {
                Some(total) if total > MAX_PLAYLIST_SONGS as i64 => return Err(playlist_too_long(total.into())),
                None if listed >= MAX_PLAYLIST_SONGS as i64 => {
                    return Err(playlist_too_long(format!("{MAX_PLAYLIST_SONGS}+").into()));
                }
                _ => {}
            }
            // A song Spotify won't play where this Akapela is has nothing to
            // match against; it is left out rather than failing the rest.
            let playable: Vec<PlaylistSong> =
                songs.into_iter().filter(|(_, playable)| *playable).map(|(song, _)| song).collect();
            Ok(Playlist { name, kind: link.kind, total, left_out: listed - playable.len() as i64, songs: playable })
        })
    }
}

/// `props.pageProps.state.data.entity` out of `__NEXT_DATA__`, checked field
/// by field: the name, and each song with whether Spotify plays it. Anything
/// missing is Spotify having changed its page, said in English for the log.
fn read_embed(html: &str, link: &PlaylistLink) -> Result<(String, Vec<(PlaylistSong, bool)>)> {
    let unreadable = |why: &str| {
        let message = format!("Spotify's {} page for {} could not be read: {why}", link.kind.as_str(), link.id);
        eprintln!("{message}");
        Error::new(ErrorCode::playlistUnreadable, message)
    };
    let script = NEXT_DATA.captures(html).ok_or_else(|| unreadable("no __NEXT_DATA__"))?;
    let data: Value = serde_json::from_str(&script[1]).map_err(|_| unreadable("__NEXT_DATA__ is not JSON"))?;
    let page_props = &data["props"]["pageProps"];
    // A private or deleted playlist still gets a page, which says so.
    if matches!(page_props["status"].as_i64(), Some(404 | 403)) {
        return Err(Error::new(
            ErrorCode::playlistNotFound,
            format!("Spotify has no public {} {}", link.kind.as_str(), link.id),
        ));
    }
    let entity = page_props["state"]["data"]["entity"].as_object().ok_or_else(|| unreadable("no entity"))?;
    let name = entity.get("name").and_then(Value::as_str).ok_or_else(|| unreadable("the entity has no name"))?;
    let list =
        entity.get("trackList").and_then(Value::as_array).ok_or_else(|| unreadable("the entity has no trackList"))?;
    let songs = list
        .iter()
        .enumerate()
        .map(|(index, song)| {
            let text = |key: &str| song.get(key).and_then(Value::as_str);
            let duration = song.get("duration").and_then(Value::as_f64);
            match (text("uri"), text("title"), text("subtitle"), duration) {
                (Some(uri), Some(title), Some(subtitle), Some(duration)) => Ok((
                    PlaylistSong {
                        service_id: uri.to_owned(),
                        artist: subtitle.to_owned(),
                        title: title.to_owned(),
                        duration_ms: duration.round() as i64,
                    },
                    song.get("isPlayable").and_then(Value::as_bool) != Some(false),
                )),
                _ => Err(unreadable(&format!("song {} is missing its uri, title, subtitle, or duration", index + 1))),
            }
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((name.to_owned(), songs))
}

/// What yt-dlp says of a list YouTube has no public copy of.
static NO_SUCH_PLAYLIST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)playlist does not exist|playlist.*(?:private|unavailable)|unviewable").unwrap());
/// How YouTube's flat listing names an entry nobody can watch.
static UNAVAILABLE_TITLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\[(?:private|deleted|unavailable) video\]$").unwrap());
const UNAVAILABLE: [&str; 4] = ["private", "needs_auth", "subscriber_only", "premium_only"];

/// A YouTube or YouTube Music playlist, listed by yt-dlp without opening
/// each video. A private or deleted video is left out and counted. Over 100
/// is refused whole, the same as from Spotify, so one paste never queues more.
pub struct YoutubePlaylistReader {
    sources: Arc<dyn SourceFetcher>,
}

impl YoutubePlaylistReader {
    pub fn new(sources: Arc<dyn SourceFetcher>) -> YoutubePlaylistReader {
        YoutubePlaylistReader { sources }
    }
}

impl PlaylistReader for YoutubePlaylistReader {
    fn read(&self, link: PlaylistLink) -> BoxFuture<'_, Result<Playlist>> {
        let sources = self.sources.clone();
        Box::pin(async move {
            // yt-dlp blocks; it runs on a thread of its own, whatever runtime awaits it.
            let (reply, answer) = tokio::sync::oneshot::channel();
            let url = playlist_url(&link);
            std::thread::Builder::new().name("akapela-playlist".into()).spawn(move || {
                // One past the most taken, so a longer list shows itself even without a count.
                let _ = reply.send(sources.list_playlist(&url, MAX_PLAYLIST_SONGS + 1, &|| false));
            })?;
            let listed = answer.await.map_err(|_| Error::unexpected("yt-dlp stopped before it answered"))?;
            let stdout = listed.map_err(|error| {
                if NO_SUCH_PLAYLIST.is_match(&error.message) {
                    Error::new(ErrorCode::playlistNotFound, format!("YouTube has no public playlist {}", link.id))
                } else {
                    error
                }
            })?;
            parse_youtube_playlist(&stdout, &link)
        })
    }
}

/// A playlist from yt-dlp's `-J --flat-playlist` answer.
pub fn parse_youtube_playlist(stdout: &str, link: &PlaylistLink) -> Result<Playlist> {
    let info: Value = serde_json::from_str(stdout).map_err(|_| {
        Error::new(ErrorCode::playlistUnreadable, format!("yt-dlp's listing of {} is not JSON", link.id))
    })?;
    let entries = info.get("entries").and_then(Value::as_array).cloned().unwrap_or_default();
    let total = info.get("playlist_count").and_then(Value::as_i64).unwrap_or(entries.len() as i64);
    let most = total.max(entries.len() as i64);
    if most > MAX_PLAYLIST_SONGS as i64 {
        return Err(playlist_too_long(most.into()));
    }
    let songs: Vec<PlaylistSong> = entries
        .iter()
        .filter_map(|entry| {
            let text = |key: &str| entry.get(key).and_then(Value::as_str);
            let id = text("id").filter(|id| !id.is_empty())?;
            let title = text("title")?;
            if UNAVAILABLE_TITLE.is_match(title.trim())
                || text("availability").is_some_and(|a| UNAVAILABLE.contains(&a))
            {
                return None;
            }
            let by = text("channel").or_else(|| text("uploader")).unwrap_or_default();
            Some(PlaylistSong {
                service_id: id.to_owned(),
                // An artist's auto-generated channel is named for them, with this on the end.
                artist: by.strip_suffix(" - Topic").unwrap_or(by).to_owned(),
                title: title.to_owned(),
                duration_ms: entry.get("duration").and_then(Value::as_f64).map_or(0, |s| (s * 1000.0).round() as i64),
            })
        })
        .collect();
    Ok(Playlist {
        name: info.get("title").and_then(Value::as_str).filter(|t| !t.is_empty()).unwrap_or(&link.id).to_owned(),
        kind: link.kind,
        total: Some(total),
        left_out: entries.len() as i64 - songs.len() as i64,
        songs,
    })
}

/// Reads each link with the reader for its service.
pub struct ServicePlaylistReader {
    pub spotify: Arc<dyn PlaylistReader>,
    pub youtube: Arc<dyn PlaylistReader>,
}

impl PlaylistReader for ServicePlaylistReader {
    fn read(&self, link: PlaylistLink) -> BoxFuture<'_, Result<Playlist>> {
        match link.service {
            PlaylistService::Spotify => self.spotify.read(link),
            PlaylistService::Youtube => self.youtube.read(link),
        }
    }
}

#[cfg(test)]
mod tests;
