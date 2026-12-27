//! yt-dlp, driven as a program: the one `SourceFetcher` that touches YouTube.
//!
//! yt-dlp breaks whenever YouTube changes under it, so it is run as the
//! standalone binary and read through its JSON and its progress lines, never
//! linked in, and replaced by a button in Settings where Akapela owns it. It
//! is asked for M4A audio, which Akapela decodes itself: no ffmpeg anywhere.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::LazyLock;
use std::sync::mpsc;
use std::time::Duration;

use regex::Regex;
use serde_json::Value;

use crate::tools::ToolPaths;
use crate::{
    CodedFailure, Error, ErrorCode, Result, SongGuess, SourceFetcher, SourceMetadata, YoutubeSearchResult,
    canonical_youtube_url,
};

/// The original audio's file name, before the extension yt-dlp gives it.
pub const ORIGINAL_BASENAME: &str = "original";

/// How many of YouTube's results a search reads: what a Playlist Import picks its video from.
pub const SEARCH_RESULTS: usize = 10;

/// M4A (AAC) first, which Akapela decodes itself; anything else only if a video has no M4A at all.
const AUDIO_FORMAT: &str = "bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]/bestaudio";

/// Keeps a console window from flashing up on Windows for each run.
pub fn hide_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

pub struct YtDlp {
    tools: ToolPaths,
}

impl YtDlp {
    pub fn new(tools: ToolPaths) -> YtDlp {
        YtDlp { tools }
    }

    fn js_runtime_args(&self) -> Vec<String> {
        match &self.tools.js_runtime {
            Some(deno) => vec!["--js-runtimes".into(), format!("deno:{}", deno.display())],
            None => vec![],
        }
    }

    /// Runs yt-dlp to the end, handing each stdout line to `on_line`. Stops it,
    /// and whatever it started, when `cancelled` says so.
    fn run(&self, args: &[String], on_line: &mut dyn FnMut(&str), cancelled: &dyn Fn() -> bool) -> Result<String> {
        self.tools.ensure()?;
        let mut command = Command::new(&self.tools.yt_dlp);
        command
            .args(self.js_runtime_args())
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null());
        hide_window(&mut command);
        let mut child = command.spawn().map_err(start_failure)?;

        let mut stderr_pipe = child.stderr.take().expect("stderr is piped");
        let stderr = std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stderr_pipe.read_to_string(&mut text);
            text
        });
        let stdout_pipe = child.stdout.take().expect("stdout is piped");
        let (lines, received) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout_pipe).lines().map_while(std::io::Result::ok) {
                if lines.send(line).is_err() {
                    break;
                }
            }
        });

        let mut stdout = String::new();
        loop {
            if cancelled() {
                kill_tree(&mut child);
                let _ = child.wait();
                return Err(Error::unexpected("cancelled"));
            }
            match received.recv_timeout(Duration::from_millis(100)) {
                Ok(line) => {
                    on_line(&line);
                    stdout.push_str(&line);
                    stdout.push('\n');
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        let status = child.wait()?;
        let stderr = stderr.join().unwrap_or_default();
        if status.success() {
            Ok(stdout)
        } else {
            Err(ytdlp_failure(&stderr, status.code(), self.tools.js_runtime.is_some()))
        }
    }
}

impl SourceFetcher for YtDlp {
    fn fetch_metadata(&self, url: &str, cancelled: &dyn Fn() -> bool) -> Result<SourceMetadata> {
        let args = ["-J".into(), "--no-playlist".into(), url.to_owned()];
        let stdout = self.run(&args, &mut |_| {}, cancelled)?;
        parse_metadata(&stdout, url)
    }

    fn download_audio(
        &self,
        url: &str,
        into: &Path,
        progress: &mut dyn FnMut(f64),
        cancelled: &dyn Fn() -> bool,
    ) -> Result<PathBuf> {
        std::fs::create_dir_all(into)?;
        // A retry may have left a file of another extension behind.
        for stale in original_files(into) {
            let _ = std::fs::remove_file(stale);
        }
        let output = into.join(format!("{ORIGINAL_BASENAME}.%(ext)s"));
        let args = [
            "-f".into(),
            AUDIO_FORMAT.into(),
            "--no-playlist".into(),
            "--newline".into(),
            "-o".into(),
            output.to_string_lossy().into_owned(),
            url.to_owned(),
        ];
        self.run(
            &args,
            &mut |line| {
                if let Some(fraction) = progress_fraction(line) {
                    progress(fraction);
                }
            },
            cancelled,
        )?;
        original_files(into).into_iter().next().ok_or_else(|| {
            Error::new(ErrorCode::ytDlpFailed, format!("yt-dlp reported success but wrote no audio for {url}"))
        })
    }

    fn search_youtube(&self, query: &str, cancelled: &dyn Fn() -> bool) -> Result<Vec<YoutubeSearchResult>> {
        // Flat: each result's listing only, so ten results are one request.
        let args = ["-J".into(), "--flat-playlist".into(), format!("ytsearch{SEARCH_RESULTS}:{query}")];
        Ok(parse_search(&self.run(&args, &mut |_| {}, cancelled)?))
    }

    fn list_playlist(&self, url: &str, limit: usize, cancelled: &dyn Fn() -> bool) -> Result<String> {
        let args = ["-J".into(), "--flat-playlist".into(), "--playlist-end".into(), limit.to_string(), url.to_owned()];
        self.run(&args, &mut |_| {}, cancelled)
    }

    fn updatable(&self) -> bool {
        self.tools.is_managed()
    }

    fn update(&self) -> Result<String> {
        self.tools.update_yt_dlp()
    }
}

fn original_files(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
            name.starts_with(&format!("{ORIGINAL_BASENAME}.")) && !name.ends_with(".part") && !name.ends_with(".ytdl")
        })
        .collect();
    found.sort();
    found
}

