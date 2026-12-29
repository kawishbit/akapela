//! Backup and restore, in the format the Nuxt app wrote: a gzipped tar of
//! `akapela.db`, its write-ahead log folded in first, and `tracks/`, with
//! `memos/` beside them now that there are Memos. Never
//! `cache/`, which only holds what can be downloaded again; the archive
//! lists the two by name rather than the folder as a whole.
//!
//! A restore unpacks into `.restore-staging` beside the library, so moving
//! it in is a rename on the same disk, and checks it there before anything
//! is touched. The swap sets the old files aside first and puts them back
//! if any step fails, then reopens the database in place.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Component, Path};

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use rusqlite::Connection;

use super::{DATABASE_FILE, Library, connect, database};
use crate::{Error, ErrorCode, NO_DATABASE_MESSAGE, Result, migrate};

const TRACKS: &str = "tracks";
const MEMOS: &str = super::memos::MEMOS_DIRNAME;
/// The folders a backup holds, beside the database.
const FOLDERS: [&str; 2] = [TRACKS, MEMOS];
const STAGING: &str = ".restore-staging";
const SET_ASIDE: &str = ".restore-old";
/// What a restore replaces: the database and the files SQLite keeps beside it, and every Track's files.
const REPLACED: [&str; 5] = [DATABASE_FILE, "akapela.db-wal", "akapela.db-shm", TRACKS, MEMOS];

fn invalid_backup(message: impl Into<String>) -> Error {
    Error::new(ErrorCode::invalidBackup, message)
}

fn unreadable(error: io::Error) -> Error {
    invalid_backup(format!("Could not read this file as a backup archive: {error}"))
}

fn remove_if_there(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Whether an archive entry is one a backup holds: the database, or something under `tracks/` or `memos/`.
fn belongs(path: &Path) -> bool {
    let mut parts = path.components().filter(|part| !matches!(part, Component::CurDir));
    let first = match parts.next() {
        Some(Component::Normal(first)) => first.to_owned(),
        _ => return false,
    };
    let rest: Vec<Component> = parts.collect();
    if !rest.iter().all(|part| matches!(part, Component::Normal(_))) {
        return false;
    }
    (first == DATABASE_FILE && rest.is_empty()) || FOLDERS.iter().any(|folder| first == *folder)
}

impl Library {
    /// Whether there is a Track to lose, which is what makes a restore ask first.
    pub fn has_tracks(&self) -> Result<bool> {
        self.with_db(|db| db.query_row("SELECT EXISTS (SELECT 1 FROM tracks)", [], |row| row.get(0))).map_err(database)
    }

    /// Writes a backup to `to`. The database goes in while nothing else can
    /// write to it, its log folded in first so a recent change is never missing.
    pub fn write_backup(&self, to: &Path) -> Result<()> {
        let mut archive = tar::Builder::new(GzEncoder::new(BufWriter::new(File::create(to)?), Compression::default()));
        archive.follow_symlinks(false);
        {
            let db = self.db.lock().unwrap();
            db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).map_err(database)?;
            archive.append_path_with_name(self.dir.join(DATABASE_FILE), DATABASE_FILE)?;
        }
        for folder in FOLDERS {
            let path = self.dir.join(folder);
            if path.is_dir() {
                archive.append_dir_all(folder, &path)?;
            }
        }
        let mut written = archive.into_inner()?.finish()?;
        written.flush()?;
        written.into_inner().map_err(|error| error.into_error())?.sync_all()?;
        Ok(())
    }

    /// Unpacks the backup at `archive` into the staging folder and checks
    /// it: a database Akapela can read, brought up to date there. Nothing
    /// of this library changes; a file that fails leaves no staging behind.
    pub fn stage_restore(&self, archive: &Path) -> Result<()> {
        let staging = self.dir.join(STAGING);
        remove_if_there(&staging)?;
        fs::create_dir_all(&staging)?;
        let staged = unpack(archive, &staging).and_then(|()| check_staged(&staging));
        if staged.is_err() {
            let _ = fs::remove_dir_all(&staging);
        }
        staged
    }

    /// Puts what `stage_restore` staged in place of this library's database
    /// and Track files, and reopens the database. If any step fails, the
    /// library is put back as it was.
    pub fn apply_staged_restore(&self) -> Result<()> {
        let staging = self.dir.join(STAGING);
        if !staging.join(DATABASE_FILE).is_file() {
            return Err(Error::unexpected("There is no staged restore to apply."));
        }
        let aside = self.dir.join(SET_ASIDE);
        remove_if_there(&aside)?;
        fs::create_dir_all(&aside)?;

        let mut db = self.db.lock().unwrap();
        // Closed, so its files can move. Nothing else can query it meanwhile: the lock is held.
        let placeholder = Connection::open_in_memory().map_err(database)?;
        let current = std::mem::replace(&mut *db, placeholder);
        if let Err((current, error)) = current.close() {
            *db = current;
            return Err(database(error));
        }

        let migrations = migrate::migrations();
        let mut swap = Swap::default();
        let outcome = swap.run(&self.dir, &staging, &aside).and_then(|()| connect(&self.dir, &migrations));
        match outcome {
            Ok(restored) => {
                *db = restored;
                drop(db);
                let _ = fs::remove_dir_all(&aside);
                let _ = fs::remove_dir_all(&staging);
                Ok(())
            }
            Err(error) => {
                swap.undo(&self.dir, &staging, &aside);
                *db = connect(&self.dir, &migrations)?;
                Err(error)
            }
        }
    }
}

