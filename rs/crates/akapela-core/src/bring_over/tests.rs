use std::collections::BTreeMap;

use sha2::{Digest, Sha256};

use super::*;
use crate::{TrackId, migrate};

const NUXT_DB: &[u8] = include_bytes!("../../fixtures/nuxt-akapela.db");

/// Every file under `dir`, by relative path, with its hash.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, String> {
    fn walk(root: &Path, dir: &Path, into: &mut BTreeMap<PathBuf, String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, into);
            } else {
                let hash = format!("{:x}", Sha256::digest(fs::read(&path).unwrap()));
                into.insert(path.strip_prefix(root).unwrap().to_path_buf(), hash);
            }
        }
    }
    let mut files = BTreeMap::new();
    walk(dir, dir, &mut files);
    files
}

/// A Nuxt library: today's database, with a Backing Track and a Take on disk.
fn nuxt_install() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(DATABASE_FILE), NUXT_DB).unwrap();
    let track = dir.path().join("tracks/track-ready");
    fs::create_dir_all(track.join("takes")).unwrap();
    fs::write(track.join("backing.wav"), b"backing").unwrap();
    fs::write(track.join("takes/take-1.wav"), b"take").unwrap();
    dir
}

#[test]
fn bringing_over_copies_everything_and_leaves_the_original_as_it_was() {
    let from = nuxt_install();
    let before = snapshot(from.path());
    let root = tempfile::tempdir().unwrap();
    let to = root.path().join("library");

    let library = bring_over(from.path(), &to).unwrap();

    let original = Library::open(nuxt_install().path().to_path_buf()).unwrap();
    assert_eq!(library.tracks().unwrap(), original.tracks().unwrap());
    let ready = TrackId("track-ready".into());
    assert_eq!(library.takes(&ready).unwrap(), original.takes(&ready).unwrap());
    for take in library.takes(&ready).unwrap() {
        assert_eq!(library.mixes(&take.id).unwrap(), original.mixes(&take.id).unwrap());
    }
    assert_eq!(fs::read(to.join("tracks/track-ready/backing.wav")).unwrap(), b"backing");
    assert_eq!(fs::read(to.join("tracks/track-ready/takes/take-1.wav")).unwrap(), b"take");
    assert!(!staging_dir(&to).exists());
    assert_eq!(snapshot(from.path()), before);
}

#[test]
fn changes_still_in_the_write_ahead_log_come_along() {
    let from = nuxt_install();
    // A Nuxt server still running: its last write sits in the log.
    let nuxt = Connection::open(from.path().join(DATABASE_FILE)).unwrap();
    nuxt.execute_batch("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;").unwrap();
    nuxt.execute("UPDATE tracks SET title = 'Sung last night' WHERE id = 'track-ready'", []).unwrap();
    assert!(from.path().join("akapela.db-wal").exists());
    let before = snapshot(from.path());
    let root = tempfile::tempdir().unwrap();
    let to = root.path().join("library");

    let library = bring_over(from.path(), &to).unwrap();

    assert_eq!(library.track(&TrackId("track-ready".into())).unwrap().title, "Sung last night");
    assert_eq!(snapshot(from.path()), before);
}

#[test]
fn an_interrupted_copy_starts_over() {
    let from = nuxt_install();
    let root = tempfile::tempdir().unwrap();
    let to = root.path().join("library");
    // What a copy cut short leaves: part of the files, and no library.
    let staging = staging_dir(&to);
    fs::create_dir_all(staging.join("tracks/track-ready")).unwrap();
    fs::write(staging.join(DATABASE_FILE), &NUXT_DB[..4096]).unwrap();
    fs::write(staging.join("tracks/track-ready/backing.wav"), b"back").unwrap();

    let library = bring_over(from.path(), &to).unwrap();

    assert_eq!(library.tracks().unwrap().len(), 2);
    assert_eq!(fs::read(to.join("tracks/track-ready/backing.wav")).unwrap(), b"backing");
}

#[test]
fn an_existing_library_is_never_replaced() {
    let from = nuxt_install();
    let to = tempfile::tempdir().unwrap();
    drop(Library::open(to.path()).unwrap());
    let before = snapshot(to.path());

    assert!(bring_over(from.path(), to.path()).is_err());
    assert_eq!(snapshot(to.path()), before);
}

#[test]
fn a_failed_copy_says_what_went_wrong_and_changes_nothing() {
    let from = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let Err(error) = bring_over(from.path(), &root.path().join("library")) else { panic!("brought over nothing") };
    assert!(error.to_string().contains("There is no library in"), "{error}");
    assert!(!root.path().join("library").exists());
}

#[test]
fn nuxt_libraries_are_found_where_the_desktop_app_kept_them() {
    let user_data = tempfile::tempdir().unwrap();
    let working = tempfile::tempdir().unwrap();
    let chosen = nuxt_install();
    fs::create_dir_all(user_data.path().join("data")).unwrap();
    fs::write(user_data.path().join("data").join(DATABASE_FILE), NUXT_DB).unwrap();
    fs::create_dir_all(working.path().join("data")).unwrap();

    assert_eq!(nuxt_libraries(user_data.path(), working.path()), [user_data.path().join("data")]);

    let config = serde_json::json!({ "libraryDir": chosen.path() });
    fs::write(user_data.path().join("desktop.json"), config.to_string()).unwrap();
    assert_eq!(
        nuxt_libraries(user_data.path(), working.path()),
        [chosen.path().to_path_buf(), user_data.path().join("data")]
    );
}

#[test]
fn the_server_copies_an_old_database_aside_before_upgrading_it() {
    let dir = tempfile::tempdir().unwrap();
    {
        let mut db = Connection::open(dir.path().join(DATABASE_FILE)).unwrap();
        migrate::run(&mut db, &migrate::before("0025_playlist_import_separate")).unwrap();
    }
    let old = fs::read(dir.path().join(DATABASE_FILE)).unwrap();

    let aside = copy_aside_before_migrating(dir.path()).unwrap().expect("a copy");
    assert!(aside.starts_with(dir.path().join("backups")));
    assert_eq!(fs::read(aside.join(DATABASE_FILE)).unwrap(), old);

    drop(Library::open(dir.path()).unwrap());
    assert_eq!(copy_aside_before_migrating(dir.path()).unwrap(), None);
    assert_eq!(copy_aside_before_migrating(tempfile::tempdir().unwrap().path()).unwrap(), None);
}
