//! Mixes: asking for one, listing, retrying and deleting them, and the
//! `render` Job that writes their files.
//!
//! A Mix row is inserted with every render parameter fixed (tempo copied
//! from the Take, never from the request) and a queued `render` Job, on the
//! light Lane. The Job renders through `akapela_dsp::render_mix`, the block
//! the Review screen's engines play, then writes the MP3 always and the WAV
//! when it was asked for. `mp3_path` and `wav_path` stay `None` until then.

use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension, params};

use super::{INSTRUMENTAL_BASENAME, Library, VOCALS_BASENAME, database, new_id, now_ms};
use crate::jobs::{JobContext, NewJob, target_gone};
use crate::{
    Audio, AudioFormat, BackingPlan, BackingSource, Error, ErrorCode, JobState, JobType, MIX_TEMPO_LOCKED_MESSAGE, Mix,
    MixRequest, MixWithJob, NO_STEMS_MESSAGE, Result, StemLevels, TakeId, TrackAudioFile, TrackId, audio_files, decode,
};

/// Where a Track's Mixes are written, under its directory.
pub const MIXES_DIRNAME: &str = "mixes";

const PROGRESS_STARTED: f64 = 10.0;
const PROGRESS_RENDERED: f64 = 70.0;
const PROGRESS_ENCODED: f64 = 90.0;

fn mix_not_found() -> Error {
    Error::new(ErrorCode::mixNotFound, "Mix not found")
}

impl Library {
    /// Whether the Track has Stems to sing over: its Instrumental Stem is on disk.
    pub fn has_stems(&self, id: &TrackId) -> bool {
        self.audio_file(id, INSTRUMENTAL_BASENAME).is_some()
    }

    /// One Mix of a Take; a Mix of another Take is not found.
    pub fn mix(&self, take_id: &TakeId, mix_id: &str) -> Result<Mix> {
        self.with_db(|db| {
            db.query_row(
                &format!("SELECT {} FROM mixes WHERE take_id = ?1 AND id = ?2", super::MIX_COLUMNS),
                params![take_id.0, mix_id],
                super::mix_from_row,
            )
            .optional()
        })
        .map_err(database)?
        .ok_or_else(mix_not_found)
    }

    fn with_job(&self, mix: Mix) -> MixWithJob {
        let job = self.job(&mix.job_id).ok();
        MixWithJob { mix, job }
    }

    /// Every Mix of a Take, newest first, each with its render Job.
    pub fn mixes_with_jobs(&self, track_id: &TrackId, take_id: &TakeId) -> Result<Vec<MixWithJob>> {
        self.take(track_id, take_id)?;
        Ok(self.mixes(take_id)?.into_iter().map(|mix| self.with_job(mix)).collect())
    }

    /// Asks for a Mix: its row, with the Take's own tempo, and a queued
    /// render Job. A request naming another tempo is refused as
    /// `tempoLocked`, and Stems on a Track without them as `noStems`.
    pub fn request_mix(&self, track_id: &TrackId, take_id: &TakeId, request: &MixRequest) -> Result<MixWithJob> {
        let take = self.take(track_id, take_id)?;
        if request.adjustments.tempo_percent != take.adjustments.tempo_percent {
            return Err(Error::new(ErrorCode::tempoLocked, MIX_TEMPO_LOCKED_MESSAGE));
        }
        if request.backing_source == BackingSource::Stems && !self.has_stems(track_id) {
            return Err(Error::new(ErrorCode::noStems, NO_STEMS_MESSAGE));
        }
        let id = new_id();
        let job = self.enqueue_job(NewJob::new(JobType::Render, Some(id.clone())))?;
        let now = now_ms();
        let adjustments = request.adjustments;
        let mix = Mix {
            id,
            take_id: take.id,
            mp3_path: None,
            wav_path: None,
            wav_requested: request.wav,
            pitch_semitones: adjustments.pitch_semitones,
            // Locked to the Take it was sung to.
            tempo_percent: take.adjustments.tempo_percent,
            linked: adjustments.linked,
            reverb_amount: adjustments.reverb_amount,
            lowpass_hz: adjustments.lowpass_hz,
            effects_target: adjustments.effects_target,
            backing_source: request.backing_source,
            stem_levels: request.stem_levels,
            latency_nudge_ms: request.latency_nudge_ms,
            vocal_gain: request.vocal_gain,
            backing_gain: request.backing_gain,
            job_id: job.id.clone(),
            created_at: now,
            updated_at: now,
        };
        let stem_levels = serde_json::to_string(&mix.stem_levels)?;
        self.with_db(|db| {
            db.execute(
                &format!(
                    "INSERT INTO mixes ({}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
                    super::MIX_COLUMNS
                ),
                params![
                    mix.id,
                    mix.take_id.0,
                    mix.mp3_path,
                    mix.wav_path,
                    mix.wav_requested,
                    mix.pitch_semitones,
                    mix.tempo_percent,
                    mix.linked,
                    mix.reverb_amount,
                    mix.lowpass_hz,
                    mix.effects_target.as_str(),
                    mix.backing_source.as_str(),
                    stem_levels,
                    mix.latency_nudge_ms,
                    mix.vocal_gain,
                    mix.backing_gain,
                    mix.job_id,
                    mix.created_at,
                    mix.updated_at,
                ],
            )
        })
        .map_err(database)?;
        Ok(MixWithJob { mix, job: Some(job) })
    }

