//! What a Job looks like from the Jobs page: its Lane, and enough of its
//! target to name it. Shared by every backend, the Web App's included.

use serde::{Deserialize, Serialize};

use crate::{Job, JobType};

/// One of the lines Jobs wait in, side by side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Lane {
    /// Separations.
    Heavy,
    /// The imports a Playlist Import started.
    Playlist,
    /// Everything else, including any type added later.
    Light,
}

impl Lane {
    pub const ALL: [Lane; 3] = [Lane::Heavy, Lane::Playlist, Lane::Light];

    /// A Separation is heavy whatever started it. An import a Playlist Import
    /// started waits behind that playlist's other imports, never in front of
    /// a Mix or an import started by hand.
    pub fn of(job_type: JobType, playlist_import_id: Option<&str>) -> Lane {
        match job_type {
            JobType::Separate => Lane::Heavy,
            JobType::Import if playlist_import_id.is_some() => Lane::Playlist,
            _ => Lane::Light,
        }
    }
}

impl Job {
    pub fn lane(&self) -> Lane {
        Lane::of(self.job_type, self.playlist_import_id.as_deref())
    }

    /// The Playlist Import this Job is part of. A label from before there was a choice separates.
    pub fn playlist_import(&self) -> Option<PlaylistImportLabel> {
        let id = self.playlist_import_id.clone()?;
        Some(PlaylistImportLabel {
            id,
            name: self.playlist_import_name.clone().unwrap_or_default(),
            separate: self.playlist_import_separate.unwrap_or(true),
        })
    }
}

/// The Playlist Import a Job is part of: its id, the playlist's name to show
/// beside it, and whether the singer asked it to separate what it imports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistImportLabel {
    pub id: String,
    pub name: String,
    pub separate: bool,
}

/// One row of the Jobs page: the Job, its Lane, and enough of its target to name it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobListEntry {
    #[serde(flatten)]
    pub job: Job,
    pub lane: Lane,
    /// The Track the Job works on; for a Mix, the Track its Take was sung on. `None` once it is gone.
    pub track: Option<JobTrack>,
    /// For a Mix, the Take behind it: its number among its Track's Takes, from the first, and when it was sung.
    pub take: Option<JobTake>,
    /// For a Memo's export, the Memo. `None` once it is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memo: Option<JobMemo>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobMemo {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobTrack {
    pub id: String,
    pub title: String,
    pub artist: Option<String>,
    pub updated_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobTake {
    pub id: String,
    pub number: i64,
    pub created_at: i64,
}

impl JobListEntry {
    pub fn is_active(&self) -> bool {
        matches!(self.job.state, crate::JobState::Queued | crate::JobState::Running)
    }
}

/// The Jobs page's sections.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JobSections {
    /// At most one per Lane.
    pub running: Vec<JobListEntry>,
    /// In the order they will run.
    pub queued: Vec<JobListEntry>,
    /// Newest first.
    pub finished: Vec<JobListEntry>,
}

impl JobSections {
    pub fn of(jobs: &[JobListEntry]) -> JobSections {
        let mut by_creation = jobs.to_vec();
        by_creation.sort_by_key(|entry| entry.job.created_at);
        let of_state = |state| by_creation.iter().filter(|e| e.job.state == state).cloned().collect();
        let mut finished: Vec<JobListEntry> = by_creation.iter().filter(|e| !e.is_active()).cloned().collect();
        finished.sort_by_key(|e| std::cmp::Reverse(e.job.finished_at.unwrap_or(e.job.created_at)));
        JobSections { running: of_state(crate::JobState::Running), queued: of_state(crate::JobState::Queued), finished }
    }
}

/// How many Jobs are queued or running: what the Jobs tab's badge shows.
pub fn active_job_count(jobs: &[JobListEntry]) -> usize {
    jobs.iter().filter(|entry| entry.is_active()).count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::JobState;

    fn entry(id: &str, job_type: JobType, state: JobState, created_at: i64, finished_at: Option<i64>) -> JobListEntry {
        let job = Job {
            id: id.into(),
            job_type,
            target_id: Some("t1".into()),
            state,
            progress: 0,
            error: None,
            error_code: None,
            error_params: None,
            created_at,
            started_at: None,
            finished_at,
            trace_parent: None,
            separation_model: None,
            detail: None,
            playlist_import_id: None,
            playlist_import_name: None,
            playlist_import_separate: None,
        };
        JobListEntry { lane: job.lane(), job, track: None, take: None, memo: None }
    }

    fn ids(entries: &[JobListEntry]) -> Vec<&str> {
        entries.iter().map(|e| e.job.id.as_str()).collect()
    }

    #[test]
    fn puts_running_queued_and_finished_jobs_in_their_own_sections() {
        use JobState::*;
        use JobType::*;
        let jobs = [
            entry("done-early", Noop, Succeeded, 1, Some(10)),
            entry("sep", Separate, Running, 2, None),
            entry("wait-1", Noop, Queued, 3, None),
            entry("failed-late", Noop, Failed, 4, Some(30)),
            entry("mix", Render, Running, 5, None),
            entry("wait-2", Separate, Queued, 6, None),
            entry("cancelled", Noop, Cancelled, 7, Some(20)),
        ];
        let sections = JobSections::of(&jobs);
        assert_eq!(ids(&sections.running), ["sep", "mix"]);
        assert_eq!(ids(&sections.queued), ["wait-1", "wait-2"]);
        assert_eq!(ids(&sections.finished), ["failed-late", "cancelled", "done-early"]);
    }

    #[test]
    fn orders_queued_jobs_by_creation_even_if_they_arrive_out_of_order() {
        let jobs = [
            entry("b", JobType::Noop, JobState::Queued, 20, None),
            entry("a", JobType::Noop, JobState::Queued, 10, None),
        ];
        assert_eq!(ids(&JobSections::of(&jobs).queued), ["a", "b"]);
    }

    #[test]
    fn counts_queued_and_running_jobs_not_finished_ones() {
        use JobState::*;
        let jobs: Vec<_> = [Queued, Running, Succeeded, Failed, Cancelled]
            .into_iter()
            .enumerate()
            .map(|(n, state)| entry(&n.to_string(), JobType::Noop, state, n as i64, None))
            .collect();
        assert_eq!(active_job_count(&jobs), 2);
        assert_eq!(active_job_count(&[]), 0);
    }

    #[test]
    fn a_separation_is_heavy_and_a_playlist_import_has_its_own_lane() {
        assert_eq!(Lane::of(JobType::Separate, Some("p1")), Lane::Heavy);
        assert_eq!(Lane::of(JobType::Import, Some("p1")), Lane::Playlist);
        assert_eq!(Lane::of(JobType::Import, None), Lane::Light);
        assert_eq!(Lane::of(JobType::Render, None), Lane::Light);
    }
}
