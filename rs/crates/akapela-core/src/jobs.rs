//! Jobs: long-running work (imports, Separations, Mix renders), the Lanes
//! they wait in, and what the singer can do to them (ADR 0012).
//!
//! Each Lane runs one Job at a time, oldest first, on its own thread, so a
//! Separation never holds up a Mix. A Job's Lane is derived from the Job and
//! never stored. Handlers are plain blocking functions: the heavy ones spend
//! their time in a decoder, a model or a subprocess anyway, and it keeps the
//! runner the same in an App and in the Server, whatever async runtime (if
//! any) is around it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use rusqlite::{OptionalExtension, params};

use crate::library::{JOB_COLUMNS, database, job_from_row, new_id, now_ms};

use crate::{
    Error, ErrorCode, INSTRUMENTAL_BASENAME, Job, JobListEntry, JobState, JobTake, JobTrack, JobType, Lane, Library,
    PlaylistImportLabel, Result, SeparationModel, Services, TrackId,
};

/// What to enqueue.
#[derive(Clone, Debug, Default)]
pub struct NewJob {
    pub job_type: Option<JobType>,
    pub target_id: Option<String>,
    pub separation_model: Option<SeparationModel>,
    pub playlist_import: Option<PlaylistImportLabel>,
    pub trace_parent: Option<String>,
}

impl NewJob {
    pub fn new(job_type: JobType, target_id: Option<String>) -> NewJob {
        NewJob { job_type: Some(job_type), target_id, ..NewJob::default() }
    }
}

/// A newer Job of the same type on the same target, as SQL over an outer
/// `jobs` row aliased `j`. Newer is creation order, which is also run order.
const NEWER_SIBLING: &str = "EXISTS (
  SELECT 1 FROM jobs n
  WHERE n.type = j.type AND n.target_id = j.target_id
    AND (n.created_at > j.created_at OR (n.created_at = j.created_at AND n.rowid > j.rowid))
)";

/// Whether the Job's target is gone, as SQL over an outer `jobs` row aliased `j`.
const TARGET_GONE: &str = "(j.target_id IS NOT NULL AND CASE j.type
  WHEN 'render' THEN NOT EXISTS (SELECT 1 FROM mixes m WHERE m.id = j.target_id)
  WHEN 'noop' THEN 0
  ELSE NOT EXISTS (SELECT 1 FROM tracks t WHERE t.id = j.target_id)
END)";

/// `Lane::of` as an SQL condition over a `jobs` row. Kept beside it so the two cannot drift apart.
fn lane_condition(lane: Lane) -> &'static str {
    match lane {
        Lane::Heavy => "type = 'separate'",
        Lane::Playlist => "(type = 'import' AND playlist_import_id IS NOT NULL)",
        Lane::Light => "(type != 'separate' AND NOT (type = 'import' AND playlist_import_id IS NOT NULL))",
    }
}

fn job_not_found() -> Error {
    Error::new(ErrorCode::jobNotFound, "Job not found")
}

pub(crate) fn target_gone() -> Error {
    Error::new(ErrorCode::jobTargetGone, "What this Job was working on no longer exists")
}

/// Adds a queued Job over `db`, which may be inside a transaction of the caller's.
pub(crate) fn insert_job(db: &rusqlite::Connection, new: NewJob) -> Result<Job> {
    let job_type = new.job_type.ok_or_else(|| Error::invalid("Unknown job type"))?;
    let label = new.playlist_import;
    let job = Job {
        id: new_id(),
        job_type,
        target_id: new.target_id,
        state: JobState::Queued,
        progress: 0,
        error: None,
        error_code: None,
        error_params: None,
        created_at: now_ms(),
        started_at: None,
        finished_at: None,
        trace_parent: new.trace_parent,
        separation_model: new.separation_model,
        detail: None,
        playlist_import_id: label.as_ref().map(|l| l.id.clone()),
        playlist_import_name: label.as_ref().map(|l| l.name.clone()),
        playlist_import_separate: label.as_ref().map(|l| l.separate),
    };
    db.execute(
        &format!("INSERT INTO jobs ({JOB_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, NULL, NULL, NULL, ?6, NULL, NULL, ?7, ?8, NULL, ?9, ?10, ?11)"),
        params![
            job.id,
            job.job_type.as_str(),
            job.target_id,
            job.state.as_str(),
            job.progress,
            job.created_at,
            job.trace_parent,
            job.separation_model.map(|m| m.as_str()),
            job.playlist_import_id,
            job.playlist_import_name,
            job.playlist_import_separate,
        ],
    )
    .map_err(database)?;
    Ok(job)
}

