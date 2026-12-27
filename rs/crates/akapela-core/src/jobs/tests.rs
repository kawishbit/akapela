use std::sync::mpsc;

use super::*;
use crate::{Audio, NewTake};

fn tone() -> Audio {
    let samples = (0..4410).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
    Audio { samples, sample_rate: 44_100, channels: 1 }
}

struct Setup {
    _dir: tempfile::TempDir,
    jobs: Arc<Jobs>,
}

impl Setup {
    fn new() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let library = Arc::new(Library::open(dir.path()).unwrap());
        Setup { _dir: dir, jobs: Arc::new(Jobs::new(library)) }
    }

    fn library(&self) -> &Library {
        self.jobs.library()
    }

    /// A Job with a fixed id and creation time, as the Nuxt tests write them.
    fn enqueue(&self, id: &str, job_type: &str, created_at: i64, playlist: Option<&str>) {
        self.library()
            .with_db(|db| {
                db.execute(
                    "INSERT INTO jobs (id, type, state, progress, created_at, playlist_import_id, playlist_import_name)
                     VALUES (?1, ?2, 'queued', 0, ?3, ?4, CASE WHEN ?4 IS NULL THEN NULL ELSE 'All Out 80s' END)",
                    params![id, job_type, created_at, playlist],
                )
            })
            .unwrap();
    }

    fn state(&self, id: &str) -> JobState {
        self.library().job(id).unwrap().state
    }

    fn set_state(&self, id: &str, state: &str) {
        self.library()
            .with_db(|db| db.execute("UPDATE jobs SET state = ?1 WHERE id = ?2", params![state, id]))
            .unwrap();
    }

    fn handle(&mut self, job_type: JobType, handler: impl JobHandler + 'static) {
        Arc::get_mut(&mut self.jobs).unwrap().handle(job_type, handler);
    }

    /// A Track still importing, with its import Job.
    fn importing_track(&self) -> (TrackId, Job) {
        let track = self.library().import_audio("Yesterday", "upload", tone()).unwrap();
        self.library()
            .with_db(|db| db.execute("UPDATE tracks SET import_state = 'importing' WHERE id = ?1", [&track.id.0]))
            .unwrap();
        let job = self.jobs.enqueue(NewJob::new(JobType::Import, Some(track.id.0.clone()))).unwrap();
        (track.id, job)
    }

    fn ready_track(&self) -> TrackId {
        self.library().import_audio("Yesterday", "upload", tone()).unwrap().id
    }

    /// A Take of a Track, and a Mix of it with its render Job.
    fn mix(&self, track: &TrackId) -> (String, String, Job) {
        let take = self
            .library()
            .save_take(
                track,
                NewTake {
                    audio: tone(),
                    start_position_seconds: 0.0,
                    adjustments: Default::default(),
                    backing_source: Default::default(),
                    stem_levels: Default::default(),
                },
            )
            .unwrap();
        let mix = new_id();
        let job = self.jobs.enqueue(NewJob::new(JobType::Render, Some(mix.clone()))).unwrap();
        self.library()
            .with_db(|db| {
                db.execute(
                    "INSERT INTO mixes (id, take_id, mp3_path, pitch_semitones, tempo_percent, linked, latency_nudge_ms,
                       vocal_gain, backing_gain, job_id, created_at, updated_at)
                     VALUES (?1, ?2, ?3, 0, 100, 1, 0, 1, 1, ?4, 1, 1)",
                    params![mix, take.id.0, format!("mixes/{mix}.mp3"), job.id],
                )
            })
            .unwrap();
        (take.id.0, mix, job)
    }
}

// The runner.

#[test]
fn runs_a_queued_noop_job_to_succeeded() {
    let t = Setup::new();
    let job = t.jobs.enqueue(NewJob::new(JobType::Noop, None)).unwrap();
    assert!(t.jobs.run_once(None).unwrap());
    let done = t.library().job(&job.id).unwrap();
    assert_eq!((done.state, done.progress, done.error_code), (JobState::Succeeded, 100, None));
    assert!(done.started_at.is_some() && done.finished_at.is_some());
}

#[test]
fn reports_nothing_to_do_on_an_empty_queue() {
    assert!(!Setup::new().jobs.run_once(None).unwrap());
}

