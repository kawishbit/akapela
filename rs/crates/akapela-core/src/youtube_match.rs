//! Finding a song on YouTube for a Playlist Import: which of a search's
//! results is the song Spotify listed. Plain functions, so the ranking is
//! tested on its own; the search itself is `SourceFetcher::search_youtube`.

use std::sync::LazyLock;

use regex::Regex;

use crate::YoutubeSearchResult;

/// How far a video's length may be from the song's before it is taken for another recording.
pub const MATCH_TOLERANCE_MS: i64 = 10_000;

/// What is searched for: the song as Spotify lists it.
pub fn youtube_search_query(artist: &str, title: &str) -> String {
    format!("{artist} - {title}")
}

static MUSIC_VIDEO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)official\s+(music\s+)?video|music\s+video").unwrap());

/// The result to import, or `None` when none is within ten seconds of the
/// song. Among those that are, an artist's " - Topic" channel comes first,
/// since it carries the recording itself; then anything that isn't a music
/// video, whose intro and outro would put the Lyrics out of step; then the
/// rest. Ties keep YouTube's own order. With no length to go on, every
/// result is close enough.
pub fn choose_youtube_match(results: &[YoutubeSearchResult], duration_ms: Option<i64>) -> Option<&YoutubeSearchResult> {
    let close = |result: &&YoutubeSearchResult| match duration_ms {
        None => true,
        Some(wanted) => result.duration_ms.is_some_and(|ms| (ms - wanted).abs() <= MATCH_TOLERANCE_MS),
    };
    let rank = |result: &YoutubeSearchResult| {
        if result.uploader.as_deref().is_some_and(|uploader| uploader.trim().ends_with(" - Topic")) {
            0
        } else if !MUSIC_VIDEO.is_match(&result.title) {
            1
        } else {
            2
        }
    };
    // `min_by_key` keeps the first of equals, which is YouTube's order.
    results.iter().filter(close).min_by_key(|result| rank(result))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(id: &str, title: &str, uploader: &str, duration_ms: Option<i64>) -> YoutubeSearchResult {
        YoutubeSearchResult {
            url: format!("https://www.youtube.com/watch?v={id}"),
            title: title.into(),
            uploader: Some(uploader.into()),
            duration_ms,
        }
    }

    fn titled(title: &str) -> YoutubeSearchResult {
        result(title, title, "Someone", Some(200_000))
    }

    fn chosen(results: &[YoutubeSearchResult], duration_ms: i64) -> Option<&str> {
        choose_youtube_match(results, Some(duration_ms)).map(|result| result.title.as_str())
    }

    #[test]
    fn takes_the_first_result_within_ten_seconds_of_the_song() {
        let results = [
            result("a", "too-long", "Someone", Some(211_000)),
            result("b", "close", "Someone", Some(209_500)),
            result("c", "also-close", "Someone", Some(200_000)),
        ];
        assert_eq!(chosen(&results, 200_000), Some("close"));
    }

    #[test]
    fn is_none_when_nothing_is_within_ten_seconds() {
        let results = [
            result("a", "a", "Someone", Some(189_000)),
            result("b", "b", "Someone", Some(211_000)),
            result("c", "c", "Someone", None),
        ];
        assert_eq!(chosen(&results, 200_000), None);
        assert_eq!(chosen(&[], 200_000), None);
    }

    #[test]
    fn prefers_an_artists_topic_channel_over_anything_before_it() {
        let results = [
            titled("Queen - Don't Stop Me Now (Official Video)"),
            titled("Queen - Don't Stop Me Now (Lyrics)"),
            result("t", "Don't Stop Me Now", "Queen - Topic", Some(200_000)),
        ];
        assert_eq!(chosen(&results, 200_000), Some("Don't Stop Me Now"));
    }

    #[test]
    fn then_prefers_what_isnt_a_music_video() {
        let results = [
            titled("Queen - Don't Stop Me Now (Official Music Video)"),
            titled("Queen - Don't Stop Me Now [Music Video]"),
            titled("Queen - Don't Stop Me Now (Remastered 2011)"),
        ];
        assert_eq!(chosen(&results, 200_000), Some("Queen - Don't Stop Me Now (Remastered 2011)"));
    }

    #[test]
    fn then_takes_a_music_video_rather_than_nothing() {
        assert!(chosen(&[titled("Queen - Don't Stop Me Now (Official Video)")], 200_000).is_some());
    }

    #[test]
    fn a_topic_channel_too_far_off_in_length_is_still_passed_over() {
        let results = [result("t", "topic", "Queen - Topic", Some(260_000)), titled("upload")];
        assert_eq!(chosen(&results, 200_000), Some("upload"));
    }

    #[test]
    fn with_no_length_to_go_on_any_result_will_do() {
        let results = [titled("Official Video"), result("x", "no length", "Someone", None)];
        assert_eq!(choose_youtube_match(&results, None).map(|r| r.title.as_str()), Some("no length"));
    }

    #[test]
    fn searches_for_the_song_as_spotify_lists_it() {
        assert_eq!(youtube_search_query("Queen, David Bowie", "Under Pressure"), "Queen, David Bowie - Under Pressure");
    }
}
