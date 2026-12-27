//! Lyrics: text attached to a Track, either Synced with a timestamp per line
//! or Plain with no timing. The Server stores what a Lyrics Provider returned
//! and the Sing screen reads it back; both work from these shapes.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::track::text_enum;
use crate::{Error, Result};

text_enum!(LyricsProviderName { Lrclib = "lrclib", Genius = "genius", Manual = "manual" });

impl Default for LyricsProviderName {
    /// The provider that needs no account.
    fn default() -> Self {
        LyricsProviderName::Lrclib
    }
}

impl LyricsProviderName {
    /// How each Lyrics Provider is written where a singer reads it.
    pub fn label(self) -> &'static str {
        match self {
            LyricsProviderName::Lrclib => "LRCLIB",
            LyricsProviderName::Genius => "Genius",
            LyricsProviderName::Manual => "Manual",
        }
    }

    pub fn parse_value(input: &Value) -> Result<LyricsProviderName> {
        input
            .as_str()
            .and_then(LyricsProviderName::parse)
            .ok_or_else(|| Error::invalid(INVALID_LYRICS_PROVIDER_MESSAGE))
    }

    /// What the app says when a Lyrics Provider is asked for that this instance cannot offer.
    pub fn unavailable_message(self) -> String {
        format!("{} is not configured on this Akapela.", self.label())
    }
}

pub const INVALID_LYRICS_PROVIDER_MESSAGE: &str = "A Lyrics Provider is one of lrclib, genius, manual.";

text_enum!(LyricsKind { Synced = "synced", Plain = "plain" });

/// One line of Lyrics. Synced lines carry the song time they are sung at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsLine {
    pub text: String,
    /// Song time in milliseconds; absent on Plain Lyrics.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<i64>,
}

impl LyricsLine {
    pub fn plain(text: impl Into<String>) -> LyricsLine {
        LyricsLine { text: text.into(), at_ms: None }
    }

    pub fn synced(text: impl Into<String>, at_ms: i64) -> LyricsLine {
        LyricsLine { text: text.into(), at_ms: Some(at_ms) }
    }
}

/// Lyrics Offset is nudged in tenths of a second, the smallest shift worth hearing.
pub const LYRICS_OFFSET_STEP_MS: i64 = 100;
pub const LYRICS_OFFSET_MIN_MS: i64 = -30_000;
pub const LYRICS_OFFSET_MAX_MS: i64 = 30_000;
pub const INVALID_LYRICS_OFFSET_MESSAGE: &str =
    "The Lyrics Offset is a whole tenth of a second from -30 to 30 seconds.";

/// A Lyrics Offset in milliseconds from a request.
pub fn parse_lyrics_offset(input: &Value) -> Result<i64> {
    let invalid = || Error::invalid(INVALID_LYRICS_OFFSET_MESSAGE);
    let offset =
        crate::parse::int_between(Some(input), LYRICS_OFFSET_MIN_MS, LYRICS_OFFSET_MAX_MS).ok_or_else(invalid)?;
    if offset % LYRICS_OFFSET_STEP_MS != 0 {
        return Err(invalid());
    }
    Ok(offset)
}

/// The Lyrics Offset `steps` tenths of a second away from this one, kept inside the range.
pub fn nudge_lyrics_offset(offset_ms: i64, steps: i64) -> i64 {
    // Halves round up, as they did in the browser.
    let tenths = (offset_ms as f64 / LYRICS_OFFSET_STEP_MS as f64 + steps as f64 + 0.5).floor() as i64;
    (tenths * LYRICS_OFFSET_STEP_MS).clamp(LYRICS_OFFSET_MIN_MS, LYRICS_OFFSET_MAX_MS)
}

/// `[mm:ss.xx]` at the start of an LRC line; the fraction may be tenths, hundredths, or thousandths.
static LRC_TIMESTAMP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[(\d+):(\d{1,2})(?:[.:](\d{1,3}))?\]").unwrap());

fn lines_of(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n').map(|line| line.strip_suffix('\r').unwrap_or(line))
}

