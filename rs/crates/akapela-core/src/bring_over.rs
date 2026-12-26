//! The one-time move from a Nuxt install, which never writes to the original.
//!
//! The App brings a Nuxt-era library over into its own library: it copies
//! the database files and `tracks/` into a staging folder next to the new
//! library, folds the write-ahead log into the copy, runs the remaining
//! migrations there, and only then renames the staging folder into place. An
//! interrupted copy leaves only the staging folder, which the next attempt
//! starts over.
//!
//! The Server upgrades its library where it is, so before migrating it, it
//! copies the database aside.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};

use crate::library::now_ms;
use crate::{DATABASE_FILE, Library};
use crate::{Error, Result, migrate};

/// The database and the files SQLite keeps beside it in WAL mode.
const DATABASE_FILES: [&str; 3] = [DATABASE_FILE, "akapela.db-wal", "akapela.db-shm"];

/// Where a Nuxt-era library might be, most likely first: the folder the
/// Desktop App was told to use, its default, then `./data`. Only folders
/// that hold a database count.
pub fn nuxt_libraries(desktop_user_data: &Path, working_dir: &Path) -> Vec<PathBuf> {
    let chosen = fs::read_to_string(desktop_user_data.join("desktop.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|config| config.get("libraryDir")?.as_str().map(PathBuf::from));
    let mut found: Vec<PathBuf> = Vec::new();
    for dir in chosen.into_iter().chain([desktop_user_data.join("data"), working_dir.join("data")]) {
        if dir.join(DATABASE_FILE).is_file() && !found.contains(&dir) {
            found.push(dir);
        }
    }
    found
}

/// Copies the library in `from` into `to`, which must not hold a library
/// yet, and upgrades the copy. `from` is only read.
pub fn bring_over(from: &Path, to: &Path) -> Result<Library> {
    if !from.join(DATABASE_FILE).is_file() {
        return Err(Error::unexpected(format!("There is no library in {}", from.display())));
    }
    if to.join(DATABASE_FILE).exists() {
        return Err(Error::unexpected(format!("There is already a library in {}", to.display())));
    }
    let staging = staging_dir(to);
    let failed = |what: &str, error: io::Error| Error::unexpected(format!("Could not {what}: {error}"));

    // Whatever an interrupted attempt left behind starts over.
    if staging.exists() {
        fs::remove_dir_all(&staging).map_err(|e| failed(&format!("clear {}", staging.display()), e))?;
    }
    fs::create_dir_all(&staging).map_err(|e| failed(&format!("create {}", staging.display()), e))?;

    copy_database(from, &staging)?;
    checkpoint(&staging.join(DATABASE_FILE))?;
    let tracks = from.join("tracks");
    if tracks.is_dir() {
        copy_dir(&tracks, &staging.join("tracks")).map_err(|e| failed("copy the Tracks", e))?;
    }
    // Upgrade the copy before it takes the library's place.
    drop(Library::open(&staging)?);

    if to.exists() {
        // Only an empty folder may be replaced.
        fs::remove_dir(to).map_err(|e| failed(&format!("use {}, which is not empty", to.display()), e))?;
    }
    fs::rename(&staging, to).map_err(|e| failed(&format!("move the copy into {}", to.display()), e))?;
    Library::open(to)
}

/// Before the Server migrates the library in `dir`, copies its database into
/// `dir/backups/` and says where; nothing when there is no database or it is
/// already up to date.
pub fn copy_aside_before_migrating(dir: &Path) -> Result<Option<PathBuf>> {
    let database = dir.join(DATABASE_FILE);
    if !database.is_file() {
        return Ok(None);
    }
    let db = Connection::open_with_flags(&database, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|error| Error::unexpected(format!("Could not read the library: {error}")))?;
    let pending = migrate::pending(&db)?;
    drop(db);
    if pending == 0 {
        return Ok(None);
    }
    let aside = dir.join("backups").join(format!("before-upgrade-{}", now_ms()));
    fs::create_dir_all(&aside)
        .map_err(|error| Error::unexpected(format!("Could not create {}: {error}", aside.display())))?;
    copy_database(dir, &aside)?;
    Ok(Some(aside))
}

fn staging_dir(to: &Path) -> PathBuf {
    let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "library".into());
    to.with_file_name(format!("{name}.bringing-over"))
}

fn copy_database(from: &Path, to: &Path) -> Result<()> {
    for name in DATABASE_FILES {
        let source = from.join(name);
        if source.is_file() {
            fs::copy(&source, to.join(name))
                .map_err(|error| Error::unexpected(format!("Could not copy {}: {error}", source.display())))?;
        }
    }
    Ok(())
}

/// Folds the write-ahead log into the copied database, so the copy stands on its own.
fn checkpoint(database: &Path) -> Result<()> {
    let failed = |error: rusqlite::Error| Error::unexpected(format!("Could not read the copied library: {error}"));
    let db = Connection::open(database).map_err(failed)?;
    db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).map_err(failed)?;
    Ok(())
}

fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