#[test]
fn records_a_failure_without_a_code_as_unexpected_keeping_the_raw_text() {
    let mut t = Setup::new();
    t.handle(JobType::Noop, |_: &JobContext| Err(Error::unexpected("the model fell over")));
    t.enqueue("j1", "noop", 1000, None);
    t.jobs.run_once(None).unwrap();
    let job = t.library().job("j1").unwrap();
    assert_eq!(job.state, JobState::Failed);
    assert_eq!(job.error_code, Some(ErrorCode::unexpected));
    assert_eq!(job.error.as_deref(), Some("the model fell over"));
}

#[test]
fn records_a_coded_failure_with_its_code_and_parameters() {
    let mut t = Setup::new();
    t.handle(JobType::Noop, |_: &JobContext| {
        Err(Error::coded(crate::CodedFailure::new(ErrorCode::toolMissing).with("tool", "yt-dlp"), "yt-dlp is missing"))
    });
    t.enqueue("j1", "noop", 1000, None);
    t.jobs.run_once(None).unwrap();
    let job = t.library().job("j1").unwrap();
    assert_eq!(job.error_code, Some(ErrorCode::toolMissing));
    assert_eq!(job.error_params.unwrap()["tool"], "yt-dlp");
    assert_eq!(job.error.as_deref(), Some("yt-dlp is missing"));
}

#[test]
fn records_a_full_disk_as_such_even_inside_a_failure_with_a_code_of_its_own() {
    let mut t = Setup::new();
    t.handle(JobType::Noop, |_: &JobContext| {
        Err(Error::new(ErrorCode::audioUndecodable, "write failed: No space left on device"))
    });
    t.enqueue("j1", "noop", 1000, None);
    t.jobs.run_once(None).unwrap();
    assert_eq!(t.library().job("j1").unwrap().error_code, Some(ErrorCode::diskFull));
}

#[test]
fn fails_a_job_type_without_a_handler_or_a_panicking_handler_rather_than_hanging() {
    let mut t = Setup::new();
    t.handle(JobType::Noop, |_: &JobContext| -> Result<()> { panic!("boom") });
    t.enqueue("separate", "separate", 1000, None);
    t.enqueue("panics", "noop", 2000, None);
    t.jobs.run_once(None).unwrap();
    t.jobs.run_once(None).unwrap();
    let separate = t.library().job("separate").unwrap();
    assert_eq!(separate.state, JobState::Failed);
    assert!(separate.error.unwrap().contains("no handler for job type 'separate'"));
    let panicked = t.library().job("panics").unwrap();
    assert_eq!((panicked.state, panicked.error.as_deref()), (JobState::Failed, Some("boom")));
}

#[test]
fn runs_jobs_one_at_a_time_in_creation_order() {
    let t = Setup::new();
    t.enqueue("second", "noop", 2000, None);
    t.enqueue("first", "noop", 1000, None);
    t.jobs.run_once(None).unwrap();
    assert_eq!((t.state("first"), t.state("second")), (JobState::Succeeded, JobState::Queued));
    t.jobs.run_once(None).unwrap();
    assert_eq!(t.state("second"), JobState::Succeeded);
}

#[test]
fn runs_only_separations_in_the_heavy_lane_and_everything_else_in_the_light_one() {
    let mut t = Setup::new();
    let (ran_tx, ran) = mpsc::channel::<String>();
    for job_type in [JobType::Separate, JobType::Render, JobType::Import] {
        let ran_tx = Mutex::new(ran_tx.clone());
        t.handle(job_type, move |ctx: &JobContext| {
            ran_tx.lock().unwrap().send(ctx.job.id.clone()).unwrap();
            Ok(())
        });
    }
    t.enqueue("sep", "separate", 1000, None);
    t.enqueue("mix", "render", 2000, None);
    t.enqueue("imp", "import", 3000, None);

    assert!(t.jobs.run_once(Some(Lane::Light)).unwrap());
    assert!(t.jobs.run_once(Some(Lane::Light)).unwrap());
    assert!(!t.jobs.run_once(Some(Lane::Light)).unwrap());
    assert_eq!(t.state("sep"), JobState::Queued);
    assert!(t.jobs.run_once(Some(Lane::Heavy)).unwrap());
    assert!(!t.jobs.run_once(Some(Lane::Heavy)).unwrap());
    assert_eq!(ran.try_iter().collect::<Vec<_>>(), ["mix", "imp", "sep"]);
}