/// The Synced lines of an LRC document, in time order. Lines with several
/// timestamps are repeated once per timestamp, which is how LRC writes a
/// repeated chorus. Metadata tags such as `[ar:]` and lines without a
/// timestamp are not Lyrics and are dropped.
pub fn parse_lrc(text: &str) -> Vec<LyricsLine> {
    let mut lines = Vec::new();
    for raw in lines_of(text) {
        let mut rest = raw.trim();
        let mut times = Vec::new();
        while let Some(found) = LRC_TIMESTAMP.captures(rest) {
            let number = |index| found.get(index).map_or("", |m| m.as_str());
            let minutes: i64 = number(1).parse().unwrap_or(0);
            let seconds: i64 = number(2).parse().unwrap_or(0);
            let fraction = format!("{:0<3}", number(3));
            times.push(minutes * 60_000 + seconds * 1_000 + fraction.parse::<i64>().unwrap_or(0));
            rest = &rest[found.get(0).unwrap().end()..];
        }
        lines.extend(times.into_iter().map(|at_ms| LyricsLine::synced(rest.trim(), at_ms)));
    }
    lines.sort_by_key(|line| line.at_ms);
    lines
}

/// Plain Lyrics, one line per line of text. Blank lines inside the text
/// separate verses and are kept; blank lines at either end are not.
pub fn parse_plain_lyrics(text: &str) -> Vec<LyricsLine> {
    let lines: Vec<&str> = lines_of(text).map(str::trim).collect();
    let start = lines.iter().position(|line| !line.is_empty()).unwrap_or(lines.len());
    let end = lines.iter().rposition(|line| !line.is_empty()).map_or(start, |end| end + 1);
    lines[start..end].iter().map(|line| LyricsLine::plain(*line)).collect()
}

/// Longer than the wordiest song, short enough that nothing silly is stored.
pub const MANUAL_LYRICS_MAX_LENGTH: usize = 50_000;
pub const INVALID_MANUAL_LYRICS_MESSAGE: &str = "Lyrics are one line of text per line sung, at most 50000 characters.";

/// Pasted or edited text as Plain Lyrics. Manual Lyrics are always Plain: a
/// singer types the words, not the timings.
pub fn parse_manual_lyrics_text(input: &Value) -> Result<Vec<LyricsLine>> {
    let invalid = || Error::invalid(INVALID_MANUAL_LYRICS_MESSAGE);
    let text = input.as_str().ok_or_else(invalid)?;
    if text.encode_utf16().count() > MANUAL_LYRICS_MAX_LENGTH {
        return Err(invalid());
    }
    let lines = parse_plain_lyrics(text);
    if lines.is_empty() {
        return Err(invalid());
    }
    Ok(lines)
}

/// Lyrics as text to edit: the words alone, since editing them makes them Manual and so Plain.
pub fn lyrics_text(lines: &[LyricsLine]) -> String {
    lines.iter().map(|line| line.text.as_str()).collect::<Vec<_>>().join("\n")
}

/// The line the singer is on, or `None`. Synced Lyrics have no current line
/// before the first timestamp; Plain Lyrics, having no timing of their own,
/// are spread evenly across the song and start on their first line.
///
/// `position_ms` is already song time, so tempo needs no handling here; a
/// positive `offset_ms` holds the Lyrics back for a longer intro.
pub fn current_line_index(
    kind: LyricsKind,
    lines: &[LyricsLine],
    position_ms: f64,
    offset_ms: i64,
    duration_ms: f64,
) -> Option<usize> {
    if lines.is_empty() {
        return None;
    }
    let song_ms = position_ms - offset_ms as f64;
    match kind {
        LyricsKind::Plain => {
            let fraction = if duration_ms > 0.0 { song_ms / duration_ms } else { 0.0 };
            let index = (fraction * lines.len() as f64).floor().clamp(0.0, (lines.len() - 1) as f64);
            Some(index as usize)
        }
        LyricsKind::Synced => {
            let sung = lines.iter().take_while(|line| line.at_ms.is_some_and(|at| at as f64 <= song_ms)).count();
            sung.checked_sub(1)
        }
    }
}