    /// Renders a Mix whose render failed again, on the same row.
    pub fn retry_mix(&self, track_id: &TrackId, take_id: &TakeId, mix_id: &str) -> Result<MixWithJob> {
        self.take(track_id, take_id)?;
        let mix = self.mix(take_id, mix_id)?;
        if self.job(&mix.job_id).ok().map(|job| job.state) != Some(JobState::Failed) {
            return Err(Error::new(ErrorCode::notRetryable, "Only a failed render can be retried"));
        }
        self.retry_job(&mix.job_id)?;
        Ok(self.with_job(self.mix(take_id, mix_id)?))
    }

    /// Deletes a Mix: its row, and its MP3 and WAV once rendered.
    pub fn delete_mix(&self, track_id: &TrackId, take_id: &TakeId, mix_id: &str) -> Result<()> {
        self.take(track_id, take_id)?;
        let removed: Option<(Option<String>, Option<String>)> = self
            .with_db(|db| {
                db.query_row(
                    "DELETE FROM mixes WHERE take_id = ?1 AND id = ?2 RETURNING mp3_path, wav_path",
                    params![take_id.0, mix_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
            })
            .map_err(database)?;
        let (mp3, wav) = removed.ok_or_else(mix_not_found)?;
        let dir = self.track_dir(track_id);
        for file in [mp3, wav].into_iter().flatten() {
            remove_if_there(&dir.join(file))?;
        }
        Ok(())
    }

    /// A rendered Mix's MP3, or its WAV. Not ready until rendered, and a WAV
    /// that was never asked for is never ready.
    pub fn mix_file(&self, track_id: &TrackId, take_id: &TakeId, mix_id: &str, wav: bool) -> Result<PathBuf> {
        self.take(track_id, take_id)?;
        let mix = self.mix(take_id, mix_id)?;
        let path = if wav { mix.wav_path } else { mix.mp3_path };
        let not_ready = if wav { "This Mix has no WAV file" } else { "This Mix has not finished rendering" };
        let path = path.ok_or_else(|| Error::new(ErrorCode::mixNotReady, not_ready))?;
        Ok(self.track_dir(track_id).join(path))
    }

    /// The Mix a render Job targets, with the Track and Take it belongs to.
    fn mix_to_render(&self, mix_id: &str) -> Result<(Mix, TrackId, i64, String)> {
        let found: Option<(String, String, i64, String)> = self
            .with_db(|db| {
                db.query_row(
                    "SELECT t.id, t.track_id, t.start_position_ms, t.file_path FROM mixes m
                     JOIN takes t ON t.id = m.take_id WHERE m.id = ?1",
                    [mix_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .optional()
            })
            .map_err(database)?;
        let (take, track, start_ms, take_file) = found.ok_or_else(target_gone)?;
        Ok((self.mix(&TakeId(take), mix_id)?, TrackId(track), start_ms, take_file))
    }

    fn mix_exists(&self, mix_id: &str) -> Result<bool> {
        self.with_db(|db| db.query_row("SELECT EXISTS (SELECT 1 FROM mixes WHERE id = ?1)", [mix_id], |row| row.get(0)))
            .map_err(database)
    }
}

fn remove_if_there(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

fn missing(file: TrackAudioFile) -> Error {
    let (name, code) = match file {
        TrackAudioFile::Original => ("original audio", ErrorCode::fileNotFound),
        TrackAudioFile::Instrumental => ("Instrumental Stem", ErrorCode::noStems),
        TrackAudioFile::Vocals => ("Vocals Stem", ErrorCode::noStems),
    };
    Error::new(code, format!("This Mix was requested against the {name}, which is no longer on disk."))
}

/// One of the Track's stored audio files, decoded. Stems can be deleted
/// after a Mix named them, so a missing one fails loudly rather than falling
/// back to the original.
fn track_audio(library: &Library, id: &TrackId, file: TrackAudioFile) -> Result<Audio> {
    let basename = match file {
        TrackAudioFile::Original => super::BACKING_BASENAME,
        TrackAudioFile::Instrumental => INSTRUMENTAL_BASENAME,
        TrackAudioFile::Vocals => VOCALS_BASENAME,
    };
    let path = library.audio_file(id, basename).ok_or_else(|| missing(file))?;
    decode::file(path)
}

/// The two Stems summed at their levels, the length of the longer. Not
/// normalised: both at 1 is the plain sum the Separation split the song into.
pub(crate) fn blend(vocals: &Audio, instrumental: &Audio, levels: StemLevels) -> Audio {
    let (vocals, instrumental) = (vocals.clone().to_stereo(), instrumental.clone().to_stereo());
    let length = vocals.samples.len().max(instrumental.samples.len());
    let (guide, inst) = (levels.guide_vocal as f32, levels.instrumental as f32);
    let samples = (0..length)
        .map(|i| {
            vocals.samples.get(i).copied().unwrap_or(0.0) * guide
                + instrumental.samples.get(i).copied().unwrap_or(0.0) * inst
        })
        .collect();
    Audio { samples, sample_rate: instrumental.sample_rate, channels: 2 }
}

/// The Backing Track a Mix is rendered over, and the level it is heard at.
/// A Mix reproduces its own Backing Source and Stem Levels, whatever the
/// Track has been switched to since.
fn mix_backing(library: &Library, id: &TrackId, mix: &Mix) -> Result<(Audio, f64)> {
    let plan = BackingPlan::new(mix.backing_source, mix.stem_levels);
    let audio = match plan {
        BackingPlan::File { file, .. } => track_audio(library, id, file)?,
        BackingPlan::Blend(levels) => {
            let vocals = track_audio(library, id, TrackAudioFile::Vocals)?;
            let instrumental = track_audio(library, id, TrackAudioFile::Instrumental)?;
            blend(&vocals, &instrumental, levels)
        }
    };
    let audio = audio
        .to_backing_layout()
        .map_err(|why| Error::new(ErrorCode::audioUndecodable, format!("could not resample the audio: {why}")))?;
    Ok((audio, plan.level()))
}

/// The `render` Job: a Take into a Mix. A cancel leaves the row to the
/// cancel, which deletes it; a Mix deleted while it rendered keeps nothing
/// that was written for it.
pub(crate) fn run_render(ctx: &JobContext) -> Result<()> {
    let library = ctx.library;
    let mix_id = ctx.job.target_id.clone().ok_or_else(target_gone)?;
    let (mix, track_id, start_ms, take_file) = library.mix_to_render(&mix_id)?;
    ctx.progress(PROGRESS_STARTED)?;

    let (backing, level) = mix_backing(library, &track_id, &mix)?;
    let dir = library.track_dir(&track_id);
    let vocal = akapela_dsp::Vocal {
        audio: decode::file(dir.join(&take_file))?,
        start_seconds: start_ms as f64 / 1000.0,
        tempo: mix.adjustments().tempo_rate(),
    };
    let span = PROGRESS_RENDERED - PROGRESS_STARTED;
    let rendered = akapela_dsp::render_mix(backing, vocal, mix.render_settings(level), |done| {
        let _ = ctx.progress(PROGRESS_STARTED + done * span);
        !ctx.cancelled()
    })
    .map_err(|why| Error::unexpected(format!("could not render the Mix: {why}")))?;
    let Some(rendered) = rendered else { return Ok(()) };
    if ctx.cancelled() {
        return Ok(());
    }
    ctx.progress(PROGRESS_RENDERED)?;

    let mixes = dir.join(MIXES_DIRNAME);
    std::fs::create_dir_all(&mixes)?;
    let mp3 = format!("{MIXES_DIRNAME}/{mix_id}.mp3");
    let wav = mix.wav_requested.then(|| format!("{MIXES_DIRNAME}/{mix_id}.wav"));
    let mut written = Vec::new();
    let outcome = (|| -> Result<()> {
        for (path, format) in [(Some(&mp3), AudioFormat::Mp3), (wav.as_ref(), AudioFormat::Wav)] {
            let Some(path) = path else { continue };
            if ctx.cancelled() {
                return Ok(());
            }
            let bytes = audio_files::encode(&rendered, format)?;
            let target = dir.join(path);
            let part = target.with_extension(format!("part.{}", format.as_str()));
            std::fs::write(&part, bytes).inspect_err(|_| {
                let _ = std::fs::remove_file(&part);
            })?;
            std::fs::rename(&part, &target)?;
            written.push(target);
            ctx.progress(PROGRESS_ENCODED)?;
        }
        Ok(())
    })();

    // Cancelled, or deleted while it rendered: what was written is an orphan.
    let gone = !library.mix_exists(&mix_id)?;
    if outcome.is_err() || ctx.cancelled() || gone {
        for path in &written {
            let _ = std::fs::remove_file(path);
        }
        outcome?;
        return if gone && !ctx.cancelled() { Err(target_gone()) } else { Ok(()) };
    }
    library
        .with_db(|db| {
            db.execute(
                "UPDATE mixes SET mp3_path = ?1, wav_path = ?2, updated_at = ?3 WHERE id = ?4",
                params![mp3, wav, now_ms(), mix_id],
            )
        })
        .map_err(database)?;
    Ok(())
}

#[cfg(test)]
mod tests;
