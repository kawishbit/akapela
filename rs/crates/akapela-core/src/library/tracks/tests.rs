use std::sync::Arc;

use super::*;
use crate::jobs::Jobs;

fn tone(seconds: f32, rate: u32, channels: usize) -> Audio {
    let frames = (seconds * rate as f32) as usize;
    let samples = (0..frames)
        .flat_map(|i| {
            let s = (i as f32 / rate as f32 * 440.0 * std::f32::consts::TAU).sin() * 0.5;
            std::iter::repeat_n(s, channels)
        })
        .collect();
    Audio { samples, sample_rate: rate, channels }
}

fn wav_bytes(audio: &Audio) -> Vec<u8> {
    akapela_dsp::wav::pcm16_bytes(audio).unwrap()
}

struct Fixture {
    _dir: tempfile::TempDir,
    jobs: Arc<Jobs>,
}

impl Fixture {
    fn new() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let library = Arc::new(Library::open(dir.path()).unwrap());
        Fixture { _dir: dir, jobs: Arc::new(Jobs::new(library)) }
    }

    fn library(&self) -> &Library {
        self.jobs.library()
    }

    fn set_audio_format(&self, format: AudioFormat) {
        self.library()
            .with_db(|db| {
                db.execute(
                    "INSERT INTO settings (id, updated_at, audio_format) VALUES (1, 0, ?1)
                     ON CONFLICT (id) DO UPDATE SET audio_format = excluded.audio_format",
                    [format.as_str()],
                )
            })
            .unwrap();
    }

    /// Runs every queued Job to the end.
    fn run_jobs(&self) {
        while self.jobs.run_once(None).unwrap() {}
    }

    fn uploaded(&self, name: &str) -> TrackWithJob {
        self.library().start_upload(name, &wav_bytes(&tone(1.5, 48_000, 1))).unwrap()
    }
}

#[test]
fn an_upload_waits_as_an_importing_track_with_a_placeholder_and_its_import_job() {
    let fixture = Fixture::new();
    let track = fixture.uploaded("My Song.wav");

    assert_eq!(track.track.title, "My Song");
    assert_eq!(track.track.source_ref, "My Song.wav");
    assert_eq!(track.track.source_kind, SourceKind::Upload);
    assert_eq!(track.track.import_state, ImportState::Importing);
    assert_eq!(track.track.duration_ms, None);
    assert_eq!(track.track.cover_path.as_deref(), Some("cover.svg"));
    let job = track.job.unwrap();
    assert_eq!((job.job_type, job.state), (JobType::Import, JobState::Queued));
    let dir = fixture.library().track_dir(&track.track.id);
    assert!(dir.join("original.wav").exists());
    assert!(std::fs::read_to_string(dir.join("cover.svg")).unwrap().contains(">M</text>"));
}

#[test]
fn the_import_writes_a_44_1_khz_stereo_backing_track_in_the_singers_audio_format() {
    let fixture = Fixture::new();
    fixture.set_audio_format(AudioFormat::Flac);
    let id = fixture.uploaded("My Song.wav").track.id;

    fixture.run_jobs();

    let track = fixture.library().track_with_job(&id).unwrap();
    assert_eq!(track.track.import_state, ImportState::Ready);
    assert_eq!(track.track.duration_ms, Some(1500));
    assert_eq!(track.job.unwrap().state, JobState::Succeeded);
    let backing = fixture.library().audio_file(&id, BACKING_BASENAME).unwrap();
    assert_eq!(backing.file_name().unwrap(), "backing.flac");
    let audio = fixture.library().backing(&id).unwrap();
    assert_eq!((audio.sample_rate, audio.channels), (44_100, 2));
    assert!((audio.frames() as i64 - 66_150).abs() <= 1);
}

#[test]
fn an_upload_in_a_type_akapela_does_not_import_is_refused_and_leaves_nothing() {
    let fixture = Fixture::new();
    let refused = fixture.library().start_upload("notes.txt", b"not audio").unwrap_err();
    assert_eq!(refused.code(), ErrorCode::unsupportedUpload);
    assert!(fixture.library().tracks().unwrap().is_empty());
    let tracks = fixture.library().dir().join("tracks");
    assert!(!tracks.exists() || std::fs::read_dir(tracks).unwrap().count() == 0);
}

#[test]
fn a_file_that_will_not_decode_fails_its_track_with_the_reason() {
    let fixture = Fixture::new();
    let id = fixture.library().start_upload("fake.mp3", b"not audio at all").unwrap().track.id;

    fixture.run_jobs();

    let track = fixture.library().track_with_job(&id).unwrap();
    assert_eq!(track.track.import_state, ImportState::Failed);
    let job = track.job.unwrap();
    assert_eq!((job.state, job.error_code), (JobState::Failed, Some(ErrorCode::audioUndecodable)));
}