fn unpack(archive: &Path, into: &Path) -> Result<()> {
    let mut tar = tar::Archive::new(GzDecoder::new(BufReader::new(File::open(archive)?)));
    tar.set_preserve_permissions(false);
    tar.set_overwrite(true);
    for entry in tar.entries().map_err(unreadable)? {
        let mut entry = entry.map_err(unreadable)?;
        let kind = entry.header().entry_type();
        // Files and folders only: a link could point anywhere.
        if !(kind.is_file() || kind.is_dir()) {
            continue;
        }
        let path = entry.path().map_err(unreadable)?.into_owned();
        if belongs(&path) {
            entry.unpack_in(into).map_err(unreadable)?;
        }
    }
    Ok(())
}

fn check_staged(staging: &Path) -> Result<()> {
    let path = staging.join(DATABASE_FILE);
    if !path.is_file() {
        return Err(invalid_backup(NO_DATABASE_MESSAGE));
    }
    let not_akapela = |error: rusqlite::Error| invalid_backup(format!("This file is not an Akapela backup: {error}"));
    let mut db = Connection::open(&path).map_err(not_akapela)?;
    db.query_row("SELECT count(*) FROM tracks", [], |row| row.get::<_, i64>(0)).map_err(not_akapela)?;
    db.pragma_update(None, "foreign_keys", true).map_err(database)?;
    migrate::run(&mut db, &migrate::migrations()).map_err(|error| invalid_backup(error.to_string()))?;
    db.close().map_err(|(_, error)| database(error))
}

/// The renames a restore made, so they can be undone in reverse.
#[derive(Default)]
struct Swap {
    set_aside: Vec<&'static str>,
    moved_in: Vec<&'static str>,
}

impl Swap {
    fn run(&mut self, dir: &Path, staging: &Path, aside: &Path) -> Result<()> {
        for name in REPLACED {
            if dir.join(name).exists() {
                fs::rename(dir.join(name), aside.join(name))?;
                self.set_aside.push(name);
            }
        }
        for name in REPLACED {
            if staging.join(name).exists() {
                fs::rename(staging.join(name), dir.join(name))?;
                self.moved_in.push(name);
            }
        }
        Ok(())
    }

