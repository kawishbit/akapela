//! A Playlist Import: many Tracks at once from a playlist or album on
//! another service (CONTEXT.md). The checklist is previewed first, then the
//! ticked songs become Tracks, each with its own import Job on the playlist
//! Lane. What crosses the wire for it, and the arithmetic the checklist and
//! the Jobs page do, live here, where every backend and the Web App share them.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::track::text_enum;
use crate::{
    CodedFailure, Error, ErrorCode, JobListEntry, JobSections, JobState, JobType, PlaylistKind, PlaylistLink,
    PlaylistService, PlaylistSong, Result, TrackWithJob, parse_playlist_link, unsupported_youtube_list,
};

pub const INVALID_PLAYLIST_LINK_MESSAGE: &str = "Paste a link to a Spotify playlist or album, or a YouTube playlist";

text_enum!(
    /// Where a song stands in the checklist. Only a `New` one can be ticked.
    PreviewSongState { New = "new", InLibrary = "inLibrary", Duplicate = "duplicate" }
);

/// One song of the checklist.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewSong {
    #[serde(flatten)]
    pub song: PlaylistSong,
    pub state: PreviewSongState,
    /// The Track that already has this Song, or this video, when it is `InLibrary`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_id: Option<String>,
}

/// Everything the checklist page needs, in one request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistPreview {
    pub name: String,
    pub service: PlaylistService,
    pub kind: PlaylistKind,
    pub total: Option<i64>,
    /// How many the service listed that cannot be imported, and are not in `songs`.
    pub left_out: i64,
    pub songs: Vec<PreviewSong>,
    /// How long a Separation takes per millisecond of audio on this install,
    /// for the estimate: the page multiplies it by the ticked songs' lengths.
    pub separation_ms_per_audio_ms: f64,
}

impl PlaylistPreview {
    /// The songs that can be ticked: every one new here.
    pub fn tickable(&self) -> impl Iterator<Item = &PreviewSong> {
        self.songs.iter().filter(|song| song.state == PreviewSongState::New)
    }
}

/// What starting a Playlist Import asks for: the link, the songs ticked by
/// their service ids, and whether each is separated once imported.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistImportStart {
    pub url: String,
    pub service_ids: Vec<String>,
    pub separate: bool,
}

impl PlaylistImportStart {
    /// `{ url, serviceIds, separate? }`: at least one id, and `separate` on
    /// unless it is `false`. The link itself is checked when it is read.
    pub fn parse(body: &Value) -> Result<PlaylistImportStart> {
        let ids = body.get("serviceIds").and_then(Value::as_array).filter(|ids| !ids.is_empty());
        let service_ids: Option<Vec<String>> =
            ids.and_then(|ids| ids.iter().map(|id| id.as_str().map(str::to_owned)).collect());
        let service_ids = service_ids.ok_or_else(|| Error::invalid("serviceIds must list at least one song"))?;
        let separate = match body.get("separate") {
            None | Some(Value::Null) => true,
            Some(Value::Bool(separate)) => *separate,
            Some(_) => return Err(Error::invalid("separate must be true or false")),
        };
        let url = body.get("url").and_then(Value::as_str).unwrap_or_default().to_owned();
        Ok(PlaylistImportStart { url, service_ids, separate })
    }
}

/// A ticked song that was not imported, because another Track has its Song,
/// or its video, by now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedSong {
    #[serde(flatten)]
    pub song: PlaylistSong,
    pub track_id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartedPlaylistImport {
    pub playlist_import_id: String,
    pub created: Vec<TrackWithJob>,
    pub skipped: Vec<SkippedSong>,
}

/// The link a singer pasted, or the refusal the checklist shows:
/// `unsupportedYoutubeList` for a Mix or a channel, `invalidPlaylistLink` for anything else.
pub fn require_playlist_link(url: &str) -> Result<PlaylistLink> {
    if let Some(link) = parse_playlist_link(url) {
        return Ok(link);
    }
    if unsupported_youtube_list(url) {
        return Err(Error::new(
            ErrorCode::unsupportedYoutubeList,
            "A YouTube Mix or channel is not a playlist Akapela imports",
        ));
    }
    Err(Error::new(ErrorCode::invalidPlaylistLink, INVALID_PLAYLIST_LINK_MESSAGE))
}

/// A playlist longer than one Playlist Import takes, refused whole: `total`
/// is the count, or "100+" when the service only said there were more.
pub fn playlist_too_long(total: Value) -> Error {
    let message = format!("This playlist has {total} songs; Akapela imports up to {}", crate::MAX_PLAYLIST_SONGS);
    Error::coded(CodedFailure::new(ErrorCode::playlistTooLong).with("total", total), message)
}

/// One succeeded Separation, as the estimate reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeparationSample {
    /// How long it ran, from starting to finishing.
    pub elapsed_ms: i64,
    /// How long its Track is.
    pub duration_ms: i64,
}

/// About 70 s per 4 minutes of audio: the CPU figure in `ROADMAP.md`, for an
/// install with nothing to go on.
pub const FALLBACK_SEPARATION_MS_PER_AUDIO_MS: f64 = 70.0 / 240.0;

