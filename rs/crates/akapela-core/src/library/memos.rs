//! Memos in the Library: each in `memos/<id>/`, its dry recording as
//! `memo.wav` and its latest export as `export.<format>`; Memo Presets
//! beside the Track Presets, never mixed with them.

use std::path::PathBuf;

use rusqlite::{OptionalExtension, Row, params};

use super::presets::fold_name;
use super::{JOB_COLUMNS, Library, database, job_from_row, new_id, now_ms};
use crate::jobs::{JobContext, NewJob, target_gone};
use crate::{
    Audio, AudioFormat, BUILT_IN_MEMO_PRESET_UNDELETABLE_MESSAGE, DUPLICATE_MEMO_PRESET_NAME_MESSAGE, Error, ErrorCode,
    JobType, MEMO_NOT_EXPORTED_MESSAGE, Memo, MemoMeta, MemoPreset, MemoPresetCreate, MemoSound, MemoUpdate,
    MemoWithJob, Result, audio_files, decode, memo_matches,
};

pub const MEMOS_DIRNAME: &str = "memos";
const RECORDING_FILE: &str = "memo.wav";
const EXPORT_BASENAME: &str = "export";

const MEMO_COLUMNS: &str = "id, name, note, duration_ms, trim_start_ms, trim_end_ms, sound, export_format, exported_at, \
    created_at, updated_at";

fn memo_not_found() -> Error {
    Error::new(ErrorCode::memoNotFound, "Memo not found")
}

fn sound_from(text: String) -> rusqlite::Result<MemoSound> {
    serde_json::from_str(&text)
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e)))
}

