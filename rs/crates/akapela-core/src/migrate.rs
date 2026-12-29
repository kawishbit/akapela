//! The schema history, taken over from the Nuxt app with its bookkeeping:
//! drizzle's `__drizzle_migrations` table is read and written the way
//! drizzle's SQLite migrator does, so an `akapela.db` the Nuxt app made opens
//! and upgrades here unchanged, and a new migration simply continues the list.
//!
//! A migration runs when its journal time is later than the newest one the
//! database has applied. All pending ones run in one transaction, statement
//! by statement on `--> statement-breakpoint`, and each is recorded with the
//! SHA-256 of its file and its journal time.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::{Error, Result};

pub struct Migration {
    pub tag: &'static str,
    /// The journal's `when`: milliseconds since the Unix epoch.
    pub when: i64,
    pub sql: &'static str,
}

impl Migration {
    pub fn hash(&self) -> String {
        Sha256::digest(self.sql.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
    }

    pub fn statements(&self) -> impl Iterator<Item = &'static str> {
        self.sql.split("--> statement-breakpoint")
    }
}

macro_rules! migration_files {
    ($($tag:literal),* $(,)?) => {
        const FILES: &[(&str, &str)] = &[$(($tag, include_str!(concat!("../migrations/", $tag, ".sql"))),)*];
    };
}

// Append only: a shipped migration is never edited.
migration_files!(
    "0000_jobs",
    "0001_tracks",
    "0002_adjustments",
    "0003_song_and_lyrics",
    "0004_lyrics_provider_and_settings",
    "0005_takes",
    "0006_mixes",
    "0007_job_trace_parent",
    "0008_separation_state",
    "0009_backing_source",
    "0010_reverb_and_lowpass",
    "0011_chilly_norman_osborn",
    "0012_lovely_satana",
    "0013_magical_pet_avengers",
    "0014_effects_target",
    "0015_absurd_makkari",
    "0016_track_edits",
    "0017_queue_entries",
    "0018_separation_cpu_cores",
    "0019_separation_models",
    "0020_audio_format",
    "0021_hardware_acceleration",
    "0022_job_error_codes",
    "0023_playlist_import_label",
    "0024_stem_levels",
    "0025_playlist_import_separate",
    "0026_memos",
);

const JOURNAL: &str = include_str!("../migrations/meta/_journal.json");

#[derive(Deserialize)]
struct Journal {
    entries: Vec<JournalEntry>,
}

#[derive(Deserialize)]
struct JournalEntry {
    tag: String,
    when: i64,
}

/// Every migration, oldest first, as the journal lists them.
pub fn migrations() -> Vec<Migration> {
    let journal: Journal = serde_json::from_str(JOURNAL).expect("the embedded journal is valid");
    assert_eq!(journal.entries.len(), FILES.len(), "every journal entry has its file listed above");
    journal
        .entries
        .iter()
        .zip(FILES)
        .map(|(entry, (tag, sql))| {
            assert_eq!(&entry.tag, tag, "the files are listed in journal order");
            Migration { tag, when: entry.when, sql }
        })
        .collect()
}

/// Applies every pending migration.
pub fn migrate(db: &mut Connection) -> Result<()> {
    run(db, &migrations())
}

/// Applies the pending migrations from `list`, which must be oldest first.
pub fn run(db: &mut Connection, list: &[Migration]) -> Result<()> {
    let failed = |error: rusqlite::Error| Error::unexpected(format!("Could not upgrade the library: {error}"));
    // Spelled as drizzle spells it, so the schema reads the same as a Nuxt install's.
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS \"__drizzle_migrations\" (\n\t\t\t\tid SERIAL PRIMARY KEY,\n\t\t\t\thash text NOT NULL,\n\t\t\t\tcreated_at numeric\n\t\t\t)",
    )
    .map_err(failed)?;
    let last = last_applied(db).map_err(failed)?;
    let pending: Vec<&Migration> = list.iter().filter(|m| last.is_none_or(|last| last < m.when)).collect();
    if pending.is_empty() {
        return Ok(());
    }
    let tx = db.transaction().map_err(failed)?;
    for migration in pending {
        for statement in migration.statements() {
            tx.execute_batch(statement).map_err(|error| {
                Error::unexpected(format!("Could not upgrade the library at {}: {error}", migration.tag))
            })?;
        }
        tx.execute(
            "INSERT INTO \"__drizzle_migrations\" (\"hash\", \"created_at\") VALUES (?1, ?2)",
            params![migration.hash(), migration.when],
        )
        .map_err(failed)?;
    }
    tx.commit().map_err(failed)
}