/// How many of the latest Separations the estimate averages.
pub const SEPARATION_SAMPLES: usize = 10;

/// The average of how long each Separation took per millisecond of its
/// Track, or the fallback with none to go on. Samples that could not have
/// been timed are left out.
pub fn separation_ms_per_audio_ms(samples: &[SeparationSample]) -> f64 {
    let ratios: Vec<f64> = samples
        .iter()
        .filter(|sample| sample.duration_ms > 0 && sample.elapsed_ms > 0)
        .map(|sample| sample.elapsed_ms as f64 / sample.duration_ms as f64)
        .collect();
    if ratios.is_empty() {
        return FALLBACK_SEPARATION_MS_PER_AUDIO_MS;
    }
    ratios.iter().sum::<f64>() / ratios.len() as f64
}

/// How long separating these songs will take here: this install's own rate, times their length.
pub fn separation_estimate_ms(ms_per_audio_ms: f64, durations_ms: impl IntoIterator<Item = i64>) -> f64 {
    ms_per_audio_ms * durations_ms.into_iter().map(|ms| ms.max(0) as f64).sum::<f64>()
}

/// One Playlist Import as the Jobs page shows it: one row that opens into its Jobs.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaylistImportGroup {
    pub id: String,
    pub name: String,
    /// Its Jobs in the order the page lists any: running, queued, then finished.
    pub jobs: Vec<JobListEntry>,
    /// How many songs it is importing: one import Job each.
    pub songs: usize,
    pub imported: usize,
    pub separated: usize,
    pub failed: usize,
    /// Whether anything is still queued or running, which is what Cancel all acts on.
    pub active: bool,
}

