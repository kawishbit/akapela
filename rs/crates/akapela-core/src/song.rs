//! Song: the musical work a Track represents, an artist and a title, used to
//! look up Lyrics. A Track has at most one confirmed Song.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Error, LyricsProviderName, Result, TrackSong};

/// The handle each Lyrics Provider knows a Song by; a provider that has none is absent.
pub type SongProviderIds = BTreeMap<LyricsProviderName, String>;

impl PartialOrd for LyricsProviderName {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for LyricsProviderName {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.as_str().cmp(other.as_str())
    }
}

/// A proposed artist and title, before any provider has confirmed it exists.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SongGuess {
    pub artist: String,
    pub title: String,
}

impl SongGuess {
    fn new(artist: &str, title: &str) -> SongGuess {
        SongGuess { artist: artist.to_owned(), title: title.to_owned() }
    }
}

/// Words that describe the video rather than the Song, removed wherever they
/// stand alone. A word that could open a real title (Video, Audio, Live) is
/// only noise inside brackets.
const STANDALONE_NOISE: &[&str] = &[
    "karaoke",
    "instrumental",
    "instrumentals",
    "lyrics",
    "lyric",
    "official",
    "hd",
    "hq",
    "uhd",
    "4k",
    "8k",
    "1080p",
    "720p",
    "mv",
];

/// Words that make a bracketed segment a note about the video, so
/// `(Official Music Video)` goes and `(feat. Someone)` stays.
const BRACKET_ONLY_NOISE: &[&str] = &[
    "video",
    "audio",
    "visualizer",
    "visualiser",
    "version",
    "cover",
    "live",
    "remaster",
    "remastered",
    "backing",
    "minus",
    "vocals",
    "vocal",
    "singalong",
    "along",
    "sub",
    "subtitles",
    "explicit",
    "free",
    "download",
];

static BRACKETED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(([^()]*)\)|\[([^\[\]]*)\]|\{([^{}]*)\}").unwrap());
/// A dash needs space around it so `Jay-Z` survives; a pipe is a separator wherever it appears.
static SEPARATOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+[-–—―]\s+|\s*\|\s*").unwrap());
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{N}]+").unwrap());
static WHITESPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());
/// Separator and quote characters left stranded once noise around them is gone.
static EDGE_PUNCTUATION: LazyLock<Regex> = LazyLock::new(|| {
    let set = r#"["'“”«»‹›\s|\-–—―:,.]+"#;
    Regex::new(&format!("^{set}|{set}$")).unwrap()
});

/// The Songs a video title or filename might name, best guess first. Notes
/// about the video are stripped, the rest is split on its first dash or pipe,
/// and both readings are proposed, since `Yesterday - The Beatles` is as
/// common as the other way round.
pub fn guess_songs(raw_title: &str) -> Vec<SongGuess> {
    let cleaned = strip_noise(raw_title);
    if cleaned.is_empty() {
        return vec![];
    }
    let Some(separator) = SEPARATOR.find(&cleaned) else {
        return vec![SongGuess::new("", &cleaned)];
    };
    let left = trim_edges(&cleaned[..separator.start()]);
    let right = trim_edges(&cleaned[separator.end()..]);
    match (left.is_empty(), right.is_empty()) {
        (true, true) => vec![],
        (true, false) => vec![SongGuess::new("", &right)],
        (false, true) => vec![SongGuess::new("", &left)],
        _ if left == right => vec![SongGuess::new(&left, &right)],
        _ => vec![SongGuess::new(&left, &right), SongGuess::new(&right, &left)],
    }
}