impl Library {
    /// Adds a queued Job.
    pub fn enqueue_job(&self, new: NewJob) -> Result<Job> {
        self.with_db(|db| insert_job(db, new))
    }

    pub fn job(&self, id: &str) -> Result<Job> {
        self.with_db(|db| {
            db.query_row(&format!("SELECT {JOB_COLUMNS} FROM jobs WHERE id = ?1"), [id], job_from_row).optional()
        })
        .map_err(database)?
        .ok_or_else(job_not_found)
    }

    /// Whether any Job is queued or running, read in one moment so a Job
    /// moving from one to the other never reads as nothing happening.
    pub fn jobs_busy(&self) -> Result<bool> {
        self.with_db(|db| {
            db.query_row("SELECT EXISTS (SELECT 1 FROM jobs WHERE state IN ('queued', 'running'))", [], |row| {
                row.get(0)
            })
        })
        .map_err(database)
    }

    /// Every Job worth a row on the Jobs page, in creation order: only the
    /// latest of each type on each target, so a retried failure drops out
    /// instead of sitting next to its replacement.
    pub fn list_jobs(&self) -> Result<Vec<JobListEntry>> {
        let columns = JOB_COLUMNS.split(", ").map(|c| format!("j.{}", c.trim())).collect::<Vec<_>>().join(", ");
        let sql = format!(
            "SELECT {columns},
               tr.id, tr.title, tr.artist, tr.updated_at,
               tk.id, tk.created_at,
               (SELECT count(*) FROM takes t2 WHERE t2.track_id = tk.track_id
                  AND (t2.created_at < tk.created_at OR (t2.created_at = tk.created_at AND t2.rowid <= tk.rowid))),
               me.id, me.name
             FROM jobs j
             LEFT JOIN memos me ON j.type = 'exportMemo' AND me.id = j.target_id
             LEFT JOIN mixes m ON j.type = 'render' AND m.id = j.target_id
             LEFT JOIN takes tk ON tk.id = m.take_id
             LEFT JOIN tracks tr ON j.type != 'exportMemo'
               AND tr.id = CASE WHEN j.type = 'render' THEN tk.track_id ELSE j.target_id END
             WHERE NOT {NEWER_SIBLING}
             ORDER BY j.created_at, j.rowid"
        );
        self.with_db(|db| {
            let mut statement = db.prepare(&sql)?;
            let rows = statement.query_map([], |row| {
                let job = job_from_row(row)?;
                let track = match row.get::<_, Option<String>>(17)? {
                    Some(id) => {
                        Some(JobTrack { id, title: row.get(18)?, artist: row.get(19)?, updated_at: row.get(20)? })
                    }
                    None => None,
                };
                let take = match row.get::<_, Option<String>>(21)? {
                    Some(id) => Some(JobTake { id, created_at: row.get(22)?, number: row.get(23)? }),
                    None => None,
                };
                let memo = match row.get::<_, Option<String>>(24)? {
                    Some(id) => Some(crate::JobMemo { id, name: row.get(25)? }),
                    None => None,
                };
                Ok(JobListEntry { lane: job.lane(), job, track, take, memo })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })
        .map_err(database)
    }

    /// Clears finished Jobs off the Jobs page: every succeeded and cancelled
    /// one, and every failure that has been retried or whose target is gone.
    /// A failure that is still the latest word on its Track or Mix stays,
    /// because its row carries the error that Track's page shows. Answers how many went.
    pub fn clear_finished_jobs(&self) -> Result<usize> {
        self.with_db(|db| {
            db.execute(
                &format!(
                    "DELETE FROM jobs AS j WHERE j.state IN ('succeeded', 'cancelled')
                       OR (j.state = 'failed' AND ({NEWER_SIBLING} OR {TARGET_GONE}))"
                ),
                [],
            )
        })
        .map_err(database)
    }

    /// Requeues every Job a previous run left `running`. Answers how many.
    /// Called once at startup, before any Lane starts.
    pub fn recover_stale_jobs(&self) -> Result<usize> {
        self.with_db(|db| {
            db.execute(
                "UPDATE jobs SET state = 'queued', started_at = NULL, progress = 0, detail = NULL WHERE state = 'running'",
                [],
            )
        })
        .map_err(database)
    }

    /// Moves the oldest queued Job (of `lane`, or of any Lane) to running, and answers it.
    fn claim_next_job(&self, lane: Option<Lane>) -> Result<Option<Job>> {
        let filter = lane.map(|lane| format!("AND {}", lane_condition(lane))).unwrap_or_default();
        self.with_db(|db| {
            db.query_row(
                &format!(
                    "UPDATE jobs SET state = 'running', started_at = ?1
                     WHERE id = (SELECT id FROM jobs WHERE state = 'queued' {filter} ORDER BY created_at, rowid LIMIT 1)
                     RETURNING {JOB_COLUMNS}"
                ),
                [now_ms()],
                job_from_row,
            )
            .optional()
        })
        .map_err(database)
    }

    fn set_job_progress(&self, id: &str, percent: f64) -> Result<()> {
        let percent = if percent.is_finite() { percent.clamp(0.0, 100.0).round() as i64 } else { 0 };
        self.with_db(|db| db.execute("UPDATE jobs SET progress = ?1 WHERE id = ?2", params![percent, id]))
            .map_err(database)
            .map(drop)
    }

    fn set_job_detail(&self, id: &str, detail: Option<&str>) -> Result<()> {
        self.with_db(|db| db.execute("UPDATE jobs SET detail = ?1 WHERE id = ?2", params![detail, id]))
            .map_err(database)
            .map(drop)
    }

    /// Ends a running Job. `AND state = 'running'` throughout: a cancelled
    /// Job's row already says so, and whatever its handler did after that
    /// must not turn it into a success or a failure.
    fn finish_job(&self, id: &str, outcome: &Result<()>) -> Result<()> {
        self.with_db(|db| match outcome {
            Ok(()) => db.execute(
                "UPDATE jobs SET state = 'succeeded', progress = 100, finished_at = ?1 WHERE id = ?2 AND state = 'running'",
                params![now_ms(), id],
            ),
            Err(error) => {
                // The raw English stays in `error`, for the log and the Details; the
                // code is what the singer reads. A full disk says so even inside a
                // failure with a code of its own, since freeing space is what fixes it.
                let failure = if crate::error::is_disk_full(&error.message) {
                    crate::CodedFailure::new(ErrorCode::diskFull)
                } else {
                    error.failure.clone()
                };
                db.execute(
                    "UPDATE jobs SET state = 'failed', error = ?1, error_code = ?2, error_params = ?3, finished_at = ?4
                     WHERE id = ?5 AND state = 'running'",
                    params![
                        error.message,
                        failure.code.as_str(),
                        serde_json::Value::Object(failure.params).to_string(),
                        now_ms(),
                        id
                    ],
                )
            }
        })
        .map_err(database)
        .map(drop)
    }

    fn has_newer_sibling(&self, job: &Job) -> Result<bool> {
        if job.target_id.is_none() {
            return Ok(false);
        }
        self.with_db(|db| {
            db.query_row(&format!("SELECT {NEWER_SIBLING} FROM jobs j WHERE j.id = ?1"), [&job.id], |row| row.get(0))
        })
        .map_err(database)
    }

    /// Puts a cancelled Job's target back the way it was before the Job was
    /// asked for, so a Track the singer changed their mind about looks untouched.
    fn undo_job(&self, job: &Job) -> Result<()> {
        let Some(target) = job.target_id.as_deref() else { return Ok(()) };
        match job.job_type {
            JobType::Separate => {
                // Back to having Stems if it was being re-separated, and to never having been asked if not.
                let id = TrackId(target.to_owned());
                let state = if self.audio_file(&id, INSTRUMENTAL_BASENAME).is_some() { "ready" } else { "none" };
                self.with_db(|db| {
                    db.execute(
                        "UPDATE tracks SET separation_state = ?1, updated_at = ?2 WHERE id = ?3",
                        params![state, now_ms(), target],
                    )
                })
                .map_err(database)?;
            }
            JobType::Import => {
                // A half-imported Track nobody wanted is clutter. One that has finished
                // importing stays: a Playlist Import's Job still runs while it fetches its Lyrics.
                let imported: bool = self
                    .with_db(|db| {
                        db.query_row(
                            "SELECT EXISTS (SELECT 1 FROM tracks WHERE id = ?1 AND import_state = 'ready')",
                            [target],
                            |row| row.get(0),
                        )
                    })
                    .map_err(database)?;
                if !imported {
                    match self.delete_track_keeping_job(&TrackId(target.to_owned()), Some(&job.id)) {
                        Err(error) if error.code() == ErrorCode::trackNotFound => {}
                        other => other?,
                    }
                }
            }
            JobType::Render => {
                let removed: Option<(Option<String>, Option<String>, String)> = self
                    .with_db(|db| {
                        db.query_row(
                            "DELETE FROM mixes WHERE id = ?1
                             RETURNING mp3_path, wav_path, (SELECT track_id FROM takes WHERE takes.id = mixes.take_id)",
                            [target],
                            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                        )
                        .optional()
                    })
                    .map_err(database)?;
                if let Some((mp3, wav, track)) = removed {
                    let dir = self.track_dir(&TrackId(track));
                    for file in [mp3, wav].into_iter().flatten() {
                        let _ = std::fs::remove_file(dir.join(file));
                    }
                }
            }
            // The export before it was dropped when this one was asked for; there is nothing to put back.
            JobType::ExportMemo | JobType::Noop => {}
        }
        Ok(())
    }

    /// Asks again for what a failed Job was doing. Always a new Job; the
    /// failed one keeps its error, and drops off the Jobs page because it is
    /// no longer the latest on its target.
    pub fn retry_job(&self, id: &str) -> Result<Job> {
        let job = self.job(id)?;
        let refuse = |code, message: &str| Err(Error::new(code, message));
        if job.state != JobState::Failed {
            return refuse(ErrorCode::notRetryable, "Only a failed Job can be retried");
        }
        if self.has_newer_sibling(&job)? {
            return refuse(ErrorCode::notRetryable, "This Job has already been retried");
        }
        let target = job.target_id.clone();
        match job.job_type {
            JobType::Import => {
                let track = target.map(TrackId).ok_or_else(target_gone)?;
                let track = self.track(&track).map_err(|_| target_gone())?;
                // Searching again would find nothing again; the Track's page asks for a link.
                if track.source_kind == crate::SourceKind::Youtube && track.source_ref.is_empty() {
                    return refuse(ErrorCode::youtubeLinkNeeded, "Paste a YouTube link to import this Track from");
                }
                self.with_db(|db| {
                    db.execute(
                        "UPDATE tracks SET import_state = 'importing', updated_at = ?1 WHERE id = ?2",
                        params![now_ms(), track.id.0],
                    )
                })
                .map_err(database)?;
                self.enqueue_job(NewJob {
                    playlist_import: job.playlist_import(),
                    ..NewJob::new(JobType::Import, Some(track.id.0))
                })
            }
            JobType::Separate => {
                let track = target.map(TrackId).ok_or_else(target_gone)?;
                self.track(&track).map_err(|_| target_gone())?;
                // Asked again with the Model it was asked for, and still part of its Playlist Import.
                self.start_separation(&track, job.separation_model.unwrap_or_default(), job.playlist_import())
            }
            JobType::Render => {
                let mix = target.ok_or_else(target_gone)?;
                let exists: bool = self
                    .with_db(|db| {
                        db.query_row("SELECT EXISTS (SELECT 1 FROM mixes WHERE id = ?1)", [&mix], |row| row.get(0))
                    })
                    .map_err(database)?;
                if !exists {
                    return Err(target_gone());
                }
                let retried = self.enqueue_job(NewJob::new(JobType::Render, Some(mix.clone())))?;
                self.with_db(|db| {
                    db.execute(
                        "UPDATE mixes SET job_id = ?1, updated_at = ?2 WHERE id = ?3",
                        params![retried.id, now_ms(), mix],
                    )
                })
                .map_err(database)?;
                Ok(retried)
            }
            JobType::ExportMemo => {
                let memo = target.ok_or_else(target_gone)?;
                self.memo(&memo).map_err(|_| target_gone())?;
                self.enqueue_job(NewJob::new(JobType::ExportMemo, Some(memo)))
            }
            JobType::Noop => self.enqueue_job(NewJob::new(JobType::Noop, target)),
        }
    }

    /// Puts a Track into separating state and enqueues the Job that writes
    /// its Stems. The Separation Model is fixed now, when it is asked for.
    pub fn start_separation(
        &self,
        track: &TrackId,
        model: SeparationModel,
        playlist_import: Option<PlaylistImportLabel>,
    ) -> Result<Job> {
        self.with_db(|db| {
            db.execute(
                "UPDATE tracks SET separation_state = 'separating', updated_at = ?1 WHERE id = ?2",
                params![now_ms(), track.0],
            )
        })
        .map_err(database)?;
        self.enqueue_job(NewJob {
            separation_model: Some(model),
            playlist_import,
            ..NewJob::new(JobType::Separate, Some(track.0.clone()))
        })
    }
}

/// What a handler gets: the Job, the Library, and ways to report on and
/// notice a cancel.
pub struct JobContext<'a> {
    pub job: &'a Job,
    pub library: &'a Library,
    /// Everything outside the Library: yt-dlp, album art, Lyrics Providers.
    pub services: &'a Services,
    cancel: &'a Cancel,
}

impl JobContext<'_> {
    /// Puts `percent` (clamped 0 to 100) on the Job.
    pub fn progress(&self, percent: f64) -> Result<()> {
        self.library.set_job_progress(&self.job.id, percent)
    }

