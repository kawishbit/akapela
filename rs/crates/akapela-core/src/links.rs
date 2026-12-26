//! Links a singer pastes: one YouTube video, or a playlist or album on
//! Spotify or YouTube, which starts a Playlist Import. Read on both sides of
//! the wire, so the import field can tell a singer before sending.

use serde::{Deserialize, Serialize};
use url::Url;

use crate::track::text_enum;

pub const INVALID_YOUTUBE_URL_MESSAGE: &str =
    "Paste a link to a single YouTube video, like https://youtu.be/xxxxxxxxxxx";

/// The most songs one Playlist Import takes; a longer playlist or album is refused whole.
pub const MAX_PLAYLIST_SONGS: usize = 100;

fn is_video_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// A web URL from pasted text, taking `https://` when there is no scheme.
fn web_url(text: &str, scheme_needs_slashes: bool) -> Option<Url> {
    if text.is_empty() {
        return None;
    }
    let has_scheme = {
        let scheme_end = text.find(':');
        scheme_end.is_some_and(|end| {
            let scheme = &text[..end];
            let mut chars = scheme.chars();
            chars.next().is_some_and(|c| c.is_ascii_alphabetic())
                && chars.all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
                && (!scheme_needs_slashes || text[end..].starts_with("://"))
        })
    };
    let url = if has_scheme { Url::parse(text) } else { Url::parse(&format!("https://{text}")) }.ok()?;
    matches!(url.scheme(), "http" | "https").then_some(url)
}

/// The host without a `www.`, `m.`, or `music.` prefix.
fn bare_host(url: &Url) -> String {
    let host = url.host_str().unwrap_or("").to_lowercase();
    for prefix in ["www.", "m.", "music."] {
        if let Some(rest) = host.strip_prefix(prefix) {
            return rest.to_owned();
        }
    }
    host
}

fn segments(url: &Url) -> Vec<&str> {
    url.path().split('/').filter(|segment| !segment.is_empty()).collect()
}

fn query(url: &Url, key: &str) -> Option<String> {
    url.query_pairs().find(|(name, _)| name == key).map(|(_, value)| value.into_owned())
}

/// The video id in a YouTube URL, or `None` when the text does not point at
/// one video. Accepts watch, youtu.be, shorts, embed, and live URLs, with or
/// without a scheme. Playlist and channel URLs are not videos.
pub fn youtube_video_id(input: &str) -> Option<String> {
    let url = web_url(input.trim(), true)?;
    let host = bare_host(&url);
    let path = segments(&url);
    let id = match (host.as_str(), path.as_slice()) {
        ("youtu.be", [id]) => Some((*id).to_owned()),
        ("youtube.com" | "youtube-nocookie.com", ["watch", ..]) => query(&url, "v"),
        ("youtube.com" | "youtube-nocookie.com", [prefix, id]) if ["shorts", "embed", "live", "v"].contains(prefix) => {
            Some((*id).to_owned())
        }
        _ => None,
    }?;
    is_video_id(&id).then_some(id)
}

/// The one URL a Track stores for a video, whatever form the singer pasted.
pub fn canonical_youtube_url(video_id: &str) -> String {
    format!("https://www.youtube.com/watch?v={video_id}")
}

/// The stand-in title a YouTube Track carries until its own has been fetched.
pub fn youtube_placeholder_title(video_id: &str) -> String {
    format!("youtu.be/{video_id}")
}

text_enum!(PlaylistKind { Playlist = "playlist", Album = "album" });
text_enum!(PlaylistService { Spotify = "spotify", Youtube = "youtube" });

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistLink {
    pub service: PlaylistService,
    pub kind: PlaylistKind,
    /// The service's own id for the playlist or album.
    pub id: String,
}

/// A Mix: a list YouTube makes up from one video, different on every visit.
/// A playlist YouTube Music curates itself (`RDCLAK5uy_`) is a real one.
fn is_mix(id: &str) -> bool {
    id.starts_with("RD") && !id.starts_with("RDCLAK5uy_")
}

fn youtube_list(id: Option<String>) -> Option<PlaylistLink> {
    let id = id?;
    let valid = id.len() >= 12 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if !valid || is_mix(&id) {
        return None;
    }
    let kind = if id.starts_with("OLAK5uy_") { PlaylistKind::Album } else { PlaylistKind::Playlist };
    Some(PlaylistLink { service: PlaylistService::Youtube, kind, id })
}

fn youtube_path_is(url: &Url, path: &str) -> bool {
    bare_host(url) == "youtube.com" && url.path().trim_end_matches('/') == path
}