#[test]
fn a_playlist_imports_imports_wait_in_their_own_lane_and_a_separation_it_asked_for_is_heavy() {
    let mut t = Setup::new();
    let (seen_tx, seen) = mpsc::channel::<Job>();
    let seen_tx = Mutex::new(seen_tx);
    t.handle(JobType::Import, move |ctx: &JobContext| {
        seen_tx.lock().unwrap().send(ctx.job.clone()).unwrap();
        Ok(())
    });
    t.handle(JobType::Separate, |_: &JobContext| Ok(()));
    t.enqueue("pl-1", "import", 1000, Some("p1"));
    t.enqueue("by-hand", "import", 2000, None);
    t.enqueue("sep", "separate", 3000, Some("p1"));

    assert!(t.jobs.run_once(Some(Lane::Light)).unwrap());
    assert!(!t.jobs.run_once(Some(Lane::Light)).unwrap());
    assert_eq!(t.state("pl-1"), JobState::Queued);
    assert!(t.jobs.run_once(Some(Lane::Playlist)).unwrap());
    assert!(!t.jobs.run_once(Some(Lane::Playlist)).unwrap());
    assert!(t.jobs.run_once(Some(Lane::Heavy)).unwrap());

    let pl = seen.try_iter().find(|job| job.id == "pl-1").unwrap();
    assert_eq!(
        pl.playlist_import().unwrap(),
        PlaylistImportLabel { id: "p1".into(), name: "All Out 80s".into(), separate: true }
    );
}

/// Two Lanes run side by side, and a Job waits behind its own Lane only.
#[test]
fn starts_a_queued_mix_while_a_separation_is_running() {
    let mut t = Setup::new();
    let (release, held) = mpsc::channel::<()>();
    let held = Mutex::new(held);
    t.handle(JobType::Separate, move |_: &JobContext| {
        held.lock().unwrap().recv().unwrap();
        Ok(())
    });
    t.handle(JobType::Render, |_: &JobContext| Ok(()));
    t.enqueue("sep1", "separate", 1000, None);
    t.enqueue("sep2", "separate", 1500, None);
    t.enqueue("mix", "render", 2000, None);

    let jobs = t.jobs.clone();
    let heavy = std::thread::spawn(move || jobs.run_once(Some(Lane::Heavy)).unwrap());
    while t.state("sep1") != JobState::Running {
        std::thread::yield_now();
    }
    assert!(t.jobs.run_once(Some(Lane::Light)).unwrap());

    assert_eq!(t.state("sep1"), JobState::Running);
    assert_eq!(t.state("mix"), JobState::Succeeded);
    assert_eq!(t.state("sep2"), JobState::Queued);
    release.send(()).unwrap();
    heavy.join().unwrap();
    assert_eq!(t.state("sep1"), JobState::Succeeded);
}

#[test]
fn requeues_a_stale_running_job_on_startup() {
    let t = Setup::new();
    t.enqueue("j1", "noop", 1000, None);
    t.library()
        .with_db(|db| {
            db.execute(
                "UPDATE jobs SET state = 'running', started_at = 1500, progress = 40, detail = 'x' WHERE id = 'j1'",
                [],
            )
        })
        .unwrap();
    // A Lane does not recover it on its own.
    assert!(!t.jobs.run_once(None).unwrap());
    assert_eq!(t.library().recover_stale_jobs().unwrap(), 1);
    let job = t.library().job("j1").unwrap();
    assert_eq!((job.state, job.started_at, job.progress, job.detail), (JobState::Queued, None, 0, None));
}

