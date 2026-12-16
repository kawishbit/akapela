//! The Library on disk: one SQLite database for what the UI lists, and one
//! directory per Track for its audio, as in the server's data directory.
//!
//! ```text
//! <dir>/library.db
//! <dir>/tracks/<track id>/backing.wav
//! <dir>/tracks/<track id>/takes/<take id>.wav
//! ```

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use akapela_dsp::wav;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{Adjustments, Audio, Error, NewTake, Result, Take, TakeId, Track, TrackId, decode};

/// Each entry upgrades the schema by one version (`PRAGMA user_version`).
/// Append only: a shipped migration is never edited.
const MIGRATIONS: &[&str] = &[r#"
    CREATE TABLE tracks (
        id TEXT PRIMARY KEY,
        title TEXT NOT NULL,
        artist TEXT,
        duration_ms INTEGER NOT NULL,
        source_kind TEXT NOT NULL CHECK (source_kind IN ('upload')),
        source_ref TEXT NOT NULL,
        semitones REAL NOT NULL DEFAULT 0,
        tempo REAL NOT NULL DEFAULT 1,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    );
    CREATE TABLE takes (
        id TEXT PRIMARY KEY,
        track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
        start_position_ms INTEGER NOT NULL,
        duration_ms INTEGER NOT NULL,
        file_path TEXT NOT NULL,
        semitones REAL NOT NULL,
        tempo REAL NOT NULL,
        created_at INTEGER NOT NULL
    );
    CREATE INDEX takes_track ON takes(track_id, created_at);
"#];

pub struct Library {
    dir: PathBuf,
    db: Mutex<Connection>,
}

impl Library {
    /// Opens the Library in `dir`, creating it and bringing its schema up to
    /// date if needed.
    pub fn open(dir: impl Into<PathBuf>) -> Result<Library> {
        let dir = dir.into();
        std::fs::create_dir_all(dir.join("tracks"))?;
        let mut db = Connection::open(dir.join("library.db"))?;
        db.pragma_update(None, "foreign_keys", true)?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        migrate(&mut db)?;
        Ok(Library { dir, db: Mutex::new(db) })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Every Track, newest first.
    pub fn tracks(&self) -> Result<Vec<Track>> {
        let db = self.db.lock().unwrap();
        let mut query = db.prepare(&format!("SELECT {TRACK_COLUMNS} FROM tracks ORDER BY created_at DESC, id DESC"))?;
        let tracks = query.query_map([], track_from_row)?.collect::<rusqlite::Result<_>>()?;
        Ok(tracks)
    }

    pub fn track(&self, id: &TrackId) -> Result<Track> {
        let db = self.db.lock().unwrap();
        db.query_row(&format!("SELECT {TRACK_COLUMNS} FROM tracks WHERE id = ?1"), [&id.0], track_from_row)
            .optional()?
            .ok_or(Error::TrackNotFound)
    }

    /// Imports an audio file as a new Track, titled after the file name.
    pub fn import_file(&self, path: &Path) -> Result<Track> {
        let audio = decode::file(path)?;
        let title = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Untitled".into());
        let source_ref = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        self.import_audio(&title, &source_ref, audio)
    }

    /// Imports already-decoded audio as a new Track. Its Backing Track is
    /// stored as 16-bit WAV, at most stereo.
    pub fn import_audio(&self, title: &str, source_ref: &str, audio: Audio) -> Result<Track> {
        let audio = audio.to_stereo_or_mono();
        let id = TrackId(uuid::Uuid::now_v7().to_string());
        let track_dir = self.track_dir(&id);
        std::fs::create_dir_all(track_dir.join("takes"))?;
        if let Err(error) = wav::write_pcm16(track_dir.join("backing.wav"), &audio) {
            let _ = std::fs::remove_dir_all(&track_dir);
            return Err(Error::wav(error));
        }
        let now = now_ms();
        let track = Track {
            id,
            title: title.to_owned(),
            artist: None,
            duration_ms: (audio.seconds() * 1000.0).round() as u64,
            source_ref: source_ref.to_owned(),
            adjustments: Adjustments::default(),
            created_at: now,
        };
        let inserted = self.db.lock().unwrap().execute(
            "INSERT INTO tracks (id, title, artist, duration_ms, source_kind, source_ref, semitones, tempo, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 'upload', ?5, ?6, ?7, ?8, ?8)",
            params![
                track.id.0,
                track.title,
                track.artist,
                track.duration_ms,
                track.source_ref,
                track.adjustments.semitones,
                track.adjustments.tempo,
                now
            ],
        );
        if let Err(error) = inserted {
            let _ = std::fs::remove_dir_all(&track_dir);
            return Err(error.into());
        }
        Ok(track)
    }

    /// The Track's Backing Track, ready for the engine.
    pub fn backing(&self, id: &TrackId) -> Result<Audio> {
        self.track(id)?;
        wav::read(self.track_dir(id).join("backing.wav")).map_err(Error::wav)
    }

    /// Remembers the Adjustments last used on a Track.
    pub fn set_adjustments(&self, id: &TrackId, adjustments: Adjustments) -> Result<()> {
        let changed = self.db.lock().unwrap().execute(
            "UPDATE tracks SET semitones = ?2, tempo = ?3, updated_at = ?4 WHERE id = ?1",
            params![id.0, adjustments.semitones, adjustments.tempo, now_ms()],
        )?;
        if changed == 0 { Err(Error::TrackNotFound) } else { Ok(()) }
    }

    /// Deletes a Track, its Takes and its files.
    pub fn delete_track(&self, id: &TrackId) -> Result<()> {
        let changed = self.db.lock().unwrap().execute("DELETE FROM tracks WHERE id = ?1", [&id.0])?;
        if changed == 0 {
            return Err(Error::TrackNotFound);
        }
        match std::fs::remove_dir_all(self.track_dir(id)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    /// Stores a Take of a Track: the dry vocal as 32-bit float WAV (ADR 0006).
    pub fn save_take(&self, track_id: &TrackId, take: NewTake) -> Result<Take> {
        self.track(track_id)?;
        let id = TakeId(uuid::Uuid::now_v7().to_string());
        let file_path = format!("takes/{id}.wav");
        let path = self.track_dir(track_id).join(&file_path);
        std::fs::create_dir_all(path.parent().expect("takes dir"))?;
        wav::write(&path, &take.audio).map_err(Error::wav)?;
        let saved = Take {
            id,
            track_id: track_id.clone(),
            start_position_ms: (take.start_position_seconds.max(0.0) * 1000.0).round() as u64,
            duration_ms: (take.audio.seconds() * 1000.0).round() as u64,
            adjustments: take.adjustments,
            created_at: now_ms(),
        };
        let inserted = self.db.lock().unwrap().execute(
            "INSERT INTO takes (id, track_id, start_position_ms, duration_ms, file_path, semitones, tempo, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                saved.id.0,
                saved.track_id.0,
                saved.start_position_ms,
                saved.duration_ms,
                file_path,
                saved.adjustments.semitones,
                saved.adjustments.tempo,
                saved.created_at
            ],
        );
        if let Err(error) = inserted {
            let _ = std::fs::remove_file(&path);
            return Err(error.into());
        }
        Ok(saved)
    }

    /// A Track's Takes, newest first.
    pub fn takes(&self, track_id: &TrackId) -> Result<Vec<Take>> {
        let db = self.db.lock().unwrap();
        let mut query = db.prepare(
            "SELECT id, track_id, start_position_ms, duration_ms, semitones, tempo, created_at
             FROM takes WHERE track_id = ?1 ORDER BY created_at DESC, id DESC",
        )?;
        let takes = query
            .query_map([&track_id.0], |row| {
                Ok(Take {
                    id: TakeId(row.get(0)?),
                    track_id: TrackId(row.get(1)?),
                    start_position_ms: row.get(2)?,
                    duration_ms: row.get(3)?,
                    adjustments: Adjustments { semitones: row.get(4)?, tempo: row.get(5)? },
                    created_at: row.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(takes)
    }

    /// Where a Take's vocal is stored.
    pub fn take_path(&self, take: &Take) -> PathBuf {
        self.track_dir(&take.track_id).join(format!("takes/{}.wav", take.id))
    }

    fn track_dir(&self, id: &TrackId) -> PathBuf {
        self.dir.join("tracks").join(&id.0)
    }
}

const TRACK_COLUMNS: &str = "id, title, artist, duration_ms, source_ref, semitones, tempo, created_at";

fn track_from_row(row: &Row) -> rusqlite::Result<Track> {
    Ok(Track {
        id: TrackId(row.get(0)?),
        title: row.get(1)?,
        artist: row.get(2)?,
        duration_ms: row.get(3)?,
        source_ref: row.get(4)?,
        adjustments: Adjustments { semitones: row.get(5)?, tempo: row.get(6)? },
        created_at: row.get(7)?,
    })
}

fn migrate(db: &mut Connection) -> Result<()> {
    let version: usize = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
    for (index, migration) in MIGRATIONS.iter().enumerate().skip(version) {
        let tx = db.transaction()?;
        tx.execute_batch(migration)?;
        tx.pragma_update(None, "user_version", index + 1)?;
        tx.commit()?;
    }
    Ok(())
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn imports_a_wav_file_as_a_track() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("My Song.wav");
        wav::write_pcm16(&source, &tone(1.5, 44_100, 2)).unwrap();
        let library = Library::open(dir.path().join("library")).unwrap();

        let track = library.import_file(&source).unwrap();

        assert_eq!(track.title, "My Song");
        assert_eq!(track.source_ref, "My Song.wav");
        assert_eq!(track.duration_ms, 1500);
        assert_eq!(library.tracks().unwrap(), vec![track.clone()]);
        let backing = library.backing(&track.id).unwrap();
        assert_eq!((backing.sample_rate, backing.channels, backing.frames()), (44_100, 2, 66_150));
    }

    #[test]
    fn rejects_a_file_that_is_not_audio() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("notes.txt");
        std::fs::write(&source, "not audio").unwrap();
        let library = Library::open(dir.path().join("library")).unwrap();

        assert!(matches!(library.import_file(&source), Err(Error::Decode(_))));
        assert!(library.tracks().unwrap().is_empty());
    }

    #[test]
    fn remembers_adjustments_across_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let id = {
            let library = Library::open(dir.path()).unwrap();
            let track = library.import_audio("Song", "song.wav", tone(0.5, 48_000, 1)).unwrap();
            library.set_adjustments(&track.id, Adjustments { semitones: -2.0, tempo: 0.9 }).unwrap();
            track.id
        };

        let library = Library::open(dir.path()).unwrap();

        assert_eq!(library.track(&id).unwrap().adjustments, Adjustments { semitones: -2.0, tempo: 0.9 });
    }

    #[test]
    fn saves_takes_newest_first_and_deletes_them_with_the_track() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library::open(dir.path()).unwrap();
        let track = library.import_audio("Song", "song.wav", tone(2.0, 48_000, 2)).unwrap();
        let adjustments = Adjustments { semitones: 3.0, tempo: 1.1 };

        let first = library
            .save_take(&track.id, NewTake { audio: tone(1.0, 48_000, 1), start_position_seconds: 0.25, adjustments })
            .unwrap();
        let second = library
            .save_take(&track.id, NewTake { audio: tone(0.5, 48_000, 1), start_position_seconds: 1.0, adjustments })
            .unwrap();

        assert_eq!((first.start_position_ms, first.duration_ms, first.adjustments), (250, 1000, adjustments));
        assert_eq!(library.takes(&track.id).unwrap(), vec![second.clone(), first.clone()]);
        assert_eq!(wav::read(library.take_path(&first)).unwrap().frames(), 48_000);

        library.delete_track(&track.id).unwrap();

        assert!(library.tracks().unwrap().is_empty());
        assert!(library.takes(&track.id).unwrap().is_empty());
        assert!(!library.take_path(&first).exists());
    }

    #[test]
    fn a_missing_track_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library::open(dir.path()).unwrap();
        let missing = TrackId("nope".into());

        assert!(matches!(library.track(&missing), Err(Error::TrackNotFound)));
        assert!(matches!(library.set_adjustments(&missing, Adjustments::default()), Err(Error::TrackNotFound)));
        assert!(matches!(library.delete_track(&missing), Err(Error::TrackNotFound)));
    }
}