    fn undo(&self, dir: &Path, staging: &Path, aside: &Path) {
        for name in self.moved_in.iter().rev() {
            let _ = fs::rename(dir.join(name), staging.join(name));
        }
        // Whatever the reopen left beside the restored database.
        for name in REPLACED {
            if !self.set_aside.contains(&name) && !FOLDERS.contains(&name) {
                let _ = fs::remove_file(dir.join(name));
            }
        }
        for name in self.set_aside.iter().rev() {
            let _ = fs::rename(aside.join(name), dir.join(name));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BACKUP_FILE_NAME, TrackId};

    fn library() -> (tempfile::TempDir, Library) {
        let dir = tempfile::tempdir().unwrap();
        let library = Library::open(dir.path().join("library")).unwrap();
        (dir, library)
    }

    fn insert_track(library: &Library, id: &str, title: &str) {
        library
            .with_db(|db| {
                db.execute(
                    "INSERT INTO tracks (id, title, artist, duration_ms, cover_path, source_kind, source_ref,
                       import_state, created_at, updated_at)
                     VALUES (?1, ?2, NULL, NULL, 'cover.svg', 'upload', 'sine.wav', 'ready', 1000, 1000)",
                    [id, title],
                )
            })
            .unwrap();
    }

    fn titles(library: &Library) -> Vec<String> {
        let mut titles: Vec<String> = library.tracks().unwrap().into_iter().map(|track| track.title).collect();
        titles.sort();
        titles
    }

    fn backup_of(library: &Library, scratch: &Path) -> std::path::PathBuf {
        let archive = scratch.join(BACKUP_FILE_NAME);
        library.write_backup(&archive).unwrap();
        archive
    }

    #[test]
    fn restores_exactly_what_was_backed_up_replacing_what_was_there() {
        let (scratch, source) = library();
        insert_track(&source, "t1", "Track One");
        insert_track(&source, "t2", "Track Two");
        fs::create_dir_all(source.track_dir(&TrackId("t1".into()))).unwrap();
        fs::write(source.track_dir(&TrackId("t1".into())).join("backing.wav"), "bytes to move").unwrap();
        let archive = backup_of(&source, scratch.path());

        let (_target_dir, target) = library();
        insert_track(&target, "stale", "Should Be Replaced");
        fs::create_dir_all(target.track_dir(&TrackId("stale".into()))).unwrap();
        target.stage_restore(&archive).unwrap();
        target.apply_staged_restore().unwrap();

        // The same Library answers from the restored files, without reopening.
        assert_eq!(titles(&target), ["Track One", "Track Two"]);
        assert_eq!(
            fs::read_to_string(target.track_dir(&TrackId("t1".into())).join("backing.wav")).unwrap(),
            "bytes to move"
        );
        assert!(!target.track_dir(&TrackId("stale".into())).exists());
        assert!(!target.dir().join(STAGING).exists() && !target.dir().join(SET_ASIDE).exists());
        // And so does a fresh one, as after a restart.
        let dir = target.dir().to_owned();
        drop(target);
        assert_eq!(titles(&Library::open(dir).unwrap()), ["Track One", "Track Two"]);
    }

    #[test]
    fn brings_the_queue_and_a_write_still_in_the_log() {
        let (scratch, source) = library();
        insert_track(&source, "t1", "Just Written");
        source.add_to_queue(&TrackId("t1".into()), Some("Sara")).unwrap();
        let archive = backup_of(&source, scratch.path());

        let (_target_dir, target) = library();
        target.stage_restore(&archive).unwrap();
        target.apply_staged_restore().unwrap();
        assert_eq!(titles(&target), ["Just Written"]);
        let queue = target.list_queue().unwrap();
        assert_eq!(queue.len(), 1);
        assert_eq!(queue[0].singer_name.as_deref(), Some("Sara"));
    }

    #[test]
    fn leaves_cache_out_of_the_backup_and_alone_on_restore() {
        let (scratch, source) = library();
        insert_track(&source, "t1", "Track One");
        fs::create_dir_all(source.models_dir()).unwrap();
        fs::write(source.models_dir().join("model.onnx"), "weights").unwrap();
        let archive = backup_of(&source, scratch.path());

        let (_target_dir, target) = library();
        fs::create_dir_all(target.models_dir()).unwrap();
        fs::write(target.models_dir().join("mine.onnx"), "kept").unwrap();
        target.stage_restore(&archive).unwrap();
        target.apply_staged_restore().unwrap();
        assert!(!target.models_dir().join("model.onnx").exists());
        assert!(target.models_dir().join("mine.onnx").exists());
    }