/// The Jobs with a Playlist Import label, one group per Playlist Import, in
/// the order they were started; and every other Job, which the page lists as
/// it always has. A group goes once its last Job has been cleared.
pub fn playlist_import_groups(jobs: &[JobListEntry]) -> (Vec<PlaylistImportGroup>, Vec<JobListEntry>) {
    let mut by_creation = jobs.to_vec();
    by_creation.sort_by_key(|entry| entry.job.created_at);
    let mut order: Vec<String> = Vec::new();
    let mut members: std::collections::HashMap<String, Vec<JobListEntry>> = std::collections::HashMap::new();
    let mut others = Vec::new();
    for entry in by_creation {
        match entry.job.playlist_import_id.clone() {
            Some(id) => {
                if !members.contains_key(&id) {
                    order.push(id.clone());
                }
                members.entry(id).or_default().push(entry);
            }
            None => others.push(entry),
        }
    }
    let groups = order
        .into_iter()
        .map(|id| {
            let members = members.remove(&id).unwrap_or_default();
            let sections = JobSections::of(&members);
            let imports: Vec<&JobListEntry> = members.iter().filter(|e| e.job.job_type == JobType::Import).collect();
            PlaylistImportGroup {
                name: members.iter().find_map(|e| e.job.playlist_import_name.clone()).unwrap_or_default(),
                songs: imports.len(),
                imported: imports.iter().filter(|e| e.job.state == JobState::Succeeded).count(),
                separated: members
                    .iter()
                    .filter(|e| e.job.job_type == JobType::Separate && e.job.state == JobState::Succeeded)
                    .count(),
                failed: members.iter().filter(|e| e.job.state == JobState::Failed).count(),
                active: members.iter().any(JobListEntry::is_active),
                jobs: [sections.running, sections.queued, sections.finished].concat(),
                id,
            }
        })
        .collect();
    (groups, others)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::Job;

    #[test]
    fn a_start_needs_ids_and_separates_unless_told_not_to() {
        let start = PlaylistImportStart::parse(&json!({ "url": "u", "serviceIds": ["a", "b"] })).unwrap();
        assert_eq!(
            start,
            PlaylistImportStart { url: "u".into(), service_ids: vec!["a".into(), "b".into()], separate: true }
        );
        let off = PlaylistImportStart::parse(&json!({ "url": "u", "serviceIds": ["a"], "separate": false })).unwrap();
        assert!(!off.separate);
        for bad in [
            json!({ "url": "u" }),
            json!({ "url": "u", "serviceIds": [] }),
            json!({ "url": "u", "serviceIds": [42] }),
            json!({ "url": "u", "serviceIds": ["a"], "separate": "yes" }),
        ] {
            assert_eq!(PlaylistImportStart::parse(&bad).unwrap_err().code(), ErrorCode::invalidRequest, "{bad}");
        }
    }

    #[test]
    fn a_link_that_is_no_playlist_is_refused_by_what_it_is() {
        assert!(require_playlist_link("https://open.spotify.com/playlist/37i9dQZF1DX4UtSsGT1Sbe").is_ok());
        let mix = require_playlist_link("https://www.youtube.com/playlist?list=RDdQw4w9WgXcQ").unwrap_err();
        assert_eq!(mix.code(), ErrorCode::unsupportedYoutubeList);
        let track = require_playlist_link("https://open.spotify.com/track/37i9dQZF1DX4UtSsGT1Sbe").unwrap_err();
        assert_eq!(track.code(), ErrorCode::invalidPlaylistLink);
    }

    #[test]
    fn the_estimate_averages_this_installs_own_separations() {
        let sample = |elapsed_ms, duration_ms| SeparationSample { elapsed_ms, duration_ms };
        assert!((separation_ms_per_audio_ms(&[sample(100, 200), sample(60, 200)]) - 0.4).abs() < 1e-9);
        // Untimed samples are left out, and with none it is the fallback.
        assert!((separation_ms_per_audio_ms(&[sample(0, 200), sample(100, 0)]) - 70.0 / 240.0).abs() < 1e-9);
        assert_eq!(separation_estimate_ms(0.25, [240_000, 120_000]), 90_000.0);
        assert_eq!(separation_estimate_ms(0.25, []), 0.0);
    }

    fn entry(
        id: &str,
        job_type: JobType,
        state: JobState,
        created_at: i64,
        label: Option<(&str, &str)>,
    ) -> JobListEntry {
        let job = Job {
            id: id.into(),
            job_type,
            target_id: Some(format!("t-{id}")),
            state,
            progress: 0,
            error: None,
            error_code: None,
            error_params: None,
            created_at,
            started_at: None,
            finished_at: (!matches!(state, JobState::Queued | JobState::Running)).then_some(created_at + 4),
            trace_parent: None,
            separation_model: None,
            detail: None,
            playlist_import_id: label.map(|(id, _)| id.into()),
            playlist_import_name: label.map(|(_, name)| name.into()),
            playlist_import_separate: label.map(|_| true),
        };
        JobListEntry { lane: job.lane(), job, track: None, take: None, memo: None }
    }

    const EIGHTIES: Option<(&str, &str)> = Some(("p1", "All Out 80s"));

    #[test]
    fn gathers_a_playlist_imports_jobs_into_one_group_with_how_far_it_has_got() {
        use JobState::*;
        use JobType::*;
        let jobs = [
            entry("a", Import, Succeeded, 1, EIGHTIES),
            entry("a-sep", Separate, Succeeded, 6, EIGHTIES),
            entry("b", Import, Succeeded, 2, EIGHTIES),
            entry("b-sep", Separate, Running, 8, EIGHTIES),
            entry("c", Import, Failed, 3, EIGHTIES),
            entry("d", Import, Queued, 4, EIGHTIES),
            entry("mine", Import, Running, 5, None),
        ];
        let (groups, others) = playlist_import_groups(&jobs);
        assert_eq!(others.iter().map(|e| e.job.id.as_str()).collect::<Vec<_>>(), ["mine"]);
        assert_eq!(groups.len(), 1);
        let group = &groups[0];
        assert_eq!((group.id.as_str(), group.name.as_str()), ("p1", "All Out 80s"));
        assert_eq!((group.songs, group.imported, group.separated, group.failed, group.active), (4, 2, 1, 1, true));
        // Running, then queued, then finished newest first, as the page lists any Jobs.
        let order: Vec<&str> = group.jobs.iter().map(|e| e.job.id.as_str()).collect();
        assert_eq!(order, ["b-sep", "d", "a-sep", "c", "b", "a"]);
    }

    #[test]
    fn keeps_two_playlist_imports_apart_in_the_order_they_were_started() {
        let jobs = [
            entry("late", JobType::Import, JobState::Queued, 20, Some(("p2", "Jazz"))),
            entry("early", JobType::Import, JobState::Queued, 10, EIGHTIES),
        ];
        let names: Vec<String> = playlist_import_groups(&jobs).0.into_iter().map(|g| g.name).collect();
        assert_eq!(names, ["All Out 80s", "Jazz"]);
    }

    #[test]
    fn a_group_with_nothing_left_to_run_is_not_active_and_no_labels_no_groups() {
        let (groups, _) = playlist_import_groups(&[entry("a", JobType::Import, JobState::Cancelled, 1, EIGHTIES)]);
        assert!(!groups[0].active);
        assert!(playlist_import_groups(&[entry("a", JobType::Import, JobState::Queued, 1, None)]).0.is_empty());
    }

    #[test]
    fn a_preview_round_trips_with_each_songs_state() {
        let preview = PlaylistPreview {
            name: "All Out 80s".into(),
            service: PlaylistService::Spotify,
            kind: PlaylistKind::Playlist,
            total: Some(2),
            left_out: 0,
            songs: vec![PreviewSong {
                song: PlaylistSong {
                    service_id: "spotify:track:1".into(),
                    artist: "Queen".into(),
                    title: "Don't Stop Me Now".into(),
                    duration_ms: 209_000,
                },
                state: PreviewSongState::InLibrary,
                track_id: Some("t1".into()),
            }],
            separation_ms_per_audio_ms: 0.25,
        };
        let wire = serde_json::to_value(&preview).unwrap();
        assert_eq!(
            wire["songs"][0],
            json!({ "serviceId": "spotify:track:1", "artist": "Queen",
            "title": "Don't Stop Me Now", "durationMs": 209_000, "state": "inLibrary", "trackId": "t1" })
        );
        assert_eq!(serde_json::from_value::<PlaylistPreview>(wire).unwrap(), preview);
    }
}