fn strip_noise(raw_title: &str) -> String {
    let without_brackets = BRACKETED.replace_all(raw_title, |found: &Captures| {
        let inside = (1..=3).find_map(|group| found.get(group)).map_or("", |m| m.as_str());
        let noisy = WORD
            .find_iter(&inside.to_lowercase())
            .any(|word| STANDALONE_NOISE.contains(&word.as_str()) || BRACKET_ONLY_NOISE.contains(&word.as_str()));
        if noisy { " ".to_owned() } else { found[0].to_owned() }
    });
    let without_words = WORD.replace_all(&without_brackets, |found: &Captures| {
        if STANDALONE_NOISE.contains(&found[0].to_lowercase().as_str()) { " ".to_owned() } else { found[0].to_owned() }
    });
    trim_edges(&without_words)
}

fn trim_edges(text: &str) -> String {
    let collapsed = WHITESPACE.replace_all(text, " ");
    EDGE_PUNCTUATION.replace_all(&collapsed, "").trim().to_owned()
}

/// A trailing note about which edition a recording is, as Spotify writes it.
static EDITION_SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\s*(?:\s-\s(?:(?:\d{4}\s)?Remaster(?:ed)?(?:\s\d{4})?(?:\sVersion)?|Single\sVersion|Mono|Stereo|\d{4}\sMix)|\(Radio\sEdit\))\s*$",
    )
    .unwrap()
});

/// The title a Lyrics Provider is searched with for a Song a Playlist Import
/// confirmed: Spotify's, with the edition note dropped. The Song itself keeps
/// the title exactly as Spotify gave it.
pub fn lyrics_search_title(title: &str) -> String {
    let mut current = title.trim().to_owned();
    loop {
        let stripped = EDITION_SUFFIX.replace(&current, "").trim().to_owned();
        if stripped == current || stripped.is_empty() {
            return current;
        }
        current = stripped;
    }
}

/// Long enough for the wordiest real title, short enough that nothing silly is stored.
pub const SONG_FIELD_MAX_LENGTH: usize = 300;
pub const INVALID_SONG_MESSAGE: &str = "A Song needs an artist and a title, each at most 300 characters.";