/// Stops yt-dlp and what it started: the standalone build is a bootloader
/// that runs the real program as its child, so on Windows the whole tree goes.
fn kill_tree(child: &mut Child) {
    #[cfg(windows)]
    {
        let mut taskkill = Command::new("taskkill");
        taskkill.args(["/pid", &child.id().to_string(), "/T", "/F"]).stdout(Stdio::null()).stderr(Stdio::null());
        hide_window(&mut taskkill);
        if taskkill.status().is_ok_and(|status| status.success()) {
            return;
        }
    }
    let _ = child.kill();
}

static PROGRESS_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[download\]\s+([\d.]+)%").unwrap());

/// The fraction of the audio downloaded, from one of yt-dlp's `--newline` progress lines.
pub fn progress_fraction(line: &str) -> Option<f64> {
    let percent: f64 = PROGRESS_LINE.captures(line)?[1].parse().ok()?;
    Some((percent / 100.0).clamp(0.0, 1.0))
}

/// A video's title, length, artwork and named Song, from `yt-dlp -J`.
pub fn parse_metadata(stdout: &str, url: &str) -> Result<SourceMetadata> {
    let not_found = || Error::new(ErrorCode::sourceNotFound, format!("yt-dlp found nothing at {url}"));
    let info: Value = serde_json::from_str(stdout).map_err(|_| not_found())?;
    if !info.is_object() {
        return Err(not_found());
    }
    if info.get("_type").and_then(Value::as_str) == Some("playlist") || info.get("entries").is_some() {
        return Err(Error::new(ErrorCode::sourceIsPlaylist, format!("{url} is a playlist, not a single video")));
    }
    let text = |key: &str| info.get(key).and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty());
    Ok(SourceMetadata {
        title: text("title").unwrap_or(url).to_owned(),
        duration_ms: info.get("duration").and_then(Value::as_f64).map(|seconds| (seconds * 1000.0).round() as i64),
        thumbnail_url: text("thumbnail").map(str::to_owned),
        song: named_song(&info),
    })
}

/// The artist and track YouTube names for a video, when it names both:
/// YouTube Music and an artist's "Topic" uploads do. Never guessed.
fn named_song(info: &Value) -> Option<SongGuess> {
    let track = info.get("track").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty())?;
    let artists: Vec<&str> =
        info.get("artists").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    let artist = if artists.is_empty() {
        info.get("artist").and_then(Value::as_str).unwrap_or_default().trim().to_owned()
    } else {
        artists.join(", ")
    };
    (!artist.is_empty()).then(|| SongGuess { artist, title: track.to_owned() })
}

/// YouTube's results for a search, from `yt-dlp -J --flat-playlist`; an entry without an id is left out.
pub fn parse_search(stdout: &str) -> Vec<YoutubeSearchResult> {
    let Ok(info) = serde_json::from_str::<Value>(stdout) else { return vec![] };
    let entries = info.get("entries").and_then(Value::as_array).cloned().unwrap_or_default();
    entries
        .iter()
        .filter_map(|entry| {
            let id = entry.get("id").and_then(Value::as_str).filter(|id| !id.is_empty())?;
            let text = |key: &str| entry.get(key).and_then(Value::as_str).map(str::to_owned);
            Some(YoutubeSearchResult {
                url: canonical_youtube_url(id),
                title: text("title").unwrap_or_default(),
                uploader: text("channel").or_else(|| text("uploader")),
                duration_ms: entry.get("duration").and_then(Value::as_f64).map(|s| (s * 1000.0).round() as i64),
            })
        })
        .collect()
}