    /// One line about what it is doing that progress cannot say: a `JobDetail` token, or nothing.
    pub fn detail(&self, detail: Option<&str>) -> Result<()> {
        self.library.set_job_detail(&self.job.id, detail)
    }

    /// Whether the singer cancelled this Job. A handler checks it between
    /// steps, stops whatever it spawned, removes its partial output, and
    /// returns; the row already says `cancelled`, and the undo runs once the
    /// handler has let go. Shutdown never sets it.
    pub fn cancelled(&self) -> bool {
        self.cancel.requested.load(Ordering::SeqCst)
    }
}

/// One Job type's work.
pub trait JobHandler: Send + Sync {
    fn run(&self, ctx: &JobContext) -> Result<()>;
}

impl<F: Fn(&JobContext) -> Result<()> + Send + Sync> JobHandler for F {
    fn run(&self, ctx: &JobContext) -> Result<()> {
        self(ctx)
    }
}

/// A running Job's cancel: asked for by the singer, and seen through once its handler lets go.
#[derive(Default)]
struct Cancel {
    requested: AtomicBool,
    finished: Mutex<bool>,
    done: Condvar,
}

/// Claims queued Jobs and runs them to the end, one at a time per Lane, and
/// carries out what the singer asks of them.
pub struct Jobs {
    library: Arc<Library>,
    services: Services,
    handlers: HashMap<JobType, Arc<dyn JobHandler>>,
    running: Mutex<HashMap<String, Arc<Cancel>>>,
    /// Woken on every enqueue, so an idle Lane starts at once rather than at its next poll.
    wake: (Mutex<u64>, Condvar),
    stop: AtomicBool,
    /// Set while the Library's files are being replaced: no Lane claims a Job.
    held: AtomicBool,
}

