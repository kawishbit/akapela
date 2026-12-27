use std::sync::Arc;

use super::*;
use crate::jobs::Jobs;
use crate::{Adjustments, EffectsTarget, NewTake, Take};

const RATE: u32 = 44_100;

/// Silence with a single loud frame at `at` seconds.
fn click(seconds: f64, at: f64) -> Audio {
    let frames = (seconds * RATE as f64) as usize;
    let mut samples = vec![0.0; frames * 2];
    let frame = (at * RATE as f64) as usize;
    samples[frame * 2..frame * 2 + 2].fill(0.9);
    Audio { samples, sample_rate: RATE, channels: 2 }
}

fn constant(seconds: f64, level: f32) -> Audio {
    Audio { samples: vec![level; (seconds * RATE as f64) as usize * 2], sample_rate: RATE, channels: 2 }
}

/// Where the loudest frame of the left channel is, in seconds.
fn loudest(audio: &Audio) -> f64 {
    let frame = (0..audio.frames()).max_by(|a, b| audio.samples[a * 2].abs().total_cmp(&audio.samples[b * 2].abs()));
    frame.unwrap() as f64 / audio.sample_rate as f64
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

    fn run_jobs(&self) {
        while self.jobs.run_once(None).unwrap() {}
    }

    /// An imported Track whose Backing Track is `backing`.
    fn track(&self, backing: &Audio) -> TrackId {
        let bytes = akapela_dsp::wav::pcm16_bytes(backing).unwrap();
        let track = self.library().start_upload("Song.wav", &bytes).unwrap().track.id;
        self.run_jobs();
        track
    }

    /// A Take of `vocal` sung from `start` seconds at `tempo_percent`.
    fn take(&self, track: &TrackId, vocal: Audio, start: f64, tempo_percent: i32) -> Take {
        let adjustments = Adjustments { tempo_percent, ..Adjustments::default() };
        let take = NewTake {
            audio: vocal,
            start_position_seconds: start,
            adjustments,
            backing_source: BackingSource::Original,
            stem_levels: StemLevels::default(),
        };
        self.library().save_take(track, take).unwrap()
    }

    fn write_stem(&self, track: &TrackId, basename: &str, audio: &Audio) {
        audio_files::store(&self.library().track_dir(track), basename, audio, AudioFormat::Wav).unwrap();
    }
}

fn request(take: &Take, wav: bool) -> MixRequest {
    MixRequest {
        adjustments: take.adjustments,
        backing_source: BackingSource::Original,
        stem_levels: StemLevels::default(),
        latency_nudge_ms: 0,
        vocal_gain: 1.0,
        backing_gain: 1.0,
        wav,
    }
}

fn rendered(fixture: &Fixture, track: &TrackId, take: &Take, mix: &MixWithJob, wav: bool) -> Audio {
    decode::file(fixture.library().mix_file(track, &take.id, &mix.mix.id, wav).unwrap()).unwrap()
}

#[test]
fn a_mix_is_asked_for_with_the_takes_tempo_and_a_queued_render() {
    let fixture = Fixture::new();
    let track = fixture.track(&click(1.0, 0.5));
    let take = fixture.take(&track, constant(0.2, 0.1), 0.0, 90);
    let mut asked = request(&take, true);
    asked.adjustments.pitch_semitones = 3;
    let mix = fixture.library().request_mix(&track, &take.id, &asked).unwrap();
    assert_eq!((mix.mix.tempo_percent, mix.mix.pitch_semitones, mix.mix.wav_requested), (90, 3, true));
    assert_eq!((mix.mix.mp3_path.as_deref(), mix.mix.wav_path.as_deref()), (None, None));
    let job = mix.job.as_ref().unwrap();
    assert_eq!(
        (job.job_type, job.state, job.target_id.as_deref()),
        (JobType::Render, JobState::Queued, Some(mix.mix.id.as_str()))
    );
    assert!(mix.in_progress());
    assert_eq!(fixture.library().mixes_with_jobs(&track, &take.id).unwrap(), vec![mix]);
}

#[test]
fn another_tempo_or_stems_the_track_lacks_are_refused_and_make_no_mix() {
    let fixture = Fixture::new();
    let track = fixture.track(&click(1.0, 0.5));
    let take = fixture.take(&track, constant(0.2, 0.1), 0.0, 90);
    let mut faster = request(&take, false);
    faster.adjustments.tempo_percent = 100;
    let error = fixture.library().request_mix(&track, &take.id, &faster).unwrap_err();
    assert_eq!(error.code(), ErrorCode::tempoLocked);
    let stems = MixRequest { backing_source: BackingSource::Stems, ..request(&take, false) };
    assert_eq!(fixture.library().request_mix(&track, &take.id, &stems).unwrap_err().code(), ErrorCode::noStems);
    assert!(fixture.library().mixes(&take.id).unwrap().is_empty());
}