    #[test]
    fn refuses_a_file_that_is_not_an_archive_and_changes_nothing() {
        let (scratch, target) = library();
        insert_track(&target, "t1", "Mine");
        let bogus = scratch.path().join("not-a-backup.tar.gz");
        fs::write(&bogus, "this is plainly not a tar.gz file").unwrap();
        let error = target.stage_restore(&bogus).unwrap_err();
        assert_eq!(error.code(), ErrorCode::invalidBackup);
        assert!(!target.dir().join(STAGING).exists());
        assert_eq!(titles(&target), ["Mine"]);
    }

    #[test]
    fn refuses_an_archive_with_no_database_or_a_database_that_is_not_akapelas() {
        let (scratch, target) = library();
        let tracks_only = scratch.path().join("tracks-only.tar.gz");
        {
            let mut archive =
                tar::Builder::new(GzEncoder::new(File::create(&tracks_only).unwrap(), Compression::default()));
            let mut header = tar::Header::new_gnu();
            header.set_size(5);
            header.set_cksum();
            archive.append_data(&mut header, "tracks/t1/backing.wav", &b"audio"[..]).unwrap();
            archive.into_inner().unwrap().finish().unwrap();
        }
        let error = target.stage_restore(&tracks_only).unwrap_err();
        assert_eq!(error.code(), ErrorCode::invalidBackup);
        assert!(error.to_string().contains("no database"), "{error}");

        let not_sqlite = scratch.path().join("not-sqlite.tar.gz");
        {
            let mut archive =
                tar::Builder::new(GzEncoder::new(File::create(&not_sqlite).unwrap(), Compression::default()));
            let mut header = tar::Header::new_gnu();
            header.set_size(9);
            header.set_cksum();
            archive.append_data(&mut header, DATABASE_FILE, &b"not a db!"[..]).unwrap();
            archive.into_inner().unwrap().finish().unwrap();
        }
        assert_eq!(target.stage_restore(&not_sqlite).unwrap_err().code(), ErrorCode::invalidBackup);
        assert!(!target.dir().join(STAGING).exists());
    }

    #[test]
    fn unpacks_only_what_a_backup_holds() {
        let (scratch, source) = library();
        insert_track(&source, "t1", "Track One");
        let archive = scratch.path().join("with-extras.tar.gz");
        {
            let mut builder =
                tar::Builder::new(GzEncoder::new(File::create(&archive).unwrap(), Compression::default()));
            source.with_db(|db| db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))).unwrap();
            builder.append_path_with_name(source.dir().join(DATABASE_FILE), "./akapela.db").unwrap();
            for (name, body) in [("cache/models/x.onnx", &b"model"[..]), ("notes.txt", &b"hello"[..])] {
                let mut header = tar::Header::new_gnu();
                header.set_size(body.len() as u64);
                header.set_cksum();
                builder.append_data(&mut header, name, body).unwrap();
            }
            builder.into_inner().unwrap().finish().unwrap();
        }
        let (_target_dir, target) = library();
        target.stage_restore(&archive).unwrap();
        let staging = target.dir().join(STAGING);
        assert!(staging.join(DATABASE_FILE).is_file());
        assert!(!staging.join("cache").exists() && !staging.join("notes.txt").exists());
        target.apply_staged_restore().unwrap();
        assert_eq!(titles(&target), ["Track One"]);
    }

    #[test]
    fn knows_whether_there_is_anything_to_lose() {
        let (_dir, library) = library();
        assert!(!library.has_tracks().unwrap());
        insert_track(&library, "t1", "A Track");
        assert!(library.has_tracks().unwrap());
    }

    #[test]
    fn only_a_backups_own_paths_belong() {
        assert!(belongs(Path::new("akapela.db")));
        assert!(belongs(Path::new("./akapela.db")));
        assert!(belongs(Path::new("tracks/t1/backing.wav")));
        assert!(belongs(Path::new("tracks")));
        assert!(!belongs(Path::new("akapela.db/x")));
        assert!(belongs(Path::new("memos/m1/memo.wav")));
        assert!(!belongs(Path::new("cache/models/x.onnx")));
        assert!(!belongs(Path::new("tracks/../../escape")));
        assert!(!belongs(Path::new("/tracks/t1")));
    }
}