/// A Song from a request. Only ids of known Lyrics Providers are kept, and an
/// album art URL only when it is http or https.
pub fn parse_song(input: &Value) -> Result<TrackSong> {
    let invalid = || Error::invalid(INVALID_SONG_MESSAGE);
    let field = |key| {
        input
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty() && text.encode_utf16().count() <= SONG_FIELD_MAX_LENGTH)
            .map(str::to_owned)
    };
    let (Some(artist), Some(title)) = (field("artist"), field("title")) else {
        return Err(invalid());
    };
    let mut provider_ids = SongProviderIds::new();
    if let Some(ids) = input.get("providerIds").and_then(Value::as_object) {
        for provider in LyricsProviderName::ALL {
            if let Some(id) = ids.get(provider.as_str()).and_then(Value::as_str)
                && !id.is_empty()
                && id.encode_utf16().count() <= SONG_FIELD_MAX_LENGTH
            {
                provider_ids.insert(*provider, id.to_owned());
            }
        }
    }
    let album_art_url = input
        .get("albumArtUrl")
        .and_then(Value::as_str)
        .and_then(|text| url::Url::parse(text).ok())
        .filter(|url| matches!(url.scheme(), "http" | "https"))
        .map(String::from);
    Ok(TrackSong { artist, title, provider_ids, album_art_url })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn first(title: &str) -> (String, String) {
        let guess = guess_songs(title).into_iter().next().unwrap();
        (guess.artist, guess.title)
    }

    fn pair(artist: &str, title: &str) -> (String, String) {
        (artist.to_owned(), title.to_owned())
    }

    #[test]
    fn edition_notes_are_dropped_from_the_search_title() {
        for (title, searched) in [
            ("Don't Stop Me Now - Remastered 2011", "Don't Stop Me Now"),
            ("Heroes - 2017 Remaster", "Heroes"),
            ("Heroes - Remaster", "Heroes"),
            ("Fat Bottomed Girls - Single Version", "Fat Bottomed Girls"),
            ("Wouldn't It Be Nice - Mono", "Wouldn't It Be Nice"),
            ("Come Together - 2019 Mix", "Come Together"),
            ("Wonderwall (Radio Edit)", "Wonderwall"),
            ("Song 2 - Remastered 2012 - Mono", "Song 2"),
        ] {
            assert_eq!(lyrics_search_title(title), searched);
        }
        for title in
            ["Yesterday", "Mono", "Blue (Da Ba Dee) - Gabry Ponte Ice Pop Mix", "Under Pressure - Live at Wembley"]
        {
            assert_eq!(lyrics_search_title(title), title);
        }
    }

    #[test]
    fn a_dashed_title_is_split_both_ways() {
        assert_eq!(
            guess_songs("The Beatles - Yesterday"),
            vec![SongGuess::new("The Beatles", "Yesterday"), SongGuess::new("Yesterday", "The Beatles")]
        );
        assert_eq!(guess_songs("Adele | Hello")[0], SongGuess::new("Adele", "Hello"));
        assert_eq!(first("Radiohead - Paranoid Android - Live"), pair("Radiohead", "Paranoid Android - Live"));
        assert_eq!(first("Jay-Z - 99 Problems"), pair("Jay-Z", "99 Problems"));
    }

    #[test]
    fn notes_about_the_video_are_stripped() {
        for title in [
            "The Beatles - Yesterday (Karaoke Version)",
            "The Beatles - Yesterday [Official Music Video]",
            "The Beatles - Yesterday (Official Audio) [HD]",
            "The Beatles - Yesterday (Instrumental with Lyrics)",
            "The Beatles - Yesterday Karaoke",
            "The Beatles - Yesterday HD",
            "The Beatles - Yesterday INSTRUMENTAL",
            "The Beatles - \"Yesterday\"",
            "The   Beatles  -  Yesterday   (HD)",
        ] {
            assert_eq!(first(title), pair("The Beatles", "Yesterday"), "{title}");
        }
        assert_eq!(first("Elton John - Rocket Man (feat. Someone)"), pair("Elton John", "Rocket Man (feat. Someone)"));
        assert_eq!(first("Karaokes - Officially Missing You"), pair("Karaokes", "Officially Missing You"));
        assert_eq!(first("KARAOKE | Yesterday | The Beatles"), pair("Yesterday", "The Beatles"));
    }

    #[test]
    fn edge_cases_propose_little_or_nothing() {
        assert_eq!(guess_songs("Yesterday"), vec![SongGuess::new("", "Yesterday")]);
        assert!(guess_songs("(Official Video) [HD]").is_empty());
        assert!(guess_songs("   ").is_empty());
        assert_eq!(guess_songs("Yesterday - Yesterday"), vec![SongGuess::new("Yesterday", "Yesterday")]);
        assert_eq!(guess_songs("yesterday_final_mix"), vec![SongGuess::new("", "yesterday_final_mix")]);
    }

    #[test]
    fn a_song_keeps_only_what_it_should() {
        let song = parse_song(&json!({
            "artist": " Queen ", "title": "Bohemian Rhapsody",
            "providerIds": { "lrclib": "123", "spotify": "x", "genius": "" },
            "albumArtUrl": "javascript:alert(1)"
        }))
        .unwrap();
        assert_eq!(song.artist, "Queen");
        assert_eq!(song.provider_ids, SongProviderIds::from([(LyricsProviderName::Lrclib, "123".to_owned())]));
        assert_eq!(song.album_art_url, None);
        let art =
            parse_song(&json!({ "artist": "A", "title": "T", "albumArtUrl": "https://i.scdn.co/a.jpg" })).unwrap();
        assert_eq!(art.album_art_url.as_deref(), Some("https://i.scdn.co/a.jpg"));
        assert!(parse_song(&json!({ "artist": "", "title": "T" })).is_err());
        assert_eq!(serde_json::to_value(&art).unwrap()["providerIds"], json!({}));
    }
}