#[test]
fn the_library_lists_each_track_with_its_latest_import_and_separation() {
    let fixture = Fixture::new();
    let first = fixture.uploaded("Yesterday.wav").track.id;
    fixture.run_jobs();
    let second = fixture.uploaded("Hello.wav").track.id;
    let separation = fixture.library().start_separation(&first, Default::default(), None).unwrap();

    let listed = fixture.library().tracks_with_jobs("").unwrap();
    assert_eq!(listed.iter().map(|t| t.track.id.clone()).collect::<Vec<_>>(), [second.clone(), first.clone()]);
    assert_eq!(listed[0].job.as_ref().unwrap().state, JobState::Queued);
    assert_eq!(listed[1].job.as_ref().unwrap().state, JobState::Succeeded);
    assert_eq!(listed[1].separation_job_id.as_deref(), Some(separation.id.as_str()));
    assert_eq!(listed[0].separation_job_id, None);

    let found = fixture.library().tracks_with_jobs("yest").unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].track.id, first);
}

#[test]
fn renaming_marks_what_changed_as_the_singers_and_redraws_the_placeholder() {
    let fixture = Fixture::new();
    let id = fixture.uploaded("yesterday.wav").track.id;
    let details = TrackDetails { title: "Hey Jude".into(), artist: None };

    let renamed = fixture.library().save_track_details(&id, &details).unwrap().track;

    assert_eq!((renamed.title.as_str(), renamed.artist.as_deref()), ("Hey Jude", None));
    assert!(renamed.title_edited);
    assert!(!renamed.artist_edited);
    let cover = std::fs::read_to_string(fixture.library().track_dir(&id).join("cover.svg")).unwrap();
    assert!(cover.contains(">H</text>"));
}

fn png() -> Vec<u8> {
    [&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A][..], &[0; 16]].concat()
}

#[test]
fn cover_art_waits_until_the_track_has_imported() {
    let fixture = Fixture::new();
    let id = fixture.uploaded("Song.wav").track.id;
    let refused = fixture.library().replace_cover_with_upload(&id, &png()).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::coverWhileImporting);
}

#[test]
fn uploaded_cover_art_replaces_the_placeholder_and_stays_the_singers() {
    let fixture = Fixture::new();
    let id = fixture.uploaded("Song.wav").track.id;
    fixture.run_jobs();

    let track = fixture.library().replace_cover_with_upload(&id, &png()).unwrap().track;

    assert_eq!(track.cover_path.as_deref(), Some("cover.png"));
    assert!(track.cover_edited);
    let dir = fixture.library().track_dir(&id);
    assert!(!dir.join("cover.svg").exists());
    assert_eq!(fixture.library().cover_file(&id).unwrap(), dir.join("cover.png"));
    // A rename no longer draws over it.
    fixture.library().save_track_details(&id, &TrackDetails { title: "Other".into(), artist: None }).unwrap();
    assert_eq!(std::fs::read(dir.join("cover.png")).unwrap(), png());
}

#[test]
fn cover_art_that_is_not_an_image_or_is_too_large_is_refused() {
    let fixture = Fixture::new();
    let id = fixture.uploaded("Song.wav").track.id;
    fixture.run_jobs();
    let unsupported = fixture.library().replace_cover_with_upload(&id, b"<svg></svg>").unwrap_err();
    assert_eq!(unsupported.code(), ErrorCode::unsupportedCover);
    let huge = [png(), vec![0; crate::cover::MAX_COVER_BYTES]].concat();
    let too_large = fixture.library().replace_cover_with_upload(&id, &huge).unwrap_err();
    assert_eq!(too_large.code(), ErrorCode::coverTooLarge);
    assert_eq!(too_large.failure.params.get("megabytes"), Some(&serde_json::json!(8)));
}

#[test]
fn only_a_failed_import_is_retried_and_the_retry_imports_again() {
    let fixture = Fixture::new();
    let id = fixture.uploaded("Song.wav").track.id;
    assert_eq!(fixture.library().retry_import(&id, None).unwrap_err().code(), ErrorCode::notRetryable);

    fixture.library().with_db(|db| db.execute("UPDATE jobs SET state = 'failed'", [])).unwrap();
    fixture
        .library()
        .with_db(|db| db.execute("UPDATE tracks SET import_state = 'failed' WHERE id = ?1", [&id.0]))
        .unwrap();
    let retried = fixture.library().retry_import(&id, None).unwrap();
    assert_eq!(retried.track.import_state, ImportState::Importing);
    assert_eq!(retried.job.as_ref().unwrap().state, JobState::Queued);

    fixture.run_jobs();
    assert_eq!(fixture.library().track(&id).unwrap().import_state, ImportState::Ready);
}

#[test]
fn a_playlist_track_that_found_nothing_is_retried_from_a_pasted_link() {
    let fixture = Fixture::new();
    let id = fixture.uploaded("Song.wav").track.id;
    fixture
        .library()
        .with_db(|db| {
            db.execute(
                "UPDATE tracks SET import_state = 'failed', source_kind = 'youtube', source_ref = '' WHERE id = ?1",
                [&id.0],
            )
        })
        .unwrap();
    let library = fixture.library();
    assert_eq!(library.retry_import(&id, None).unwrap_err().code(), ErrorCode::youtubeLinkNeeded);
    assert_eq!(library.retry_import(&id, Some("not a link")).unwrap_err().code(), ErrorCode::invalidYoutubeUrl);

    let retried = library.retry_import(&id, Some("https://youtu.be/dQw4w9WgXcQ")).unwrap();
    assert_eq!(retried.track.source_ref, "https://www.youtube.com/watch?v=dQw4w9WgXcQ");
    assert_eq!(retried.track.import_state, ImportState::Importing);
}