fn is_spotify_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// The playlist or album a link names, or `None` for anything else: a song,
/// an artist, a single video, a Mix, a channel, or a link to another site.
pub fn parse_playlist_link(input: &str) -> Option<PlaylistLink> {
    let text = input.trim();
    if let Some(rest) = text.strip_prefix("spotify:") {
        let (kind, id) = rest.split_once(':')?;
        let kind = PlaylistKind::parse(kind)?;
        return is_spotify_id(id).then(|| PlaylistLink { service: PlaylistService::Spotify, kind, id: id.to_owned() });
    }
    let url = web_url(text, false)?;
    if bare_host(&url) == "youtube.com" {
        return if youtube_path_is(&url, "/playlist") { youtube_list(query(&url, "list")) } else { None };
    }
    if url.host_str() != Some("open.spotify.com") {
        return None;
    }
    let mut path = segments(&url);
    if path.first().is_some_and(|first| first.starts_with("intl-")) {
        path.remove(0);
    }
    if path.first() == Some(&"embed") {
        path.remove(0);
    }
    let [kind, id] = path.as_slice() else { return None };
    let kind = PlaylistKind::parse(kind)?;
    is_spotify_id(id).then(|| PlaylistLink { service: PlaylistService::Spotify, kind, id: (*id).to_owned() })
}

/// The playlist a YouTube video link was opened from (`watch?v=…&list=…`),
/// which the import field offers instead of the one video. `None` for a Mix.
pub fn playlist_in_video_link(input: &str) -> Option<PlaylistLink> {
    let url = web_url(input.trim(), false)?;
    if !youtube_path_is(&url, "/watch") {
        return None;
    }
    youtube_list(query(&url, "list"))
}

/// Whether a link is a YouTube Mix or a channel: lists Akapela will not
/// import, which the import field says so of rather than calling the link wrong.
pub fn unsupported_youtube_list(input: &str) -> bool {
    let Some(url) = web_url(input.trim(), false) else { return false };
    if bare_host(&url) != "youtube.com" {
        return false;
    }
    let path = url.path();
    let channel =
        path.starts_with("/@") || ["/channel/", "/c/", "/user/"].iter().any(|prefix| path.starts_with(prefix));
    channel || query(&url, "list").is_some_and(|list| is_mix(&list))
}