#[test]
fn the_render_writes_the_mp3_and_the_wav_it_was_asked_for() {
    let fixture = Fixture::new();
    // The song's click at 1.0 s; the Take, sung from 0.5 s at 80%, clicks
    // 0.625 s in (0.5 s of song at 80%), so on the song's own beat: 1.0 / 0.8 s into the Mix.
    let track = fixture.track(&click(1.5, 1.0));
    let take = fixture.take(&track, click(1.0, 0.625), 0.5, 80);
    let mix =
        fixture.library().request_mix(&track, &take.id, &MixRequest { backing_gain: 0.0, ..request(&take, true) });
    let mix = mix.unwrap();
    fixture.run_jobs();

    let done = fixture.library().mix(&take.id, &mix.mix.id).unwrap();
    let id = &mix.mix.id;
    assert_eq!(done.mp3_path, Some(format!("mixes/{id}.mp3")));
    assert_eq!(done.wav_path, Some(format!("mixes/{id}.wav")));
    let job = fixture.library().job(&mix.mix.job_id).unwrap();
    assert_eq!(job.state, JobState::Succeeded, "{:?}", job.error);

    let wav = rendered(&fixture, &track, &take, &mix, true);
    assert_eq!((wav.sample_rate, wav.channels), (RATE, 2));
    assert_eq!(wav.frames(), (1.5 * RATE as f64 / 0.8).round() as usize);
    assert!((loudest(&wav) - 1.25).abs() < 0.002, "vocal at {}", loudest(&wav));
    // The MP3 decodes gaplessly onto the same samples' timing.
    let mp3 = rendered(&fixture, &track, &take, &mix, false);
    assert!((mp3.frames() as i64 - wav.frames() as i64).abs() < 10, "{} vs {}", mp3.frames(), wav.frames());
    assert!((loudest(&mp3) - 1.25).abs() < 0.002, "mp3 vocal at {}", loudest(&mp3));
}

#[test]
fn a_mix_without_a_wav_says_so() {
    let fixture = Fixture::new();
    let track = fixture.track(&click(0.5, 0.25));
    let take = fixture.take(&track, constant(0.1, 0.1), 0.0, 100);
    let mix = fixture.library().request_mix(&track, &take.id, &request(&take, false)).unwrap();
    let not_yet = fixture.library().mix_file(&track, &take.id, &mix.mix.id, false).unwrap_err();
    assert_eq!(not_yet.code(), ErrorCode::mixNotReady);
    fixture.run_jobs();
    assert!(fixture.library().mix_file(&track, &take.id, &mix.mix.id, false).unwrap().exists());
    let no_wav = fixture.library().mix_file(&track, &take.id, &mix.mix.id, true).unwrap_err();
    assert_eq!(no_wav.code(), ErrorCode::mixNotReady);
}

#[test]
fn the_effects_reach_only_the_side_the_target_aims_at() {
    let fixture = Fixture::new();
    let track = fixture.track(&click(1.0, 0.2));
    let take = fixture.take(&track, constant(0.05, 0.0), 0.0, 100);
    let tail = |target| {
        let adjustments = Adjustments { reverb_amount: 80, effects_target: target, ..take.adjustments };
        let mix = fixture.library().request_mix(&track, &take.id, &MixRequest { adjustments, ..request(&take, true) });
        let mix = mix.unwrap();
        fixture.run_jobs();
        let audio = rendered(&fixture, &track, &take, &mix, true);
        // Energy well after the click: only reverb puts any there.
        audio.samples[(0.5 * RATE as f64) as usize * 2..].iter().map(|s| s * s).sum::<f32>()
    };
    assert!(tail(EffectsTarget::Backing) > 1e-3);
    assert!(tail(EffectsTarget::Vocal) < 1e-9);
}

#[test]
fn stems_are_blended_at_their_levels_and_a_single_stem_heard_at_its_own() {
    let fixture = Fixture::new();
    let track = fixture.track(&constant(0.5, 0.0));
    fixture.write_stem(&track, INSTRUMENTAL_BASENAME, &constant(0.5, 0.4));
    fixture.write_stem(&track, VOCALS_BASENAME, &constant(0.5, 0.2));
    let take = fixture.take(&track, constant(0.05, 0.0), 0.0, 100);
    let level = |guide_vocal, instrumental| {
        let asked = MixRequest {
            backing_source: BackingSource::Stems,
            stem_levels: StemLevels { guide_vocal, instrumental },
            ..request(&take, true)
        };
        let mix = fixture.library().request_mix(&track, &take.id, &asked).unwrap();
        fixture.run_jobs();
        let audio = rendered(&fixture, &track, &take, &mix, true);
        audio.samples[audio.samples.len() / 2]
    };
    assert!((level(0.5, 1.0) - 0.5).abs() < 0.01);
    assert!((level(0.0, 0.5) - 0.2).abs() < 0.01);
    assert!((level(1.0, 0.0) - 0.2).abs() < 0.01);
}