#[test]
fn reflects_a_handlers_progress_and_ends_at_100() {
    let mut t = Setup::new();
    let (seen_tx, seen) = mpsc::channel::<i64>();
    let seen_tx = Mutex::new(seen_tx);
    t.handle(JobType::Noop, move |ctx: &JobContext| {
        ctx.progress(42.4)?;
        seen_tx.lock().unwrap().send(ctx.library.job(&ctx.job.id)?.progress).unwrap();
        ctx.progress(250.0)?;
        seen_tx.lock().unwrap().send(ctx.library.job(&ctx.job.id)?.progress).unwrap();
        Ok(())
    });
    t.enqueue("j1", "noop", 1000, None);
    t.jobs.run_once(None).unwrap();
    assert_eq!(seen.try_iter().collect::<Vec<_>>(), [42, 100]);
    assert_eq!(t.library().job("j1").unwrap().progress, 100);
}

#[test]
fn the_lanes_run_what_is_queued_and_stop_on_shutdown() {
    let t = Setup::new();
    t.jobs.start().unwrap();
    let job = t.jobs.enqueue(NewJob::new(JobType::Noop, None)).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while t.state(&job.id) != JobState::Succeeded {
        assert!(std::time::Instant::now() < deadline, "the Lane never ran the Job");
        std::thread::sleep(Duration::from_millis(5));
    }
    t.jobs.shutdown();
}

// Cancelling.

#[test]
fn a_cancelled_running_job_ends_cancelled_never_failed_and_frees_its_lane() {
    let mut t = Setup::new();
    t.handle(JobType::Noop, |ctx: &JobContext| {
        while !ctx.cancelled() {
            std::thread::sleep(Duration::from_millis(1));
        }
        Err(Error::unexpected("stopped"))
    });
    t.enqueue("j1", "noop", 1000, None);
    t.enqueue("j2", "noop", 2000, None);
    let jobs = t.jobs.clone();
    let lane = std::thread::spawn(move || jobs.run_once(None).unwrap());
    while t.state("j1") != JobState::Running {
        std::thread::yield_now();
    }

    let cancelled = t.jobs.cancel("j1").unwrap();
    lane.join().unwrap();

    assert_eq!((cancelled.state, cancelled.error), (JobState::Cancelled, None));
    assert_eq!(t.library().job("j1").unwrap().error_code, None);
    assert_eq!(t.state("j2"), JobState::Queued);
}

#[test]
fn a_cancelled_first_separation_leaves_the_track_as_if_never_asked() {
    let t = Setup::new();
    let track = t.ready_track();
    let job = t.library().start_separation(&track, SeparationModel::default(), None).unwrap();
    t.jobs.cancel(&job.id).unwrap();
    assert_eq!(t.library().track(&track).unwrap().separation_state, crate::SeparationState::None);
}

#[test]
fn a_cancelled_re_separation_leaves_the_track_ready_on_the_stems_it_had() {
    let t = Setup::new();
    let track = t.ready_track();
    std::fs::write(t.library().track_dir(&track).join("instrumental.wav"), "the old instrumental").unwrap();
    let job = t.library().start_separation(&track, SeparationModel::default(), None).unwrap();
    t.jobs.cancel(&job.id).unwrap();
    assert_eq!(t.library().track(&track).unwrap().separation_state, crate::SeparationState::Ready);
    let kept = std::fs::read_to_string(t.library().track_dir(&track).join("instrumental.wav")).unwrap();
    assert_eq!(kept, "the old instrumental");
}

#[test]
fn a_cancelled_import_deletes_its_track_and_directory_but_keeps_the_cancelled_job() {
    let t = Setup::new();
    let (track, job) = t.importing_track();
    let dir = t.library().track_dir(&track);
    t.jobs.cancel(&job.id).unwrap();
    assert_eq!(t.library().track(&track).unwrap_err().code(), ErrorCode::trackNotFound);
    assert!(!dir.exists());
    assert_eq!(t.state(&job.id), JobState::Cancelled);
    // Still listed, with no Track to name.
    let listed = t.library().list_jobs().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!((listed[0].job.id.as_str(), &listed[0].track), (job.id.as_str(), &None));
}

#[test]
fn a_cancelled_mix_deletes_the_mix_and_its_file_and_leaves_its_take() {
    let t = Setup::new();
    let track = t.ready_track();
    let (take, mix, job) = t.mix(&track);
    let file = t.library().track_dir(&track).join(format!("mixes/{mix}.mp3"));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "partial").unwrap();

    t.jobs.cancel(&job.id).unwrap();

    assert!(t.library().mixes(&crate::TakeId(take.clone())).unwrap().is_empty());
    assert!(!file.exists());
    assert_eq!(t.library().takes(&track).unwrap().len(), 1);
}