/// When the newest migration recorded in `db` was written, if any.
fn last_applied(db: &Connection) -> rusqlite::Result<Option<i64>> {
    let recorded: bool = db.query_row(
        "SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = '__drizzle_migrations'",
        [],
        |row| row.get(0),
    )?;
    if !recorded {
        return Ok(None);
    }
    Ok(db
        .query_row("SELECT created_at FROM \"__drizzle_migrations\" ORDER BY created_at DESC LIMIT 1", [], |row| {
            row.get::<_, Option<f64>>(0)
        })
        .optional()?
        .flatten()
        .map(|when| when as i64))
}

/// How many migrations `db` is still missing.
pub fn pending(db: &Connection) -> Result<usize> {
    let last = last_applied(db).map_err(|error| Error::unexpected(format!("Could not read the library: {error}")))?;
    Ok(migrations().iter().filter(|m| last.is_none_or(|last| last < m.when)).count())
}

/// The migrations up to, not including, `tag`: the history as it stood
/// before it, for upgrade tests.
#[cfg(test)]
pub(crate) fn before(tag: &str) -> Vec<Migration> {
    migrations().into_iter().take_while(|m| m.tag != tag).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_history_continues_the_nuxt_apps() {
        let list = migrations();
        assert_eq!(list.len(), 27);
        assert!(list.windows(2).all(|pair| pair[0].when < pair[1].when));
        // While the Nuxt app still lives beside this crate, its migrations are
        // the source of truth for the history it has, and these copies must
        // not drift from them. What comes after (Memos) is this crate's own.
        let nuxt = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../server/db/migrations");
        if nuxt.exists() {
            let journal = std::fs::read_to_string(nuxt.join("meta/_journal.json")).unwrap();
            let theirs: Journal = serde_json::from_str(&journal).unwrap();
            assert!(!theirs.entries.is_empty() && theirs.entries.len() < list.len());
            for (entry, migration) in theirs.entries.iter().zip(&list) {
                assert_eq!((entry.tag.as_str(), entry.when), (migration.tag, migration.when));
                let sql = std::fs::read_to_string(nuxt.join(format!("{}.sql", migration.tag))).unwrap();
                assert_eq!(sql.replace("\r\n", "\n"), migration.sql.replace("\r\n", "\n"), "{}", migration.tag);
            }
        }
    }

    #[test]
    fn migrating_twice_changes_nothing_and_records_drizzles_rows() {
        let mut db = Connection::open_in_memory().unwrap();
        db.pragma_update(None, "foreign_keys", true).unwrap();
        migrate(&mut db).unwrap();
        migrate(&mut db).unwrap();
        let rows: Vec<(String, i64)> = db
            .prepare("SELECT hash, created_at FROM __drizzle_migrations ORDER BY created_at")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let expected: Vec<(String, i64)> = migrations().iter().map(|m| (m.hash(), m.when)).collect();
        assert_eq!(rows, expected);
    }

    #[test]
    fn a_partly_migrated_library_gets_only_what_it_is_missing() {
        let mut db = Connection::open_in_memory().unwrap();
        run(&mut db, &before("0017_queue_entries")).unwrap();
        let has_queue = |db: &Connection| {
            db.query_row("SELECT count(*) FROM sqlite_master WHERE name = 'queue_entries'", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap()
                == 1
        };
        assert!(!has_queue(&db));
        migrate(&mut db).unwrap();
        assert!(has_queue(&db));
        let count: i64 = db.query_row("SELECT count(*) FROM __drizzle_migrations", [], |row| row.get(0)).unwrap();
        assert_eq!(count, migrations().len() as i64);
    }
}