/// The canonical web link for a playlist or album.
pub fn playlist_url(link: &PlaylistLink) -> String {
    match link.service {
        PlaylistService::Youtube => format!("https://www.youtube.com/playlist?list={}", link.id),
        PlaylistService::Spotify => format!("https://open.spotify.com/{}/{}", link.kind.as_str(), link.id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "dQw4w9WgXcQ";

    #[test]
    fn video_ids_are_read_from_every_video_link() {
        for url in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://youtube.com/watch?v=dQw4w9WgXcQ&list=PL123&index=4",
            "https://www.youtube.com/watch?feature=share&v=dQw4w9WgXcQ",
            "https://youtu.be/dQw4w9WgXcQ",
            "https://youtu.be/dQw4w9WgXcQ?t=43",
            "https://www.youtube.com/shorts/dQw4w9WgXcQ",
            "https://www.youtube.com/embed/dQw4w9WgXcQ",
            "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ",
            "https://www.youtube.com/live/dQw4w9WgXcQ",
            "https://m.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ",
            "http://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "youtube.com/watch?v=dQw4w9WgXcQ",
            "youtu.be/dQw4w9WgXcQ",
            "  https://youtu.be/dQw4w9WgXcQ  ",
        ] {
            assert_eq!(youtube_video_id(url).as_deref(), Some(ID), "{url}");
        }
    }

    #[test]
    fn anything_but_one_video_has_no_id() {
        for url in [
            "",
            "never gonna give you up",
            "https://vimeo.com/123456789",
            "https://www.youtube.com/playlist?list=PL123",
            "https://www.youtube.com/@RickAstley",
            "https://www.youtube.com/",
            "https://www.youtube.com/watch",
            "https://www.youtube.com/watch?v=tooshort",
            "https://youtu.be/dQw4w9WgXcQ/extra",
            "ftp://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://notyoutube.com/watch?v=dQw4w9WgXcQ",
            "https://youtube.com.evil.example/watch?v=dQw4w9WgXcQ",
        ] {
            assert_eq!(youtube_video_id(url), None, "{url}");
        }
        assert_eq!(canonical_youtube_url(ID), "https://www.youtube.com/watch?v=dQw4w9WgXcQ");
        assert_eq!(youtube_placeholder_title(ID), "youtu.be/dQw4w9WgXcQ");
    }

    const SPOTIFY: &str = "37i9dQZF1DX4UtSsGT1Sbe";
    const LIST: &str = "PLx0sYbCqOb8TBPRdmBHs5Iftvv9TPboYG";
    const ALBUM: &str = "OLAK5uy_kNBvTM4hh0S4KSd7xRGOcEuf8iMSKTdNE";

    fn spotify(kind: PlaylistKind) -> Option<PlaylistLink> {
        Some(PlaylistLink { service: PlaylistService::Spotify, kind, id: SPOTIFY.into() })
    }

    #[test]
    fn spotify_playlists_and_albums_are_read() {
        for (link, kind) in [
            (format!("https://open.spotify.com/playlist/{SPOTIFY}"), PlaylistKind::Playlist),
            (format!("https://open.spotify.com/playlist/{SPOTIFY}?si=abc123&pi=x"), PlaylistKind::Playlist),
            (format!("https://open.spotify.com/intl-id/playlist/{SPOTIFY}"), PlaylistKind::Playlist),
            (format!("open.spotify.com/playlist/{SPOTIFY}"), PlaylistKind::Playlist),
            (format!("  https://open.spotify.com/album/{SPOTIFY}  "), PlaylistKind::Album),
            (format!("https://open.spotify.com/intl-pt/album/{SPOTIFY}?si=1"), PlaylistKind::Album),
            (format!("https://open.spotify.com/embed/playlist/{SPOTIFY}"), PlaylistKind::Playlist),
            (format!("spotify:playlist:{SPOTIFY}"), PlaylistKind::Playlist),
            (format!("spotify:album:{SPOTIFY}"), PlaylistKind::Album),
        ] {
            assert_eq!(parse_playlist_link(&link), spotify(kind), "{link}");
        }
        for link in [
            format!("https://open.spotify.com/track/{SPOTIFY}"),
            format!("https://open.spotify.com/artist/{SPOTIFY}"),
            format!("spotify:track:{SPOTIFY}"),
            format!("https://example.com/playlist/{SPOTIFY}"),
            "https://open.spotify.com/playlist/".into(),
            format!("https://open.spotify.com/playlist/{SPOTIFY}/extra"),
            format!("ftp://open.spotify.com/playlist/{SPOTIFY}"),
            String::new(),
            "not a link at all".into(),
        ] {
            assert_eq!(parse_playlist_link(&link), None, "{link}");
        }
        let link = parse_playlist_link(&format!("spotify:album:{SPOTIFY}")).unwrap();
        assert_eq!(playlist_url(&link), format!("https://open.spotify.com/album/{SPOTIFY}"));
        assert_eq!(parse_playlist_link(&playlist_url(&link)), Some(link));
    }

    #[test]
    fn youtube_playlists_and_albums_are_read_but_not_mixes() {
        let playlist =
            Some(PlaylistLink { service: PlaylistService::Youtube, kind: PlaylistKind::Playlist, id: LIST.into() });
        for link in [
            format!("https://www.youtube.com/playlist?list={LIST}"),
            format!("youtube.com/playlist?list={LIST}&si=abc"),
            format!("https://m.youtube.com/playlist?list={LIST}"),
            format!("https://music.youtube.com/playlist?list={LIST}"),
        ] {
            assert_eq!(parse_playlist_link(&link), playlist, "{link}");
        }
        let curated = "RDCLAK5uy_kmPRjHDECIcuVwnKsx2Ng7fyNgFKWNJFs";
        assert_eq!(
            parse_playlist_link(&format!("https://music.youtube.com/playlist?list={curated}")).map(|l| l.kind),
            Some(PlaylistKind::Playlist)
        );
        let album = parse_playlist_link(&format!("https://music.youtube.com/playlist?list={ALBUM}")).unwrap();
        assert_eq!(album.kind, PlaylistKind::Album);
        assert_eq!(playlist_url(&album), format!("https://www.youtube.com/playlist?list={ALBUM}"));
        assert_eq!(parse_playlist_link(&playlist_url(&album)), Some(album));
        for link in [
            format!("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list={LIST}"),
            "https://www.youtube.com/playlist?list=RDdQw4w9WgXcQ".into(),
            "https://www.youtube.com/playlist".into(),
            "https://www.youtube.com/@queenofficial".into(),
            format!("https://example.com/playlist?list={LIST}"),
        ] {
            assert_eq!(parse_playlist_link(&link), None, "{link}");
        }

        assert_eq!(
            playlist_in_video_link(&format!("https://www.youtube.com/watch?v={ID}&list={LIST}&index=3")),
            playlist
        );
        for link in [
            format!("https://www.youtube.com/watch?v={ID}"),
            format!("https://www.youtube.com/watch?v={ID}&list=RDdQw4w9WgXcQ"),
            format!("https://www.youtube.com/playlist?list={LIST}"),
        ] {
            assert_eq!(playlist_in_video_link(&link), None, "{link}");
        }
    }

    #[test]
    fn mixes_and_channels_are_named_as_unsupported() {
        for link in [
            "https://www.youtube.com/playlist?list=RDdQw4w9WgXcQ",
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=RDdQw4w9WgXcQ&start_radio=1",
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ&list=RDAMVMdQw4w9WgXcQ",
            "https://www.youtube.com/@queenofficial",
            "https://www.youtube.com/channel/UCiMhD4jzUqG-IgPzUmmytRQ",
            "https://www.youtube.com/c/Queen/videos",
        ] {
            assert!(unsupported_youtube_list(link), "{link}");
        }
        for link in [
            format!("https://www.youtube.com/playlist?list={LIST}"),
            format!("https://www.youtube.com/watch?v={ID}"),
            format!("https://open.spotify.com/playlist/{SPOTIFY}"),
        ] {
            assert!(!unsupported_youtube_list(&link), "{link}");
        }
    }
}