/// How often an idle Lane looks for work when nothing wakes it.
const IDLE_POLL: Duration = Duration::from_millis(1000);

impl Jobs {
    /// Jobs with nothing outside the Library: a YouTube import fails, as it would offline.
    pub fn new(library: Arc<Library>) -> Jobs {
        Jobs::with_services(library, Services::offline())
    }

    pub fn with_services(library: Arc<Library>, services: Services) -> Jobs {
        let mut jobs = Jobs {
            library,
            services,
            handlers: HashMap::new(),
            running: Mutex::new(HashMap::new()),
            wake: (Mutex::new(0), Condvar::new()),
            stop: AtomicBool::new(false),
            held: AtomicBool::new(false),
        };
        jobs.handle(JobType::Noop, |ctx: &JobContext| ctx.progress(50.0));
        jobs.handle(JobType::Import, crate::library::tracks::run_import);
        jobs.handle(JobType::Render, crate::library::mixes::run_render);
        jobs.handle(JobType::ExportMemo, crate::library::memos::run_memo_export);
        jobs
    }

    /// Runs `handler` for Jobs of `job_type`, in place of any before it.
    pub fn handle(&mut self, job_type: JobType, handler: impl JobHandler + 'static) {
        self.handlers.insert(job_type, Arc::new(handler));
    }