/// What yt-dlp says when the JavaScript runtime it needs is missing or will not run.
static MISSING_JS_RUNTIME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)js\s*runtime|jsruntime|--js-runtimes|javascript runtime").unwrap());

/// What YouTube says of a video it hands over to nobody: private, removed,
/// age-gated, members-only, blocked by country. Updating yt-dlp won't help.
static VIDEO_UNAVAILABLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)video (?:is )?(?:unavailable|not available|private)|private video|been removed|no longer available|not available in your country|confirm your age|sign in to confirm|members-only|join this channel",
    )
    .unwrap()
});

static MESSAGE_PREFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(ERROR|WARNING):\s*").unwrap());

/// A failed yt-dlp run, with the code that says what the singer can do about it.
pub fn ytdlp_failure(stderr: &str, exit_code: Option<i32>, has_runtime: bool) -> Error {
    let cleaned = MESSAGE_PREFIX.replace(stderr.trim(), "").into_owned();
    if MISSING_JS_RUNTIME.is_match(stderr) {
        let advice = if has_runtime {
            "Akapela could not run the JavaScript YouTube needs to hand over a video. Try Update yt-dlp in Settings; if that does not help, this is worth reporting."
        } else {
            "YouTube needs a JavaScript runtime to hand over a video, and there is no Deno on this machine's PATH. Install Deno (https://deno.com), or import the file instead."
        };
        let code = if has_runtime { ErrorCode::jsRuntimeFailed } else { ErrorCode::jsRuntimeMissing };
        return Error::new(code, format!("{advice}\n\n{cleaned}"));
    }
    let message = if cleaned.is_empty() {
        format!("yt-dlp failed without a message (exit code {})", exit_code.map_or("none".into(), |c| c.to_string()))
    } else {
        cleaned
    };
    if VIDEO_UNAVAILABLE.is_match(stderr) {
        return Error::new(ErrorCode::videoUnavailable, message);
    }
    Error::new(ErrorCode::ytDlpFailed, message)
}