#[test]
fn a_mix_against_stems_deleted_since_fails_with_no_stems() {
    let fixture = Fixture::new();
    let track = fixture.track(&constant(0.5, 0.1));
    fixture.write_stem(&track, INSTRUMENTAL_BASENAME, &constant(0.5, 0.4));
    let take = fixture.take(&track, constant(0.1, 0.1), 0.0, 100);
    let asked = MixRequest { backing_source: BackingSource::Stems, ..request(&take, false) };
    let mix = fixture.library().request_mix(&track, &take.id, &asked).unwrap();
    std::fs::remove_file(fixture.library().audio_file(&track, INSTRUMENTAL_BASENAME).unwrap()).unwrap();
    fixture.run_jobs();
    let job = fixture.library().job(&mix.mix.job_id).unwrap();
    assert_eq!((job.state, job.error_code), (JobState::Failed, Some(ErrorCode::noStems)));
}

#[test]
fn a_failed_render_is_retried_on_the_same_mix_and_nothing_else_is() {
    let fixture = Fixture::new();
    let track = fixture.track(&constant(0.5, 0.1));
    fixture.write_stem(&track, INSTRUMENTAL_BASENAME, &constant(0.5, 0.4));
    let take = fixture.take(&track, constant(0.1, 0.1), 0.0, 100);
    let asked = MixRequest { backing_source: BackingSource::Stems, ..request(&take, false) };
    let mix = fixture.library().request_mix(&track, &take.id, &asked).unwrap();
    let not_failed = fixture.library().retry_mix(&track, &take.id, &mix.mix.id).unwrap_err();
    assert_eq!(not_failed.code(), ErrorCode::notRetryable);
    let stem = fixture.library().audio_file(&track, INSTRUMENTAL_BASENAME).unwrap();
    let kept = std::fs::read(&stem).unwrap();
    std::fs::remove_file(&stem).unwrap();
    fixture.run_jobs();

    std::fs::write(&stem, kept).unwrap();
    let retried = fixture.library().retry_mix(&track, &take.id, &mix.mix.id).unwrap();
    assert_eq!(retried.mix.id, mix.mix.id);
    assert_ne!(retried.mix.job_id, mix.mix.job_id);
    fixture.run_jobs();
    let mixes = fixture.library().mixes_with_jobs(&track, &take.id).unwrap();
    assert_eq!(mixes.len(), 1);
    assert!(mixes[0].mix.mp3_path.is_some());
    assert_eq!(mixes[0].job.as_ref().unwrap().state, JobState::Succeeded);
}

#[test]
fn deleting_a_mix_removes_its_files_and_only_from_its_own_take() {
    let fixture = Fixture::new();
    let track = fixture.track(&click(0.5, 0.25));
    let take = fixture.take(&track, constant(0.1, 0.1), 0.0, 100);
    let other = fixture.take(&track, constant(0.1, 0.1), 0.0, 100);
    let mix = fixture.library().request_mix(&track, &take.id, &request(&take, true)).unwrap();
    fixture.run_jobs();
    let files = [false, true].map(|wav| fixture.library().mix_file(&track, &take.id, &mix.mix.id, wav).unwrap());

    let wrong_take = fixture.library().delete_mix(&track, &other.id, &mix.mix.id).unwrap_err();
    assert_eq!(wrong_take.code(), ErrorCode::mixNotFound);
    fixture.library().delete_mix(&track, &take.id, &mix.mix.id).unwrap();
    assert!(files.iter().all(|file| !file.exists()));
    assert!(fixture.library().mixes(&take.id).unwrap().is_empty());
    assert_eq!(fixture.library().delete_mix(&track, &take.id, &mix.mix.id).unwrap_err().code(), ErrorCode::mixNotFound);
}

#[test]
fn cancelling_a_render_deletes_its_mix() {
    let fixture = Fixture::new();
    let track = fixture.track(&click(0.5, 0.25));
    let take = fixture.take(&track, constant(0.1, 0.1), 0.0, 100);
    let mix = fixture.library().request_mix(&track, &take.id, &request(&take, false)).unwrap();
    fixture.jobs.cancel(&mix.mix.job_id).unwrap();
    fixture.run_jobs();
    assert!(fixture.library().mixes(&take.id).unwrap().is_empty());
    assert_eq!(fixture.library().job(&mix.mix.job_id).unwrap().state, JobState::Cancelled);
}