    pub fn library(&self) -> &Library {
        &self.library
    }

    /// Adds a queued Job and wakes the Lanes.
    pub fn enqueue(&self, new: NewJob) -> Result<Job> {
        let job = self.library.enqueue_job(new)?;
        self.wake();
        Ok(job)
    }

    /// Wakes every idle Lane, after something was queued outside `enqueue`.
    pub fn wake(&self) {
        *self.wake.0.lock().unwrap() += 1;
        self.wake.1.notify_all();
    }

    /// Runs at most one Job of `lane` (of any Lane when `None`). Answers
    /// whether there was one.
    pub fn run_once(&self, lane: Option<Lane>) -> Result<bool> {
        let cancel = Arc::new(Cancel::default());
        let job = {
            // Claimed under the lock `while_held` takes, so a hold never misses a Job just starting.
            let mut running = self.running.lock().unwrap();
            if self.held.load(Ordering::SeqCst) {
                return Ok(false);
            }
            let Some(job) = self.library.claim_next_job(lane)? else { return Ok(false) };
            running.insert(job.id.clone(), cancel.clone());
            job
        };

        let ctx = JobContext { job: &job, library: &self.library, services: &self.services, cancel: &cancel };
        let outcome = match self.handlers.get(&job.job_type) {
            Some(handler) => {
                // A handler that panics fails its Job rather than taking its Lane down.
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handler.run(&ctx))).unwrap_or_else(|panic| {
                    let message = panic
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                        .unwrap_or_else(|| "the Job's handler panicked".into());
                    Err(Error::unexpected(message))
                })
            }
            None => Err(Error::unexpected(format!("no handler for job type '{}'", job.job_type.as_str()))),
        };
        let finished = self.library.finish_job(&job.id, &outcome);

        self.running.lock().unwrap().remove(&job.id);
        *cancel.finished.lock().unwrap() = true;
        cancel.done.notify_all();
        finished.map(|_| true)
    }

    /// Cancels a queued or running Job and puts its target back the way it
    /// was before the Job was asked for. The row stays, `cancelled`, until
    /// the singer clears it. A running Job is marked first, then its handler
    /// is told and waited for, so the undo never races a handler still writing.
    pub fn cancel(&self, id: &str) -> Result<Job> {
        let job = self.library.job(id)?;
        let changed = self
            .library
            .with_db(|db| {
                db.execute(
                    "UPDATE jobs SET state = 'cancelled', error = NULL, finished_at = ?1
                     WHERE id = ?2 AND state IN ('queued', 'running')",
                    params![now_ms(), id],
                )
            })
            .map_err(database)?;
        if changed == 0 {
            return Err(Error::new(ErrorCode::jobFinished, "This Job has already finished"));
        }
        let running = self.running.lock().unwrap().get(id).cloned();
        if let Some(cancel) = running {
            cancel.requested.store(true, Ordering::SeqCst);
            let mut finished = cancel.finished.lock().unwrap();
            while !*finished {
                finished = cancel.done.wait(finished).unwrap();
            }
        }
        self.library.undo_job(&job)?;
        self.library.job(id)
    }

    /// Cancels every queued or running Job of one Playlist Import, each the
    /// ordinary way. Tracks that already finished importing stay. Answers how many.
    pub fn cancel_playlist_import(&self, playlist_import_id: &str) -> Result<usize> {
        // Queued first, newest first, so none of them starts while the running ones are being stopped.
        let ids: Vec<String> = self
            .library
            .with_db(|db| {
                let mut statement = db.prepare(
                    "SELECT id FROM jobs WHERE playlist_import_id = ?1 AND state IN ('queued', 'running')
                     ORDER BY state = 'running', created_at DESC",
                )?;
                let ids = statement.query_map([playlist_import_id], |row| row.get(0))?;
                ids.collect::<rusqlite::Result<_>>()
            })
            .map_err(database)?;
        let mut cancelled = 0;
        for id in ids {
            match self.cancel(&id) {
                Ok(_) => cancelled += 1,
                // It finished, or went with its Track, while the others were being cancelled.
                Err(error) if matches!(error.code(), ErrorCode::jobFinished | ErrorCode::jobNotFound) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(cancelled)
    }

    /// Asks again for what a failed Job was doing, and wakes the Lanes.
    pub fn retry(&self, id: &str) -> Result<Job> {
        let job = self.library.retry_job(id)?;
        self.wake();
        Ok(job)
    }

    /// Requeues what a previous run left running, then runs every Lane on its
    /// own thread until `shutdown`. Shutdown stops a Lane between Jobs, never mid-Job.
    pub fn start(self: &Arc<Self>) -> Result<()> {
        let recovered = self.library.recover_stale_jobs()?;
        if recovered > 0 {
            eprintln!("Requeued {recovered} Job(s) a previous run left running");
        }
        for lane in Lane::ALL {
            let jobs = self.clone();
            std::thread::Builder::new().name(format!("akapela-jobs-{lane:?}").to_lowercase()).spawn(move || {
                while !jobs.stop.load(Ordering::SeqCst) {
                    let seen = *jobs.wake.0.lock().unwrap();
                    match jobs.run_once(Some(lane)) {
                        Ok(true) => continue,
                        Ok(false) => {}
                        Err(error) => eprintln!("The {lane:?} Lane could not run a Job: {error}"),
                    }
                    let guard = jobs.wake.0.lock().unwrap();
                    if *guard == seen && !jobs.stop.load(Ordering::SeqCst) {
                        let _ = jobs.wake.1.wait_timeout(guard, IDLE_POLL);
                    }
                }
            })?;
        }
        Ok(())
    }

    /// Runs `work` with no Job running: each running one is told to stop and
    /// waited for, and none starts until `work` is done. What it left
    /// running is queued again afterwards, as after a restart.
    pub fn while_held<T>(&self, work: impl FnOnce() -> Result<T>) -> Result<T> {
        let stopping: Vec<Arc<Cancel>> = {
            let running = self.running.lock().unwrap();
            self.held.store(true, Ordering::SeqCst);
            running.values().cloned().collect()
        };
        for cancel in &stopping {
            cancel.requested.store(true, Ordering::SeqCst);
        }
        for cancel in &stopping {
            let mut finished = cancel.finished.lock().unwrap();
            while !*finished {
                finished = cancel.done.wait(finished).unwrap();
            }
        }
        let result = work().and_then(|value| self.library.recover_stale_jobs().map(|_| value));
        self.held.store(false, Ordering::SeqCst);
        self.wake();
        result
    }

    /// Stops every Lane once its current Job ends.
    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::SeqCst);
        self.wake();
    }
}

#[cfg(test)]
mod tests;