#[test]
fn a_finished_job_is_left_alone_and_the_answer_says_why() {
    let t = Setup::new();
    t.enqueue("j1", "noop", 1000, None);
    t.set_state("j1", "succeeded");
    assert_eq!(t.jobs.cancel("j1").unwrap_err().code(), ErrorCode::jobFinished);
    assert_eq!(t.jobs.cancel("nope").unwrap_err().code(), ErrorCode::jobNotFound);
    assert_eq!(t.state("j1"), JobState::Succeeded);
}

#[test]
fn cancelling_a_playlist_import_cancels_its_queued_jobs_only() {
    let t = Setup::new();
    t.enqueue("pl-1", "noop", 1000, Some("p1"));
    t.enqueue("pl-2", "noop", 2000, Some("p1"));
    t.enqueue("pl-done", "noop", 500, Some("p1"));
    t.set_state("pl-done", "succeeded");
    t.enqueue("other", "noop", 3000, None);
    assert_eq!(t.jobs.cancel_playlist_import("p1").unwrap(), 2);
    assert_eq!(
        [t.state("pl-1"), t.state("pl-2"), t.state("pl-done"), t.state("other")],
        [JobState::Cancelled, JobState::Cancelled, JobState::Succeeded, JobState::Queued]
    );
}

// Retrying.

fn fail(t: &Setup, id: &str) {
    t.library()
        .with_db(|db| {
            db.execute(
                "UPDATE jobs SET state = 'failed', error = 'boom', error_code = 'unexpected' WHERE id = ?1",
                [id],
            )
        })
        .unwrap();
}

#[test]
fn a_failed_import_gets_a_new_job_and_the_failed_one_keeps_its_error() {
    let t = Setup::new();
    let (track, job) = t.importing_track();
    fail(&t, &job.id);
    t.library()
        .with_db(|db| db.execute("UPDATE tracks SET import_state = 'failed' WHERE id = ?1", [&track.0]))
        .unwrap();

    let retried = t.jobs.retry(&job.id).unwrap();

    assert_ne!(retried.id, job.id);
    assert_eq!((retried.job_type, retried.state), (JobType::Import, JobState::Queued));
    assert_eq!(t.library().track(&track).unwrap().import_state, crate::ImportState::Importing);
    assert_eq!(t.library().job(&job.id).unwrap().error.as_deref(), Some("boom"));
    // Only the latest Job on the Track is listed.
    let listed: Vec<_> = t.library().list_jobs().unwrap().into_iter().map(|e| e.job.id).collect();
    assert_eq!(listed, std::slice::from_ref(&retried.id));
    // And a failure that has already been retried is not retried twice.
    assert_eq!(t.jobs.retry(&job.id).unwrap_err().code(), ErrorCode::notRetryable);
}

#[test]
fn a_failed_separation_is_asked_for_again_with_its_own_model() {
    let t = Setup::new();
    let track = t.ready_track();
    let model = *SeparationModel::ALL.last().unwrap();
    let job = t.library().start_separation(&track, model, None).unwrap();
    fail(&t, &job.id);
    let retried = t.jobs.retry(&job.id).unwrap();
    assert_eq!((retried.job_type, retried.separation_model), (JobType::Separate, Some(model)));
    assert_eq!(t.library().track(&track).unwrap().separation_state, crate::SeparationState::Separating);
}

#[test]
fn a_failed_mix_is_rendered_again_on_the_same_mix() {
    let t = Setup::new();
    let track = t.ready_track();
    let (take, mix, job) = t.mix(&track);
    fail(&t, &job.id);
    let retried = t.jobs.retry(&job.id).unwrap();
    assert_eq!(retried.target_id.as_deref(), Some(mix.as_str()));
    let mixes = t.library().mixes(&crate::TakeId(take)).unwrap();
    assert_eq!(mixes[0].job_id, retried.id);
}

