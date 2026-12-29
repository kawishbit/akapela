//! The Library on disk, laid out as the Nuxt app laid out its data directory,
//! so an existing install opens here as it is:
//!
//! ```text
//! <dir>/akapela.db
//! <dir>/tracks/<track id>/original.<ext>       the Source as delivered
//! <dir>/tracks/<track id>/backing.<format>     the Backing Track master
//! <dir>/tracks/<track id>/instrumental.<format>, vocals.<format>   the Stems
//! <dir>/tracks/<track id>/cover.<ext>
//! <dir>/tracks/<track id>/takes/<take id>.wav
//! <dir>/tracks/<track id>/mixes/
//! <dir>/cache/models/                          Separation Models
//! ```

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;

use crate::{
    Adjustments, Audio, AudioFormat, BackingSource, EffectsTarget, Error, ErrorCode, ImportState, Job, JobState,
    JobType, Lyrics, LyricsKind, LyricsProviderName, Mix, NewTake, Preset, QueueEntry, Result, SeparationModel,
    SeparationState, Settings, SourceKind, StemLevels, Take, TakeId, TakeReviewUpdate, TakeUploadMeta, Track, TrackId,
    TrackSong, decode, migrate,
};

/// The database file, named as the Nuxt app named it.
pub const DATABASE_FILE: &str = "akapela.db";

/// The Backing Track master's file name, before its Audio Format's extension.
pub const BACKING_BASENAME: &str = "backing";
/// The instrumental Stem's, which a Separation writes.
pub const INSTRUMENTAL_BASENAME: &str = "instrumental";
/// The vocals Stem's.
pub const VOCALS_BASENAME: &str = "vocals";
/// The one settings row: one singer's library, so nothing to key them by.
const SETTINGS_ROW_ID: i64 = 1;

pub struct Library {
    dir: PathBuf,
    db: Mutex<Connection>,
}

impl Library {
    /// Opens the Library in `dir`, creating it and bringing its schema up to
    /// date if needed, with the pragmas the Nuxt app opened it with.
    pub fn open(dir: impl Into<PathBuf>) -> Result<Library> {
        Library::open_with(dir, &migrate::migrations())
    }