fn memo_from_row(row: &Row) -> rusqlite::Result<Memo> {
    Ok(Memo {
        id: row.get(0)?,
        name: row.get(1)?,
        note: row.get(2)?,
        duration_ms: row.get(3)?,
        trim_start_ms: row.get(4)?,
        trim_end_ms: row.get(5)?,
        sound: sound_from(row.get(6)?)?,
        export_format: row.get::<_, Option<String>>(7)?.as_deref().and_then(AudioFormat::parse),
        exported_at: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

fn preset_from_row(row: &Row) -> rusqlite::Result<MemoPreset> {
    Ok(MemoPreset {
        id: row.get(0)?,
        name: row.get(1)?,
        sound: sound_from(row.get(2)?)?,
        built_in: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
    })
}

/// A recording as a Memo keeps it: mono, at a rate the stretch can play. A
/// microphone at an unusual rate is brought to the stored masters' layout.
fn as_recorded(audio: &Audio) -> Result<Audio> {
    let mono = if audio.channels <= 1 {
        audio.clone()
    } else {
        let channels = audio.channels;
        let samples = audio.samples.chunks_exact(channels).map(|f| f.iter().sum::<f32>() / channels as f32).collect();
        Audio { samples, sample_rate: audio.sample_rate, channels: 1 }
    };
    if (32_000..=192_000).contains(&mono.sample_rate) {
        return Ok(mono);
    }
    let layout = mono.to_backing_layout().map_err(Error::unexpected)?;
    let samples = layout.samples.chunks_exact(layout.channels).map(|f| f[0]).collect();
    Ok(Audio { samples, sample_rate: layout.sample_rate, channels: 1 })
}

impl Library {
    pub fn memo_dir(&self, id: &str) -> PathBuf {
        self.dir.join(MEMOS_DIRNAME).join(id)
    }

    /// The dry recording.
    pub fn memo_audio_path(&self, id: &str) -> Result<PathBuf> {
        self.memo(id)?;
        Ok(self.memo_dir(id).join(RECORDING_FILE))
    }

    pub fn memo_audio(&self, id: &str) -> Result<Audio> {
        decode::file(self.memo_audio_path(id)?)
    }

    pub fn memo(&self, id: &str) -> Result<Memo> {
        self.with_db(|db| {
            db.query_row(&format!("SELECT {MEMO_COLUMNS} FROM memos WHERE id = ?1"), [id], memo_from_row).optional()
        })
        .map_err(database)?
        .ok_or_else(memo_not_found)
    }

    fn latest_export_job(&self, id: &str) -> Result<Option<crate::Job>> {
        self.with_db(|db| {
            db.query_row(
                &format!(
                    "SELECT {JOB_COLUMNS} FROM jobs WHERE target_id = ?1 AND type = 'exportMemo'
                     ORDER BY created_at DESC, rowid DESC LIMIT 1"
                ),
                [id],
                job_from_row,
            )
            .optional()
        })
        .map_err(database)
    }

    pub fn memo_with_job(&self, id: &str) -> Result<MemoWithJob> {
        let memo = self.memo(id)?;
        Ok(MemoWithJob { job: self.latest_export_job(id)?, memo })
    }

    /// Every Memo whose name or note holds `query`, newest first.
    pub fn memos(&self, query: &str) -> Result<Vec<MemoWithJob>> {
        let memos = self.query(
            &format!("SELECT {MEMO_COLUMNS} FROM memos ORDER BY created_at DESC, rowid DESC"),
            [],
            memo_from_row,
        )?;
        memos
            .into_iter()
            .filter(|memo| memo_matches(memo, query))
            .map(|memo| Ok(MemoWithJob { job: self.latest_export_job(&memo.id)?, memo }))
            .collect()
    }

    /// Keeps a recording as a new Memo, dry.
    pub fn create_memo(&self, meta: &MemoMeta, audio: &Audio) -> Result<MemoWithJob> {
        let audio = as_recorded(audio)?;
        if audio.frames() == 0 {
            return Err(Error::invalid("A Memo needs some audio."));
        }
        let id = new_id();
        let dir = self.memo_dir(&id);
        std::fs::create_dir_all(&dir)?;
        let written = akapela_dsp::wav::write(dir.join(RECORDING_FILE), &audio)
            .map_err(|e| Error::unexpected(format!("WAV: {e}")));
        if let Err(error) = written {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(error);
        }
        let now = now_ms();
        let duration_ms = (audio.seconds() * 1000.0).round() as i64;
        let inserted = self.with_db(|db| {
            db.execute(
                "INSERT INTO memos (id, name, note, duration_ms, audio_path, trim_start_ms, trim_end_ms, sound,
                                    created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 0, NULL, ?6, ?7, ?7)",
                params![
                    id,
                    meta.name,
                    meta.note,
                    duration_ms,
                    RECORDING_FILE,
                    serde_json::to_string(&meta.sound)?,
                    now
                ],
            )
            .map_err(database)
        });
        if let Err(error) = inserted {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(error);
        }
        self.memo_with_job(&id)
    }

    /// A Memo uploaded as a file of any format the Library reads.
    pub fn create_memo_from_bytes(&self, meta: &MemoMeta, bytes: Vec<u8>) -> Result<MemoWithJob> {
        let audio = decode::bytes(bytes)?;
        self.create_memo(meta, &audio)
    }

    /// Changes any of a Memo's name, note, trim and Memo Sound. A trim is
    /// two marks inside the recording, the start before the end.
    pub fn update_memo(&self, id: &str, update: &MemoUpdate) -> Result<MemoWithJob> {
        let mut memo = self.memo(id)?;
        if let Some(name) = &update.name {
            memo.name = name.clone();
        }
        if let Some(note) = &update.note {
            memo.note = note.clone();
        }
        if let Some(start) = update.trim_start_ms {
            memo.trim_start_ms = start;
        }
        if let Some(end) = update.trim_end_ms {
            memo.trim_end_ms = end;
        }
        if let Some(sound) = update.sound {
            memo.sound = sound;
        }
        let end = memo.trim_end_ms.unwrap_or(memo.duration_ms);
        if memo.trim_start_ms >= end || end > memo.duration_ms {
            return Err(Error::invalid(crate::INVALID_MEMO_UPDATE_MESSAGE));
        }
        // The end at the end of the recording is no mark at all.
        let trim_end = memo.trim_end_ms.filter(|end| *end < memo.duration_ms);
        let sound = serde_json::to_string(&memo.sound)?;
        self.with_db(|db| {
            db.execute(
                "UPDATE memos SET name = ?1, note = ?2, trim_start_ms = ?3, trim_end_ms = ?4, sound = ?5, updated_at = ?6
                 WHERE id = ?7",
                params![memo.name, memo.note, memo.trim_start_ms, trim_end, sound, now_ms(), id],
            )
        })
        .map_err(database)?;
        self.memo_with_job(id)
    }

    /// Deletes a Memo and its files. An export still waiting finds it gone.
    pub fn delete_memo(&self, id: &str) -> Result<()> {
        let removed = self.with_db(|db| db.execute("DELETE FROM memos WHERE id = ?1", [id])).map_err(database)?;
        if removed == 0 {
            return Err(memo_not_found());
        }
        let _ = std::fs::remove_dir_all(self.memo_dir(id));
        Ok(())
    }

    /// Asks for an export in `format`, or the singer's Audio Format. The
    /// export before it goes, so what downloads is never an older Memo Sound.
    pub fn request_memo_export(&self, id: &str, format: Option<AudioFormat>) -> Result<MemoWithJob> {
        self.memo(id)?;
        let format = match format {
            Some(format) => format,
            None => self.settings()?.audio_format,
        };
        for any in AudioFormat::ALL {
            let _ = std::fs::remove_file(self.memo_dir(id).join(audio_files::audio_file_name(EXPORT_BASENAME, *any)));
        }
        self.with_db(|db| {
            db.execute(
                "UPDATE memos SET export_format = ?1, exported_at = NULL, updated_at = ?2 WHERE id = ?3",
                params![format.as_str(), now_ms(), id],
            )
        })
        .map_err(database)?;
        self.enqueue_job(NewJob::new(JobType::ExportMemo, Some(id.to_owned())))?;
        self.memo_with_job(id)
    }

    /// The latest export's file, and the name it downloads as.
    pub fn memo_export(&self, id: &str) -> Result<(PathBuf, String)> {
        let memo = self.memo(id)?;
        let not_yet = || Error::new(ErrorCode::memoNotExported, MEMO_NOT_EXPORTED_MESSAGE);
        let format = memo.export_format.filter(|_| memo.exported_at.is_some()).ok_or_else(not_yet)?;
        let path = self.memo_dir(id).join(audio_files::audio_file_name(EXPORT_BASENAME, format));
        if !path.is_file() {
            return Err(not_yet());
        }
        Ok((path, crate::memo_export_file_name(&memo.name, format)))
    }

    /// The built-in Memo Presets in the order they shipped, then the singer's own, newest first.
    pub fn memo_presets(&self) -> Result<Vec<MemoPreset>> {
        self.query(
            "SELECT id, name, sound, built_in, created_at, updated_at FROM memo_presets
             ORDER BY built_in DESC, CASE WHEN built_in THEN updated_at END, created_at DESC, rowid DESC",
            [],
            preset_from_row,
        )
    }

    /// Saves a Memo Sound under a name no other Memo Preset has.
    pub fn create_memo_preset(&self, input: &MemoPresetCreate) -> Result<MemoPreset> {
        let needle = fold_name(&input.name);
        if self.memo_presets()?.iter().any(|preset| fold_name(&preset.name) == needle) {
            return Err(Error::new(ErrorCode::memoPresetNameTaken, DUPLICATE_MEMO_PRESET_NAME_MESSAGE));
        }
        let now = now_ms();
        let preset = MemoPreset {
            id: new_id(),
            name: input.name.clone(),
            sound: input.sound,
            built_in: false,
            created_at: now,
            updated_at: now,
        };
        self.with_db(|db| {
            db.execute(
                "INSERT INTO memo_presets (id, name, sound, built_in, created_at, updated_at) VALUES (?1, ?2, ?3, 0, ?4, ?4)",
                params![preset.id, preset.name, serde_json::to_string(&preset.sound)?, now],
            )
            .map_err(database)
        })?;
        Ok(preset)
    }

    /// Deletes one of the singer's Memo Presets; a built-in stays.
    pub fn delete_memo_preset(&self, id: &str) -> Result<()> {
        let preset = self
            .memo_presets()?
            .into_iter()
            .find(|preset| preset.id == id)
            .ok_or_else(|| Error::new(ErrorCode::memoPresetNotFound, "Memo Preset not found"))?;
        if preset.built_in {
            return Err(Error::new(ErrorCode::memoPresetBuiltIn, BUILT_IN_MEMO_PRESET_UNDELETABLE_MESSAGE));
        }
        self.with_db(|db| db.execute("DELETE FROM memo_presets WHERE id = ?1", [id])).map_err(database)?;
        Ok(())
    }

    fn mark_exported(&self, id: &str) -> Result<()> {
        self.with_db(|db| db.execute("UPDATE memos SET exported_at = ?1 WHERE id = ?2", params![now_ms(), id]))
            .map_err(database)?;
        Ok(())
    }
}

/// The `exportMemo` Job: the trim through the Memo Sound, in the format asked for.
pub(crate) fn run_memo_export(ctx: &JobContext) -> Result<()> {
    let library = ctx.library;
    let id = ctx.job.target_id.clone().ok_or_else(target_gone)?;
    let memo = library.memo(&id).map_err(|_| target_gone())?;
    let format = memo.export_format.unwrap_or_default();
    ctx.progress(10.0)?;
    let audio = library.memo_audio(&id)?;
    let rendered = akapela_dsp::render_memo(
        &audio,
        memo.trim_start_ms as f64 / 1000.0,
        memo.trim_end() as f64 / 1000.0,
        memo.sound.settings(),
    )
    .map_err(|why| Error::unexpected(format!("could not render the Memo: {why}")))?;
    if ctx.cancelled() {
        return Ok(());
    }
    ctx.progress(70.0)?;
    audio_files::store(&library.memo_dir(&id), EXPORT_BASENAME, &rendered, format)?;
    // Gone while it rendered: nothing to keep.
    if library.memo(&id).is_err() {
        let _ = std::fs::remove_dir_all(library.memo_dir(&id));
        return Err(target_gone());
    }
    library.mark_exported(&id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::Jobs;
    use std::sync::Arc;

    fn library() -> (tempfile::TempDir, Arc<Library>) {
        let dir = tempfile::tempdir().unwrap();
        let library = Arc::new(Library::open(dir.path()).unwrap());
        (dir, library)
    }

    fn tone(seconds: f64, rate: u32) -> Audio {
        let frames = (seconds * rate as f64) as usize;
        let samples =
            (0..frames).map(|i| (std::f64::consts::TAU * 440.0 * i as f64 / rate as f64).sin() as f32 * 0.4).collect();
        Audio { samples, sample_rate: rate, channels: 1 }
    }

    fn meta(name: &str, note: &str) -> MemoMeta {
        MemoMeta { name: name.into(), note: note.into(), sound: MemoSound::default() }
    }

    #[test]
    fn a_memo_keeps_its_recording_dry_and_is_found_by_name_or_note() {
        let (_dir, library) = library();
        let first = library.create_memo(&meta("Warm-up", ""), &tone(1.0, 48_000)).unwrap().memo;
        let second = library.create_memo(&meta("Hook idea", "the bridge in D"), &tone(0.5, 44_100)).unwrap().memo;
        assert_eq!(first.duration_ms, 1_000);
        assert_eq!(library.memo_audio(&first.id).unwrap().samples.len(), 48_000);
        let names = |query| library.memos(query).unwrap().into_iter().map(|m| m.memo.name).collect::<Vec<_>>();
        assert_eq!(names(""), ["Hook idea", "Warm-up"]);
        assert_eq!(names("BRIDGE"), ["Hook idea"]);
        assert!(names("chorus").is_empty());
        library.delete_memo(&second.id).unwrap();
        assert!(!library.memo_dir(&second.id).exists());
        assert_eq!(library.delete_memo(&second.id).unwrap_err().code(), ErrorCode::memoNotFound);
    }

    #[test]
    fn a_recording_in_stereo_or_at_an_odd_rate_is_kept_mono_at_a_rate_that_plays() {
        let (_dir, library) = library();
        let stereo = Audio { samples: [0.5, -0.5].repeat(48_000), sample_rate: 48_000, channels: 2 };
        let memo = library.create_memo(&meta("Stereo", ""), &stereo).unwrap().memo;
        let kept = library.memo_audio(&memo.id).unwrap();
        assert_eq!((kept.channels, kept.sample_rate), (1, 48_000));
        let odd = library.create_memo(&meta("Odd", ""), &tone(1.0, 16_000)).unwrap().memo;
        let kept = library.memo_audio(&odd.id).unwrap();
        assert_eq!((kept.channels, kept.sample_rate), (1, akapela_dsp::BACKING_SAMPLE_RATE));
        assert!(library.create_memo(&meta("Empty", ""), &tone(0.0, 48_000)).is_err());
    }

    #[test]
    fn a_trim_is_two_marks_inside_the_recording() {
        let (_dir, library) = library();
        let memo = library.create_memo(&meta("Trim me", ""), &tone(2.0, 48_000)).unwrap().memo;
        let update = |start, end| MemoUpdate { trim_start_ms: start, trim_end_ms: end, ..MemoUpdate::default() };
        let trimmed = library.update_memo(&memo.id, &update(Some(250), Some(Some(1_500)))).unwrap().memo;
        assert_eq!((trimmed.trim_start_ms, trimmed.trim_end_ms, trimmed.trimmed_ms()), (250, Some(1_500), 1_250));
        for (start, end) in [(Some(1_600), None), (None, Some(Some(2_001))), (None, Some(Some(250)))] {
            assert!(library.update_memo(&memo.id, &update(start, end)).is_err(), "{start:?} {end:?}");
        }
        // The end at the very end is no mark.
        let back = library.update_memo(&memo.id, &update(Some(0), Some(Some(2_000)))).unwrap().memo;
        assert_eq!(back.trim_end_ms, None);
        // The recording itself never changes.
        assert_eq!(library.memo_audio(&memo.id).unwrap().samples.len(), 96_000);
    }

    #[test]
    fn an_export_renders_the_trim_through_the_memo_sound_in_the_format_asked_for() {
        let (_dir, library) = library();
        let jobs = Jobs::new(library.clone());
        let memo = library.create_memo(&meta("Hook: v2", ""), &tone(2.0, 48_000)).unwrap().memo;
        let sound = MemoSound { reverb_amount: 30, low_db: 3, ..MemoSound::default() };
        let update = MemoUpdate { trim_start_ms: Some(500), sound: Some(sound), ..MemoUpdate::default() };
        library.update_memo(&memo.id, &update).unwrap();
        assert_eq!(library.memo_export(&memo.id).unwrap_err().code(), ErrorCode::memoNotExported);

        let asked = library.request_memo_export(&memo.id, Some(AudioFormat::Flac)).unwrap();
        assert_eq!(asked.job.as_ref().unwrap().job_type, JobType::ExportMemo);
        assert_eq!(asked.job.as_ref().unwrap().lane(), crate::Lane::Light);
        while jobs.run_once(None).unwrap() {}
        let done = library.memo_with_job(&memo.id).unwrap();
        assert_eq!(done.job.unwrap().state, crate::JobState::Succeeded);
        let (path, name) = library.memo_export(&memo.id).unwrap();
        assert_eq!(name, "Hook- v2.flac");
        let exported = decode::file(&path).unwrap();
        assert_eq!(exported.channels, 2);
        assert!((exported.seconds() - 1.5).abs() < 0.01, "{}", exported.seconds());

        // Asking again in the singer's Audio Format drops the old file first.
        library.request_memo_export(&memo.id, None).unwrap();
        assert_eq!(library.memo_export(&memo.id).unwrap_err().code(), ErrorCode::memoNotExported);
        while jobs.run_once(None).unwrap() {}
        assert!(library.memo_export(&memo.id).unwrap().1.ends_with(".wav"));
    }

    #[test]
    fn an_export_of_a_memo_deleted_meanwhile_fails_as_gone() {
        let (_dir, library) = library();
        let jobs = Jobs::new(library.clone());
        let memo = library.create_memo(&meta("Gone", ""), &tone(0.5, 48_000)).unwrap().memo;
        let job = library.request_memo_export(&memo.id, None).unwrap().job.unwrap();
        library.delete_memo(&memo.id).unwrap();
        while jobs.run_once(None).unwrap() {}
        let job = library.job(&job.id).unwrap();
        assert_eq!(job.error_code, Some(ErrorCode::jobTargetGone));
        assert_eq!(library.retry_job(&job.id).unwrap_err().code(), ErrorCode::jobTargetGone);
    }

    #[test]
    fn memo_presets_ship_four_and_keep_the_singers_own_apart_from_track_presets() {
        let (_dir, library) = library();
        let names = || library.memo_presets().unwrap().into_iter().map(|p| p.name).collect::<Vec<_>>();
        assert_eq!(names(), ["Warm", "Bright", "Telephone", "Hall"]);
        assert!(library.memo_presets().unwrap().iter().all(|preset| preset.built_in && preset.sound.is_valid()));
        let mine = library
            .create_memo_preset(&MemoPresetCreate {
                name: "Robot".into(),
                sound: MemoSound { pitch_semitones: -7, ..MemoSound::default() },
            })
            .unwrap();
        assert_eq!(names(), ["Warm", "Bright", "Telephone", "Hall", "Robot"]);
        let taken = MemoPresetCreate { name: "warm".into(), sound: MemoSound::default() };
        assert_eq!(library.create_memo_preset(&taken).unwrap_err().code(), ErrorCode::memoPresetNameTaken);
        // A Track Preset's name is free for a Memo Preset.
        assert!(
            library
                .create_memo_preset(&MemoPresetCreate { name: "Nightcore".into(), sound: MemoSound::default() })
                .is_ok()
        );
        assert!(library.presets().unwrap().iter().all(|preset| preset.name != "Robot"));
        assert_eq!(library.delete_memo_preset("memo-preset-warm").unwrap_err().code(), ErrorCode::memoPresetBuiltIn);
        library.delete_memo_preset(&mine.id).unwrap();
        assert_eq!(library.delete_memo_preset(&mine.id).unwrap_err().code(), ErrorCode::memoPresetNotFound);
    }
}