#[test]
fn only_a_failed_job_with_its_target_still_there_can_be_retried() {
    let t = Setup::new();
    t.enqueue("queued", "noop", 1000, None);
    assert_eq!(t.jobs.retry("queued").unwrap_err().code(), ErrorCode::notRetryable);

    let track = t.ready_track();
    let job = t.library().start_separation(&track, SeparationModel::default(), None).unwrap();
    fail(&t, &job.id);
    t.library().with_db(|db| db.execute("DELETE FROM tracks WHERE id = ?1", [&track.0])).unwrap();
    assert_eq!(t.jobs.retry(&job.id).unwrap_err().code(), ErrorCode::jobTargetGone);
}

#[test]
fn an_import_with_no_link_to_search_asks_for_one_instead_of_retrying() {
    let t = Setup::new();
    let (track, job) = t.importing_track();
    t.library()
        .with_db(|db| {
            db.execute("UPDATE tracks SET source_kind = 'youtube', source_ref = '' WHERE id = ?1", [&track.0])
        })
        .unwrap();
    fail(&t, &job.id);
    assert_eq!(t.jobs.retry(&job.id).unwrap_err().code(), ErrorCode::youtubeLinkNeeded);
}

// Clearing, listing, busy.

#[test]
fn clearing_removes_finished_jobs_but_keeps_a_failure_still_the_latest_word_and_anything_active() {
    let t = Setup::new();
    t.enqueue("ok", "noop", 1000, None);
    t.set_state("ok", "succeeded");
    t.enqueue("cancelled", "noop", 1100, None);
    t.set_state("cancelled", "cancelled");
    t.enqueue("queued", "noop", 1200, None);
    t.enqueue("running", "noop", 1300, None);
    t.set_state("running", "running");
    let (_, import) = t.importing_track();
    fail(&t, &import.id);
    let retried_track = t.ready_track();
    let old = t.library().start_separation(&retried_track, SeparationModel::default(), None).unwrap();
    fail(&t, &old.id);
    t.jobs.retry(&old.id).unwrap();

    assert_eq!(t.library().clear_finished_jobs().unwrap(), 3);
    let left: Vec<_> = t.library().jobs().unwrap().into_iter().map(|j| j.id).collect();
    assert!(left.contains(&import.id) && left.contains(&"queued".into()) && left.contains(&"running".into()));
    assert!(!left.contains(&old.id));
}

#[test]
fn the_list_names_each_job_by_its_track_a_mix_by_its_take_and_says_its_lane() {
    let t = Setup::new();
    let track = t.ready_track();
    let separation = t.library().start_separation(&track, SeparationModel::default(), None).unwrap();
    t.mix(&track);
    let (_, _, second) = t.mix(&track);

    let listed = t.library().list_jobs().unwrap();
    let sep = listed.iter().find(|e| e.job.id == separation.id).unwrap();
    assert_eq!((sep.lane, sep.track.as_ref().unwrap().title.as_str(), &sep.take), (Lane::Heavy, "Yesterday", &None));
    let mix = listed.iter().find(|e| e.job.id == second.id).unwrap();
    assert_eq!(mix.lane, Lane::Light);
    assert_eq!(mix.track.as_ref().unwrap().id, track.0);
    assert_eq!(mix.take.as_ref().unwrap().number, 2);
    // It reads the way the Nuxt API wrote it.
    let json = serde_json::to_value(mix).unwrap();
    assert_eq!(json["type"], "render");
    assert_eq!(json["lane"], "light");
    assert_eq!(json["take"]["number"], 2);
}

#[test]
fn busy_while_anything_is_queued_or_running() {
    let t = Setup::new();
    assert!(!t.library().jobs_busy().unwrap());
    t.enqueue("j1", "noop", 1000, None);
    assert!(t.library().jobs_busy().unwrap());
    t.set_state("j1", "running");
    assert!(t.library().jobs_busy().unwrap());
    t.set_state("j1", "failed");
    assert!(!t.library().jobs_busy().unwrap());
    assert!(t.library().list_jobs().unwrap().len() == 1);
}

#[test]
fn an_unknown_job_type_is_refused_and_an_unknown_id_is_not_found() {
    let t = Setup::new();
    assert_eq!(t.library().enqueue_job(NewJob::default()).unwrap_err().code(), ErrorCode::invalidRequest);
    assert_eq!(t.library().job("nope").unwrap_err().code(), ErrorCode::jobNotFound);
}