/// How far through the Plain Lyrics the song is, from 0 to 1, which is where they are scrolled to.
pub fn plain_scroll_fraction(position_ms: f64, offset_ms: i64, duration_ms: f64) -> f64 {
    if duration_ms <= 0.0 {
        return 0.0;
    }
    ((position_ms - offset_ms as f64) / duration_ms).clamp(0.0, 1.0)
}

/// A Track and its Lyrics, as answered after anything that changes them. When
/// a provider was asked and could not answer, `lyrics_error` says why, and
/// the Track's Song and provider are saved all the same.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackLyrics {
    pub track: crate::TrackWithJob,
    pub lyrics: Option<crate::Lyrics>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lyrics_error: Option<LyricsTrouble>,
}

/// Why a fetch brought no Lyrics: the code the UI words, and the English for Details.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LyricsTrouble {
    #[serde(flatten)]
    pub failure: crate::CodedFailure,
    pub message: String,
}

impl From<Error> for LyricsTrouble {
    fn from(error: Error) -> LyricsTrouble {
        LyricsTrouble { failure: error.failure, message: error.message }
    }
}

/// Fetching a Track's Lyrics: from `provider` from now on, or with none from
/// the Track's own again. Lyrics the singer typed are only replaced once
/// `overwrite_manual` says they were asked.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsFetch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<LyricsProviderName>,
    #[serde(default)]
    pub overwrite_manual: bool,
}

/// What the Song panel shows: the guess it searched for, where it looked, and
/// what came back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongSearch {
    pub artist: String,
    pub title: String,
    pub provider: LyricsProviderName,
    pub matches: Vec<crate::SongMatch>,
}