    pub(crate) fn open_with(dir: impl Into<PathBuf>, migrations: &[migrate::Migration]) -> Result<Library> {
        let dir = dir.into();
        let db = connect(&dir, migrations)?;
        Ok(Library { dir, db: Mutex::new(db) })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Where a Track's files live.
    pub fn track_dir(&self, id: &TrackId) -> PathBuf {
        self.dir.join("tracks").join(&id.0)
    }

    /// Where downloaded Separation Models are kept.
    pub fn models_dir(&self) -> PathBuf {
        self.dir.join("cache").join("models")
    }

    fn query<T>(&self, sql: &str, args: impl rusqlite::Params, map: fn(&Row) -> rusqlite::Result<T>) -> Result<Vec<T>> {
        let db = self.db.lock().unwrap();
        let mut statement = db.prepare(sql).map_err(database)?;
        let rows =
            statement.query_map(args, map).map_err(database)?.collect::<rusqlite::Result<_>>().map_err(database)?;
        Ok(rows)
    }

    /// Every Track, newest first.
    pub fn tracks(&self) -> Result<Vec<Track>> {
        self.query(
            &format!("SELECT {TRACK_COLUMNS} FROM tracks ORDER BY created_at DESC, rowid DESC"),
            [],
            track_from_row,
        )
    }

    pub fn track(&self, id: &TrackId) -> Result<Track> {
        let db = self.db.lock().unwrap();
        db.query_row(&format!("SELECT {TRACK_COLUMNS} FROM tracks WHERE id = ?1"), [&id.0], track_from_row)
            .optional()
            .map_err(database)?
            .ok_or_else(track_not_found)
    }

    /// A ready Track from audio already decoded, with no Job: what tests,
    /// examples and fixtures start from. The Backing Track is written as an
    /// import would write it, 44.1 kHz stereo in the singer's Audio Format.
    /// Nothing is left behind if either the files or the row fail.
    pub fn import_audio(&self, title: &str, source_ref: &str, audio: Audio) -> Result<Track> {
        let audio = audio.to_backing_layout().map_err(Error::unexpected)?;
        let format = self.settings()?.audio_format;
        let id = TrackId(new_id());
        let dir = self.track_dir(&id);
        let now = now_ms();
        let track = Track {
            id,
            title: title.to_owned(),
            artist: None,
            duration_ms: Some((audio.seconds() * 1000.0).round() as i64),
            cover_path: Some("cover.svg".into()),
            source_kind: SourceKind::Upload,
            source_ref: source_ref.to_owned(),
            import_state: ImportState::Ready,
            separation_state: SeparationState::None,
            backing_source: BackingSource::Original,
            stem_levels: StemLevels::default(),
            stems_model: None,
            adjustments: Adjustments::default(),
            song: None,
            lyrics_provider: self.settings()?.default_lyrics_provider,
            lyrics_offset_ms: 0,
            title_edited: false,
            artist_edited: false,
            cover_edited: false,
            created_at: now,
            updated_at: now,
        };
        let written = (|| {
            crate::audio_files::store(&dir, BACKING_BASENAME, &audio, format)?;
            std::fs::write(dir.join("cover.svg"), crate::cover::placeholder_cover_svg(title))?;
            self.db
                .lock()
                .unwrap()
                .execute(
                    "INSERT INTO tracks (id, title, artist, duration_ms, source_kind, source_ref, import_state,
                     separation_state, backing_source, stem_levels, adjustments, lyrics_provider, lyrics_offset_ms,
                     created_at, updated_at, cover_path)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 0, ?13, ?13, 'cover.svg')",
                    params![
                        track.id.0,
                        track.title,
                        track.artist,
                        track.duration_ms,
                        track.source_kind.as_str(),
                        track.source_ref,
                        track.import_state.as_str(),
                        track.separation_state.as_str(),
                        track.backing_source.as_str(),
                        serde_json::to_string(&track.stem_levels)?,
                        serde_json::to_string(&track.adjustments)?,
                        track.lyrics_provider.as_str(),
                        now
                    ],
                )
                .map_err(database)?;
            Ok(())
        })();
        if let Err(error) = written {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(error);
        }
        Ok(track)
    }

    /// The Track's Backing Track master, whichever Audio Format it was stored in.
    pub fn backing(&self, id: &TrackId) -> Result<Audio> {
        self.track(id)?;
        let path = self
            .audio_file(id, BACKING_BASENAME)
            .ok_or_else(|| Error::new(ErrorCode::fileNotFound, "This Track has no Backing Track."))?;
        decode::file(&path)
    }

    /// The Track's file called `basename` (`backing`, `instrumental`,
    /// `vocals`) in whichever Audio Format it was stored in, if there is one.
    pub fn audio_file(&self, id: &TrackId, basename: &str) -> Option<PathBuf> {
        crate::audio_files::find_audio_file(&self.track_dir(id), basename)
    }

    /// Remembers the Adjustments last used on a Track.
    pub fn set_adjustments(&self, id: &TrackId, adjustments: &Adjustments) -> Result<()> {
        let changed = self
            .db
            .lock()
            .unwrap()
            .execute(
                "UPDATE tracks SET adjustments = ?2, updated_at = ?3 WHERE id = ?1",
                params![id.0, serde_json::to_string(adjustments)?, now_ms()],
            )
            .map_err(database)?;
        if changed == 0 { Err(track_not_found()) } else { Ok(()) }
    }

    /// Deletes a Track, everything stored for it, the Jobs that worked on
    /// it, and its files.
    pub fn delete_track(&self, id: &TrackId) -> Result<()> {
        self.delete_track_keeping_job(id, None)
    }

    /// `delete_track`, keeping one Job's row: a cancelled import stays on the
    /// Jobs page after its half-imported Track goes.
    pub(crate) fn delete_track_keeping_job(&self, id: &TrackId, keep_job: Option<&str>) -> Result<()> {
        {
            let mut db = self.db.lock().unwrap();
            let tx = db.transaction().map_err(database)?;
            if tx.execute("DELETE FROM tracks WHERE id = ?1", [&id.0]).map_err(database)? == 0 {
                return Err(track_not_found());
            }
            tx.execute("DELETE FROM jobs WHERE target_id = ?1 AND id IS NOT ?2", rusqlite::params![&id.0, keep_job])
                .map_err(database)?;
            tx.commit().map_err(database)?;
        }
        match std::fs::remove_dir_all(self.track_dir(id)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    /// Stores a Take of a Track as the engine handed it over: the dry vocal
    /// as 32-bit float WAV at 44.1 kHz (ADR 0006).
    pub fn save_take(&self, track_id: &TrackId, take: NewTake) -> Result<Take> {
        self.track(track_id)?;
        let (meta, bytes) = take.encode()?;
        self.create_take(track_id, meta, &bytes)
    }

    /// Stores an uploaded Take: its WAV exactly as delivered, and its row.
    /// Latency nudge and gains start at no correction; Review changes them.
    pub fn create_take(&self, track_id: &TrackId, meta: TakeUploadMeta, bytes: &[u8]) -> Result<Take> {
        self.track(track_id)?;
        let id = TakeId(new_id());
        let file_path = format!("takes/{id}.wav");
        let path = self.track_dir(track_id).join(&file_path);
        std::fs::create_dir_all(path.parent().expect("takes dir"))?;
        std::fs::write(&path, bytes)?;
        let now = now_ms();
        let saved = Take {
            id,
            track_id: track_id.clone(),
            start_position_ms: meta.start_position_ms,
            duration_ms: meta.duration_ms,
            file_path,
            adjustments: meta.adjustments,
            backing_source: meta.backing_source,
            stem_levels: meta.stem_levels,
            latency_nudge_ms: 0,
            vocal_gain: 1.0,
            backing_gain: 1.0,
            created_at: now,
            updated_at: now,
        };
        let inserted = self.db.lock().unwrap().execute(
            "INSERT INTO takes (id, track_id, start_position_ms, duration_ms, file_path, adjustments, backing_source,
             stem_levels, latency_nudge_ms, vocal_gain, backing_gain, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, 1, 1, ?9, ?9)",
            params![
                saved.id.0,
                saved.track_id.0,
                saved.start_position_ms,
                saved.duration_ms,
                saved.file_path,
                serde_json::to_string(&saved.adjustments)?,
                saved.backing_source.as_str(),
                serde_json::to_string(&saved.stem_levels)?,
                now
            ],
        );
        if let Err(error) = inserted {
            let _ = std::fs::remove_file(&path);
            return Err(database(error));
        }
        Ok(saved)
    }

    /// A Track's Takes, newest first.
    pub fn takes(&self, track_id: &TrackId) -> Result<Vec<Take>> {
        self.query(
            &format!("SELECT {TAKE_COLUMNS} FROM takes WHERE track_id = ?1 ORDER BY created_at DESC, rowid DESC"),
            [&track_id.0],
            take_from_row,
        )
    }

    /// One Take of a Track. A Take of another Track is not found.
    pub fn take(&self, track_id: &TrackId, take_id: &TakeId) -> Result<Take> {
        self.track(track_id)?;
        let db = self.db.lock().unwrap();
        db.query_row(
            &format!("SELECT {TAKE_COLUMNS} FROM takes WHERE id = ?1 AND track_id = ?2"),
            [&take_id.0, &track_id.0],
            take_from_row,
        )
        .optional()
        .map_err(database)?
        .ok_or_else(take_not_found)
    }

    /// Saves the Review screen's settings on a Take. Tempo is locked to
    /// what the Take was sung at; Stem Levels left out stay the Take's own.
    pub fn update_take_review(&self, track_id: &TrackId, take_id: &TakeId, update: TakeReviewUpdate) -> Result<Take> {
        let take = self.take(track_id, take_id)?;
        if update.adjustments.tempo_percent != take.adjustments.tempo_percent {
            return Err(Error::new(ErrorCode::tempoLocked, crate::take::TAKE_TEMPO_LOCKED_MESSAGE));
        }
        let saved = Take {
            latency_nudge_ms: update.latency_nudge_ms,
            vocal_gain: update.vocal_gain,
            backing_gain: update.backing_gain,
            adjustments: update.adjustments,
            stem_levels: update.stem_levels.unwrap_or(take.stem_levels),
            updated_at: now_ms(),
            ..take
        };
        self.db
            .lock()
            .unwrap()
            .execute(
                "UPDATE takes SET latency_nudge_ms = ?1, vocal_gain = ?2, backing_gain = ?3, adjustments = ?4,
                 stem_levels = ?5, updated_at = ?6 WHERE id = ?7",
                params![
                    saved.latency_nudge_ms,
                    saved.vocal_gain,
                    saved.backing_gain,
                    serde_json::to_string(&saved.adjustments)?,
                    serde_json::to_string(&saved.stem_levels)?,
                    saved.updated_at,
                    saved.id.0
                ],
            )
            .map_err(database)?;
        Ok(saved)
    }

    /// Deletes a Take: its row and WAV, and every Mix rendered from it. The
    /// Mix rows go with the Take's; their files are removed here.
    pub fn delete_take(&self, track_id: &TrackId, take_id: &TakeId) -> Result<()> {
        let take = self.take(track_id, take_id)?;
        let mix_files: Vec<String> =
            self.mixes(take_id)?.into_iter().flat_map(|mix| [mix.mp3_path, mix.wav_path]).flatten().collect();
        self.db.lock().unwrap().execute("DELETE FROM takes WHERE id = ?1", [&take_id.0]).map_err(database)?;
        let dir = self.track_dir(track_id);
        for file in std::iter::once(&take.file_path).chain(&mix_files) {
            match std::fs::remove_file(dir.join(file)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        Ok(())
    }

    /// A Take's dry vocal, decoded, for the Review screen.
    pub fn take_vocal(&self, track_id: &TrackId, take_id: &TakeId) -> Result<Audio> {
        let take = self.take(track_id, take_id)?;
        decode::file(self.take_path(&take))
    }

    /// Where a Take's vocal is stored.
    pub fn take_path(&self, take: &Take) -> PathBuf {
        self.track_dir(&take.track_id).join(&take.file_path)
    }

    /// A Take's Mixes, newest first.
    pub fn mixes(&self, take_id: &TakeId) -> Result<Vec<Mix>> {
        self.query(
            &format!("SELECT {MIX_COLUMNS} FROM mixes WHERE take_id = ?1 ORDER BY created_at DESC, rowid DESC"),
            [&take_id.0],
            mix_from_row,
        )
    }

    /// Every Job, newest first.
    pub fn jobs(&self) -> Result<Vec<Job>> {
        self.query(&format!("SELECT {JOB_COLUMNS} FROM jobs ORDER BY created_at DESC, rowid DESC"), [], job_from_row)
    }

    /// The built-in Presets in the order they shipped, then the singer's own, newest first.
    pub fn presets(&self) -> Result<Vec<Preset>> {
        self.query(
            &format!(
                "SELECT {PRESET_COLUMNS} FROM presets ORDER BY built_in DESC,
                 CASE WHEN built_in THEN rowid END ASC, created_at DESC, rowid DESC"
            ),
            [],
            preset_from_row,
        )
    }

    /// The library's settings. A fresh install has no row and reads the defaults.
    pub fn settings(&self) -> Result<Settings> {
        let db = self.db.lock().unwrap();
        let row = db
            .query_row(
                "SELECT default_lyrics_provider, mic_processing_default, monitoring_default, cpu_cores,
                 separation_model, audio_format, hardware_acceleration FROM settings WHERE id = ?1",
                [SETTINGS_ROW_ID],
                |row| {
                    Ok(Settings {
                        default_lyrics_provider: text(row, 0, LyricsProviderName::parse)?,
                        mic_processing_default: row.get(1)?,
                        monitoring_default: row.get(2)?,
                        cpu_cores: row.get(3)?,
                        separation_model: optional_text(row, 4, SeparationModel::parse)?,
                        audio_format: text(row, 5, AudioFormat::parse)?,
                        hardware_acceleration: row.get(6)?,
                    })
                },
            )
            .optional()
            .map_err(database)?;
        Ok(row.unwrap_or_default())
    }

    /// The Queue, in singing order.
    pub fn queue(&self) -> Result<Vec<QueueEntry>> {
        self.query(
            "SELECT id, track_id, singer_name, position, created_at FROM queue_entries ORDER BY position, created_at",
            [],
            |row| {
                Ok(QueueEntry {
                    id: row.get(0)?,
                    track_id: TrackId(row.get(1)?),
                    singer_name: row.get(2)?,
                    position: row.get(3)?,
                    created_at: row.get(4)?,
                })
            },
        )
    }

    /// A Track's Lyrics, when it has any.
    pub fn lyrics(&self, track_id: &TrackId) -> Result<Option<Lyrics>> {
        let db = self.db.lock().unwrap();
        db.query_row(
            "SELECT track_id, provider, kind, lines, fetched_at FROM lyrics WHERE track_id = ?1",
            [&track_id.0],
            |row| {
                Ok(Lyrics {
                    track_id: TrackId(row.get(0)?),
                    provider: text(row, 1, LyricsProviderName::parse)?,
                    kind: text(row, 2, LyricsKind::parse)?,
                    lines: json(row, 3)?,
                    fetched_at: row.get(4)?,
                })
            },
        )
        .optional()
        .map_err(database)
    }

    pub(crate) fn with_db<T>(&self, work: impl FnOnce(&Connection) -> T) -> T {
        work(&self.db.lock().unwrap())
    }
}

/// The database in `dir`, with the pragmas the Nuxt app opened it with,
/// brought up to date.
fn connect(dir: &Path, migrations: &[migrate::Migration]) -> Result<Connection> {
    std::fs::create_dir_all(dir.join("tracks"))?;
    let mut db = Connection::open(dir.join(DATABASE_FILE)).map_err(database)?;
    db.pragma_update(None, "journal_mode", "WAL").map_err(database)?;
    db.pragma_update(None, "busy_timeout", 5000).map_err(database)?;
    db.pragma_update(None, "foreign_keys", true).map_err(database)?;
    migrate::run(&mut db, migrations)?;
    Ok(db)
}

pub(crate) fn database(error: rusqlite::Error) -> Error {
    Error::unexpected(format!("Database: {error}"))
}

pub(crate) fn track_not_found() -> Error {
    Error::new(ErrorCode::trackNotFound, "Track not found")
}

pub(crate) fn take_not_found() -> Error {
    Error::new(ErrorCode::takeNotFound, "Take not found")
}

fn conversion(index: usize, kind: Type, message: String) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(index, kind, message.into())
}

/// A text column holding one of an enum's values.
fn text<T>(row: &Row, index: usize, parse: fn(&str) -> Option<T>) -> rusqlite::Result<T> {
    let value: String = row.get(index)?;
    parse(&value).ok_or_else(|| conversion(index, Type::Text, format!("unknown value {value:?}")))
}

fn optional_text<T>(row: &Row, index: usize, parse: fn(&str) -> Option<T>) -> rusqlite::Result<Option<T>> {
    match row.get::<_, Option<String>>(index)? {
        None => Ok(None),
        Some(value) => {
            parse(&value).map(Some).ok_or_else(|| conversion(index, Type::Text, format!("unknown value {value:?}")))
        }
    }
}

fn json<T: serde::de::DeserializeOwned>(row: &Row, index: usize) -> rusqlite::Result<T> {
    let value: String = row.get(index)?;
    serde_json::from_str(&value).map_err(|e| conversion(index, Type::Text, e.to_string()))
}

fn json_value(row: &Row, index: usize) -> rusqlite::Result<Value> {
    json(row, index)
}

/// Adjustments as stored. Rows from before an Adjustment existed lack it and
/// read with its default, as they did in the Nuxt app.
fn adjustments(row: &Row, index: usize) -> rusqlite::Result<Adjustments> {
    let value = json_value(row, index)?;
    Adjustments::parse(&value).map_err(|e| conversion(index, Type::Text, e.message))
}

fn stem_levels(row: &Row, index: usize) -> rusqlite::Result<StemLevels> {
    StemLevels::parse(&json_value(row, index)?).map_err(|e| conversion(index, Type::Text, e.message))
}

fn backing_source(row: &Row, index: usize) -> rusqlite::Result<BackingSource> {
    let value: String = row.get(index)?;
    BackingSource::parse(&value).map_err(|e| conversion(index, Type::Text, e.message))
}

const TRACK_COLUMNS: &str = "id, title, artist, duration_ms, cover_path, source_kind, source_ref, import_state, \
    separation_state, backing_source, stem_levels, stems_model, adjustments, song_artist, song_title, \
    song_provider_ids, song_album_art_url, lyrics_provider, lyrics_offset_ms, title_edited, artist_edited, \
    cover_edited, created_at, updated_at";

fn track_from_row(row: &Row) -> rusqlite::Result<Track> {
    let song = match (row.get::<_, Option<String>>(13)?, row.get::<_, Option<String>>(14)?) {
        (Some(artist), Some(title)) => Some(TrackSong {
            artist,
            title,
            provider_ids: match row.get::<_, Option<String>>(15)? {
                Some(ids) => serde_json::from_str(&ids).map_err(|e| conversion(15, Type::Text, e.to_string()))?,
                None => Default::default(),
            },
            album_art_url: row.get(16)?,
        }),
        _ => None,
    };
    Ok(Track {
        id: TrackId(row.get(0)?),
        title: row.get(1)?,
        artist: row.get(2)?,
        duration_ms: row.get(3)?,
        cover_path: row.get(4)?,
        source_kind: text(row, 5, SourceKind::parse)?,
        source_ref: row.get(6)?,
        import_state: text(row, 7, ImportState::parse)?,
        separation_state: text(row, 8, SeparationState::parse)?,
        backing_source: backing_source(row, 9)?,
        stem_levels: stem_levels(row, 10)?,
        stems_model: optional_text(row, 11, SeparationModel::parse)?,
        adjustments: adjustments(row, 12)?,
        song,
        lyrics_provider: text(row, 17, LyricsProviderName::parse)?,
        lyrics_offset_ms: row.get(18)?,
        title_edited: row.get(19)?,
        artist_edited: row.get(20)?,
        cover_edited: row.get(21)?,
        created_at: row.get(22)?,
        updated_at: row.get(23)?,
    })
}

const TAKE_COLUMNS: &str = "id, track_id, start_position_ms, duration_ms, file_path, adjustments, backing_source, \
    stem_levels, latency_nudge_ms, vocal_gain, backing_gain, created_at, updated_at";

fn take_from_row(row: &Row) -> rusqlite::Result<Take> {
    Ok(Take {
        id: TakeId(row.get(0)?),
        track_id: TrackId(row.get(1)?),
        start_position_ms: row.get(2)?,
        duration_ms: row.get(3)?,
        file_path: row.get(4)?,
        adjustments: adjustments(row, 5)?,
        backing_source: backing_source(row, 6)?,
        stem_levels: stem_levels(row, 7)?,
        latency_nudge_ms: row.get(8)?,
        vocal_gain: row.get(9)?,
        backing_gain: row.get(10)?,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
    })
}

const MIX_COLUMNS: &str = "id, take_id, mp3_path, wav_path, wav_requested, pitch_semitones, tempo_percent, linked, \
    reverb_amount, lowpass_hz, effects_target, backing_source, stem_levels, latency_nudge_ms, vocal_gain, \
    backing_gain, job_id, created_at, updated_at";

fn mix_from_row(row: &Row) -> rusqlite::Result<Mix> {
    Ok(Mix {
        id: row.get(0)?,
        take_id: TakeId(row.get(1)?),
        mp3_path: row.get(2)?,
        wav_path: row.get(3)?,
        wav_requested: row.get(4)?,
        pitch_semitones: row.get(5)?,
        tempo_percent: row.get(6)?,
        linked: row.get(7)?,
        reverb_amount: row.get(8)?,
        lowpass_hz: row.get(9)?,
        effects_target: text(row, 10, EffectsTarget::parse)?,
        backing_source: backing_source(row, 11)?,
        stem_levels: stem_levels(row, 12)?,
        latency_nudge_ms: row.get(13)?,
        vocal_gain: row.get(14)?,
        backing_gain: row.get(15)?,
        job_id: row.get(16)?,
        created_at: row.get(17)?,
        updated_at: row.get(18)?,
    })
}

pub(crate) const JOB_COLUMNS: &str = "id, type, target_id, state, progress, error, error_code, error_params, created_at, \
    started_at, finished_at, trace_parent, separation_model, detail, playlist_import_id, playlist_import_name, \
    playlist_import_separate";

pub(crate) fn job_from_row(row: &Row) -> rusqlite::Result<Job> {
    Ok(Job {
        id: row.get(0)?,
        job_type: text(row, 1, JobType::parse)?,
        target_id: row.get(2)?,
        state: text(row, 3, JobState::parse)?,
        progress: row.get(4)?,
        error: row.get(5)?,
        // A code this build doesn't know reads as no code, so as `unexpected`.
        error_code: row.get::<_, Option<String>>(6)?.and_then(|code| crate::ErrorCode::parse(&code)),
        error_params: match row.get::<_, Option<String>>(7)? {
            Some(params) => serde_json::from_str(&params).map_err(|e| conversion(7, Type::Text, e.to_string()))?,
            None => None,
        },
        created_at: row.get(8)?,
        started_at: row.get(9)?,
        finished_at: row.get(10)?,
        trace_parent: row.get(11)?,
        separation_model: optional_text(row, 12, SeparationModel::parse)?,
        detail: row.get(13)?,
        playlist_import_id: row.get(14)?,
        playlist_import_name: row.get(15)?,
        playlist_import_separate: row.get(16)?,
    })
}

const PRESET_COLUMNS: &str =
    "id, name, pitch_semitones, tempo_percent, linked, reverb_amount, lowpass_hz, built_in, created_at, updated_at";

fn preset_from_row(row: &Row) -> rusqlite::Result<Preset> {
    Ok(Preset {
        id: row.get(0)?,
        name: row.get(1)?,
        pitch_semitones: row.get(2)?,
        tempo_percent: row.get(3)?,
        linked: row.get(4)?,
        reverb_amount: row.get(5)?,
        lowpass_hz: row.get(6)?,
        built_in: row.get(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

/// A new id: a random UUID, as the Nuxt app made them.
pub(crate) fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

mod backup;
pub(crate) mod lyrics;
pub(crate) mod memos;
pub(crate) mod mixes;
pub(crate) mod playlist_imports;
mod presets;
mod queue;
mod settings;
pub(crate) mod tracks;

#[cfg(test)]
mod tests;