/// yt-dlp would not even start, which is almost always that it isn't there.
fn start_failure(error: std::io::Error) -> Error {
    let message = format!("could not start yt-dlp: {error}");
    if error.kind() == std::io::ErrorKind::NotFound {
        Error::coded(CodedFailure::new(ErrorCode::toolMissing).with("tool", "yt-dlp"), message)
    } else {
        Error::unexpected(message)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_video_youtube_hands_over_to_nobody_is_unavailable() {
        for stderr in [
            "ERROR: [youtube] abc: Video unavailable",
            "ERROR: [youtube] aaaaaaaaaaa: This video is unavailable",
            "ERROR: [youtube] abc: Private video. Sign in if you've been granted access",
            "ERROR: [youtube] abc: Sign in to confirm your age.",
        ] {
            assert_eq!(ytdlp_failure(stderr, Some(1), true).code(), ErrorCode::videoUnavailable, "{stderr}");
        }
    }

    #[test]
    fn a_missing_or_broken_javascript_runtime_says_which() {
        let stderr = "WARNING: No supported JavaScript runtime could be found (--js-runtimes)";
        assert_eq!(ytdlp_failure(stderr, Some(1), false).code(), ErrorCode::jsRuntimeMissing);
        assert_eq!(ytdlp_failure(stderr, Some(1), true).code(), ErrorCode::jsRuntimeFailed);
    }

    #[test]
    fn anything_else_is_ytdlp_failing_in_its_own_words() {
        let error = ytdlp_failure("ERROR: [youtube] abc: nsig extraction failed", Some(1), true);
        assert_eq!(error.code(), ErrorCode::ytDlpFailed);
        assert_eq!(error.message, "[youtube] abc: nsig extraction failed");
        assert_eq!(ytdlp_failure("", Some(2), true).message, "yt-dlp failed without a message (exit code 2)");
    }

    #[test]
    fn a_missing_ytdlp_names_the_tool() {
        let error = start_failure(std::io::Error::from(std::io::ErrorKind::NotFound));
        assert_eq!(error.code(), ErrorCode::toolMissing);
        assert_eq!(error.failure.params["tool"], "yt-dlp");
    }

    #[test]
    fn progress_is_read_off_the_download_lines() {
        assert_eq!(progress_fraction("[download]  42.5% of 3.10MiB at 1.2MiB/s ETA 00:02"), Some(0.425));
        assert_eq!(progress_fraction("[download] 100% of 3.10MiB"), Some(1.0));
        assert_eq!(progress_fraction("[youtube] abc: Downloading webpage"), None);
    }

    #[test]
    fn metadata_names_the_song_only_when_youtube_does() {
        let url = "https://www.youtube.com/watch?v=abc";
        let video = json!({ "title": "Yesterday (Remastered)", "duration": 125.4, "thumbnail": "https://i.ytimg.com/a.jpg",
            "track": "Yesterday", "artists": ["The Beatles"] });
        let found = parse_metadata(&video.to_string(), url).unwrap();
        assert_eq!(found.title, "Yesterday (Remastered)");
        assert_eq!(found.duration_ms, Some(125_400));
        assert_eq!(found.thumbnail_url.as_deref(), Some("https://i.ytimg.com/a.jpg"));
        assert_eq!(found.song, Some(SongGuess { artist: "The Beatles".into(), title: "Yesterday".into() }));

        let older = json!({ "title": "x", "track": "Yesterday", "artist": "The Beatles" });
        assert_eq!(parse_metadata(&older.to_string(), url).unwrap().song.unwrap().artist, "The Beatles");
        let plain = parse_metadata(&json!({ "title": "" }).to_string(), url).unwrap();
        assert_eq!((plain.title.as_str(), plain.song, plain.duration_ms), (url, None, None));
    }

    #[test]
    fn a_playlist_or_nothing_is_refused_by_name() {
        let url = "https://www.youtube.com/playlist?list=x";
        let playlist = json!({ "_type": "playlist", "entries": [] }).to_string();
        assert_eq!(parse_metadata(&playlist, url).unwrap_err().code(), ErrorCode::sourceIsPlaylist);
        assert_eq!(parse_metadata("null", url).unwrap_err().code(), ErrorCode::sourceNotFound);
        assert_eq!(parse_metadata("not json", url).unwrap_err().code(), ErrorCode::sourceNotFound);
    }

    #[test]
    fn search_results_keep_what_a_match_is_picked_by() {
        let stdout = json!({ "entries": [
            { "id": "dQw4w9WgXcQ", "title": "A", "channel": "C", "duration": 212.0 },
            { "id": "", "title": "no id" },
            { "id": "abc", "title": "B", "uploader": "U" },
        ] })
        .to_string();
        let results = parse_search(&stdout);
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].url, "https://www.youtube.com/watch?v=dQw4w9WgXcQ");
        assert_eq!((results[0].uploader.as_deref(), results[0].duration_ms), (Some("C"), Some(212_000)));
        assert_eq!((results[1].uploader.as_deref(), results[1].duration_ms), (Some("U"), None));
        assert!(parse_search("garbage").is_empty());
    }

    /// The real thing: fetches the pinned yt-dlp and Deno as an App would
    /// on first use (checking rs/binaries.json), then reads, downloads and
    /// decodes a real video. Needs the network and about 200 MB in the temp
    /// folder; set AKAPELA_TOOLS_TEST_DIR to keep the tools between runs.
    #[test]
    #[ignore = "downloads yt-dlp, Deno and a video"]
    fn the_real_yt_dlp_imports_a_real_video() {
        let dir = std::env::var_os("AKAPELA_TOOLS_TEST_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("akapela-tools-test"));
        let yt_dlp = YtDlp::new(ToolPaths::managed(dir.join("bin")));
        let never = || false;
        // "Me at the zoo": the first video on YouTube, 19 seconds long.
        let url = canonical_youtube_url("jNQXAC9IVRw");
        let metadata = yt_dlp.fetch_metadata(&url, &never).unwrap();
        assert!(metadata.title.contains("zoo"), "{metadata:?}");
        assert!(metadata.duration_ms.is_some_and(|ms| (15_000..25_000).contains(&ms)), "{metadata:?}");
        assert!(metadata.thumbnail_url.is_some());

        let into = dir.join("video");
        let mut seen = Vec::new();
        let original = yt_dlp.download_audio(&url, &into, &mut |fraction| seen.push(fraction), &never).unwrap();
        assert!(seen.last().is_some_and(|last| *last > 0.99), "{seen:?}");
        let audio = crate::decode::file(&original).unwrap();
        assert!(audio.frames() > 15 * audio.sample_rate as usize, "{original:?}");
        let _ = std::fs::remove_dir_all(into);
    }
}