/// The Lyrics side of the settings: the provider new Tracks start on, and
/// the providers this Akapela can offer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsSettings {
    pub default_lyrics_provider: LyricsProviderName,
    pub lyrics_providers: Vec<LyricsProviderName>,
    /// Whether Settings may replace this Akapela's yt-dlp: true where it keeps
    /// its own copy, false where an image bakes one in.
    #[serde(default)]
    pub yt_dlp_updatable: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lrc_lines_are_timed_sorted_and_repeated_per_timestamp() {
        assert_eq!(
            parse_lrc("[00:12.34]Yesterday\n[00:15.00]All my troubles"),
            vec![LyricsLine::synced("Yesterday", 12_340), LyricsLine::synced("All my troubles", 15_000)]
        );
        assert_eq!(
            parse_lrc("[00:01.5]a\n[00:02.05]b\n[00:03.005]c"),
            vec![LyricsLine::synced("a", 1_500), LyricsLine::synced("b", 2_050), LyricsLine::synced("c", 3_005)]
        );
        assert_eq!(parse_lrc("[03:07.20]late"), vec![LyricsLine::synced("late", 187_200)]);
        assert_eq!(
            parse_lrc("[00:10.00][01:10.00]chorus"),
            vec![LyricsLine::synced("chorus", 10_000), LyricsLine::synced("chorus", 70_000)]
        );
        assert_eq!(
            parse_lrc("[ar: The Beatles]\n[length: 02:05]\nstray text\r\n[00:01.00]Yesterday"),
            vec![LyricsLine::synced("Yesterday", 1_000)]
        );
        assert_eq!(
            parse_lrc("[00:20.00]second\n[00:10.00]first"),
            vec![LyricsLine::synced("first", 10_000), LyricsLine::synced("second", 20_000)]
        );
        assert!(parse_lrc("Yesterday\nAll my troubles").is_empty());
    }

    #[test]
    fn plain_lyrics_keep_inner_blank_lines_only() {
        assert_eq!(
            parse_plain_lyrics("\n\nfirst\n\nsecond\n\n"),
            vec![LyricsLine::plain("first"), LyricsLine::plain(""), LyricsLine::plain("second")]
        );
        assert_eq!(
            parse_plain_lyrics("first\r\nsecond"),
            vec![LyricsLine::plain("first"), LyricsLine::plain("second")]
        );
        assert!(parse_plain_lyrics("  \n \n").is_empty());
    }

    #[test]
    fn the_current_synced_line_follows_the_offset() {
        let lines = [LyricsLine::synced("a", 10_000), LyricsLine::synced("b", 20_000), LyricsLine::synced("c", 30_000)];
        let at = |position, offset| current_line_index(LyricsKind::Synced, &lines, position, offset, 40_000.0);
        assert_eq!(at(9_999.0, 0), None);
        assert_eq!(at(10_000.0, 0), Some(0));
        assert_eq!(at(20_000.0, 0), Some(1));
        assert_eq!(at(39_999.0, 0), Some(2));
        assert_eq!(at(10_000.0, 2_000), None);
        assert_eq!(at(12_000.0, 2_000), Some(0));
        assert_eq!(at(8_000.0, -2_000), Some(0));
        assert_eq!(current_line_index(LyricsKind::Synced, &[], 5_000.0, 0, 40_000.0), None);
    }

    #[test]
    fn plain_lyrics_are_spread_across_the_song() {
        let lines: Vec<_> = ["a", "b", "c", "d"].into_iter().map(LyricsLine::plain).collect();
        let at = |position, offset| current_line_index(LyricsKind::Plain, &lines, position, offset, 40_000.0);
        assert_eq!(at(0.0, 0), Some(0));
        assert_eq!(at(9_999.0, 0), Some(0));
        assert_eq!(at(10_000.0, 0), Some(1));
        assert_eq!(at(50_000.0, 0), Some(3));
        assert_eq!(at(5_000.0, -5_000), Some(1));
        assert_eq!(at(0.0, 5_000), Some(0));
        assert_eq!(current_line_index(LyricsKind::Plain, &lines, 5_000.0, 0, 0.0), Some(0));
        assert_eq!(plain_scroll_fraction(20_000.0, 10_000, 40_000.0), 0.25);
        assert_eq!(plain_scroll_fraction(90_000.0, 0, 40_000.0), 1.0);
        assert_eq!(plain_scroll_fraction(10_000.0, 0, 0.0), 0.0);
    }

    #[test]
    fn the_offset_moves_in_tenths_inside_its_range() {
        assert_eq!(nudge_lyrics_offset(0, 1), 100);
        assert_eq!(nudge_lyrics_offset(0, -3), -300);
        assert_eq!(nudge_lyrics_offset(150, 1), 300);
        assert_eq!(nudge_lyrics_offset(-150, 0), -100);
        assert_eq!(nudge_lyrics_offset(LYRICS_OFFSET_MAX_MS, 1), LYRICS_OFFSET_MAX_MS);
        assert_eq!(nudge_lyrics_offset(LYRICS_OFFSET_MIN_MS, -1), LYRICS_OFFSET_MIN_MS);
        for good in [0, 100, -30_000, 30_000] {
            assert_eq!(parse_lyrics_offset(&json!(good)).unwrap(), good);
        }
        for bad in [json!(150), json!(30_100), json!("100"), json!(0.5)] {
            assert!(parse_lyrics_offset(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn manual_lyrics_are_plain_and_bounded() {
        assert_eq!(
            parse_manual_lyrics_text(&json!("Yesterday\r\nAll my troubles\n")).unwrap(),
            vec![LyricsLine::plain("Yesterday"), LyricsLine::plain("All my troubles")]
        );
        for bad in [json!(""), json!("  \n"), json!(3), json!("a\n".repeat(MANUAL_LYRICS_MAX_LENGTH))] {
            assert!(parse_manual_lyrics_text(&bad).is_err());
        }
        assert_eq!(lyrics_text(&[LyricsLine::synced("Yesterday", 12_340), LyricsLine::plain("All")]), "Yesterday\nAll");
        assert_eq!(LyricsProviderName::parse_value(&json!("genius")).unwrap(), LyricsProviderName::Genius);
        assert!(LyricsProviderName::parse_value(&json!("spotify")).is_err());
    }
}
