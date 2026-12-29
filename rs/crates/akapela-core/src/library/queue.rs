//! The Queue: one per install, shared by every device using it. Every change
//! to an entry's `position` happens inside one transaction here, so two
//! phones acting at once never leave the order half-applied; the worst they
//! do is last-write-wins, which the next poll corrects on the loser's screen.

use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};

use super::{Library, database, new_id, now_ms, track_not_found};
use crate::{
    Error, ErrorCode, ImportState, JobState, QueueEntryWithTrack, QueueTrack, Result, SeparationState, TrackId,
    normalize_singer_name,
};

const SELECT_ENTRIES: &str = "
    SELECT q.id, q.track_id, q.singer_name, q.position, q.created_at,
        t.title, t.artist, t.updated_at, t.import_state, t.separation_state,
        j.id, j.state, j.progress
    FROM queue_entries q
    JOIN tracks t ON t.id = q.track_id
    LEFT JOIN jobs j ON j.id = (
        SELECT id FROM jobs WHERE target_id = t.id AND type = 'separate'
        ORDER BY created_at DESC, rowid DESC LIMIT 1
    )";

fn entry(row: &Row) -> rusqlite::Result<QueueEntryWithTrack> {
    let text = |index: usize| -> rusqlite::Result<String> { row.get(index) };
    let import_state = ImportState::parse(&text(8)?).unwrap_or(ImportState::Failed);
    let separation_state = SeparationState::parse(&text(9)?).unwrap_or(SeparationState::None);
    let job_state = row.get::<_, Option<String>>(11)?.as_deref().and_then(JobState::parse);
    let separation_progress = (separation_state == SeparationState::Separating)
        .then(|| if job_state == Some(JobState::Running) { row.get::<_, Option<f64>>(12) } else { Ok(Some(0.0)) })
        .transpose()?
        .map(|progress| progress.unwrap_or(0.0));
    let track_id = TrackId(text(1)?);
    Ok(QueueEntryWithTrack {
        id: text(0)?,
        singer_name: row.get(2)?,
        position: row.get(3)?,
        created_at: row.get(4)?,
        track: QueueTrack {
            id: track_id.clone(),
            title: text(5)?,
            artist: row.get(6)?,
            updated_at: row.get(7)?,
            import_state,
            separation_state,
            separation_progress,
            separation_job_id: row.get(10)?,
        },
        track_id,
    })
}

fn entry_gone() -> Error {
    Error::new(ErrorCode::queueEntryGone, "That entry is no longer in the Queue")
}

fn get_entry(db: &Connection, id: &str) -> Result<Option<QueueEntryWithTrack>> {
    db.query_row(&format!("{SELECT_ENTRIES} WHERE q.id = ?1"), [id], entry).optional().map_err(database)
}

/// Entry ids, first up first.
fn current_order(db: &Connection) -> Result<Vec<String>> {
    let mut statement = db.prepare("SELECT id FROM queue_entries ORDER BY position, created_at").map_err(database)?;
    let ids = statement.query_map([], |row| row.get(0)).map_err(database)?;
    ids.collect::<rusqlite::Result<_>>().map_err(database)
}

/// Writes `order` back as positions 0, 1, 2, …; inside a transaction.
fn renumber(db: &Connection, order: &[String]) -> Result<()> {
    let mut set =
        db.prepare("UPDATE queue_entries SET position = ?1 WHERE id = ?2 AND position != ?1").map_err(database)?;
    for (index, id) in order.iter().enumerate() {
        set.execute(params![index as i64, id]).map_err(database)?;
    }
    Ok(())
}

/// Runs `work` in one immediate transaction, committed when it succeeds.
fn in_transaction<T>(db: &Connection, work: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate).map_err(database)?;
    let done = work(&tx)?;
    tx.commit().map_err(database)?;
    Ok(done)
}

impl Library {
    /// Every entry, first up first, each with what its row renders.
    pub fn list_queue(&self) -> Result<Vec<QueueEntryWithTrack>> {
        self.with_db(|db| {
            let mut statement =
                db.prepare(&format!("{SELECT_ENTRIES} ORDER BY q.position, q.created_at")).map_err(database)?;
            let rows = statement.query_map([], entry).map_err(database)?;
            rows.collect::<rusqlite::Result<_>>().map_err(database)
        })
    }

    pub fn queue_entry(&self, id: &str) -> Result<QueueEntryWithTrack> {
        self.with_db(|db| get_entry(db, id))?.ok_or_else(entry_gone)
    }

    /// Appends an entry at the end. "Last + 1" is read and written in one
    /// transaction, so two devices adding at once never share a position. A
    /// Track that is separating can be queued, its entry saying how far along
    /// it is; one that has not imported cannot be sung at all.
    pub fn add_to_queue(&self, track_id: &TrackId, singer_name: Option<&str>) -> Result<QueueEntryWithTrack> {
        let track = self.track(track_id)?;
        if track.import_state != ImportState::Ready {
            return Err(Error::new(ErrorCode::trackNotImported, "A Track can be queued once it has imported"));
        }
        let id = new_id();
        let name = normalize_singer_name(singer_name);
        self.with_db(|db| {
            in_transaction(db, |db| {
                let next: i64 = db
                    .query_row("SELECT coalesce(max(position) + 1, 0) FROM queue_entries", [], |row| row.get(0))
                    .map_err(database)?;
                let added = db.execute(
                    "INSERT INTO queue_entries (id, track_id, singer_name, position, created_at)
                     SELECT ?1, id, ?3, ?4, ?5 FROM tracks WHERE id = ?2",
                    params![id, track_id.0, name, next, now_ms()],
                );
                // Deleted in the moment since it was read.
                if added.map_err(database)? == 0 { Err(track_not_found()) } else { Ok(()) }
            })?;
            get_entry(db, &id)
        })?
        .ok_or_else(entry_gone)
    }

    /// Takes one entry out, closing the gap it leaves.
    pub fn remove_from_queue(&self, id: &str) -> Result<()> {
        self.with_db(|db| {
            in_transaction(db, |db| {
                if db.execute("DELETE FROM queue_entries WHERE id = ?1", [id]).map_err(database)? == 0 {
                    return Err(entry_gone());
                }
                renumber(db, &current_order(db)?)
            })
        })
    }

    /// Empties the Queue. Answers how many entries went.
    pub fn clear_queue(&self) -> Result<usize> {
        self.with_db(|db| db.execute("DELETE FROM queue_entries", []).map_err(database))
    }

    /// Moves an entry to `index`, clamped to the Queue, and rewrites every
    /// position in one transaction, so the order is never half-applied.
    pub fn move_queue_entry(&self, id: &str, index: i64) -> Result<QueueEntryWithTrack> {
        self.with_db(|db| {
            in_transaction(db, |db| {
                let mut order = current_order(db)?;
                let from = order.iter().position(|candidate| candidate == id).ok_or_else(entry_gone)?;
                let moved = order.remove(from);
                order.insert(index.clamp(0, order.len() as i64) as usize, moved);
                renumber(db, &order)
            })?;
            get_entry(db, id)
        })?
        .ok_or_else(entry_gone)
    }

    /// Changes who is singing an entry, for the typo or the person who
    /// arrived. Blank clears it.
    pub fn rename_queue_entry(&self, id: &str, singer_name: Option<&str>) -> Result<QueueEntryWithTrack> {
        let name = normalize_singer_name(singer_name);
        self.with_db(|db| {
            let changed = db
                .execute("UPDATE queue_entries SET singer_name = ?1 WHERE id = ?2", params![name, id])
                .map_err(database)?;
            if changed == 0 { Ok(None) } else { get_entry(db, id) }
        })?
        .ok_or_else(entry_gone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> (tempfile::TempDir, Library) {
        let dir = tempfile::tempdir().unwrap();
        let library = Library::open(dir.path()).unwrap();
        (dir, library)
    }

    /// A Track as if its import had finished; nothing here needs its audio.
    fn ready_track(library: &Library) -> TrackId {
        let id = library.start_upload("Creep.mp3", b"not audio").unwrap().track.id;
        library.with_db(|db| db.execute("UPDATE tracks SET import_state = 'ready' WHERE id = ?1", [&id.0]).unwrap());
        id
    }

    fn names(library: &Library) -> Vec<Option<String>> {
        library.list_queue().unwrap().into_iter().map(|entry| entry.singer_name).collect()
    }

    #[test]
    fn says_how_far_a_queued_tracks_separation_has_got() {
        let (_dir, library) = library();
        let track = ready_track(&library);
        library.add_to_queue(&track, Some("Sara")).unwrap();
        assert_eq!(library.list_queue().unwrap()[0].track.separation_progress, None);

        let job = library.start_separation(&track, Default::default(), None).unwrap();
        let waiting = &library.list_queue().unwrap()[0];
        assert_eq!(waiting.track.separation_state, SeparationState::Separating);
        assert_eq!(waiting.track.separation_progress, Some(0.0));
        assert_eq!(waiting.track.separation_job_id.as_deref(), Some(job.id.as_str()));

        library.with_db(|db| {
            db.execute("UPDATE jobs SET state = 'running', progress = 42 WHERE id = ?1", [&job.id]).unwrap();
        });
        assert_eq!(library.list_queue().unwrap()[0].track.separation_progress, Some(42.0));
    }

    #[test]
    fn keeps_a_contiguous_order_after_many_moves_and_removals() {
        let (_dir, library) = library();
        let track = ready_track(&library);
        let ids: Vec<String> = ["A", "B", "C", "D", "E", "F"]
            .iter()
            .map(|name| library.add_to_queue(&track, Some(name)).unwrap().id)
            .collect();
        let mut seed: u64 = 7;
        let mut random = || {
            seed = seed * 16807 % 2147483647;
            seed as f64 / 2147483647.0
        };
        for _ in 0..100 {
            let id = &ids[(random() * ids.len() as f64) as usize];
            library.move_queue_entry(id, (random() * ids.len() as f64) as i64).unwrap();
        }
        let positions: Vec<i64> = library.list_queue().unwrap().iter().map(|entry| entry.position).collect();
        assert_eq!(positions, [0, 1, 2, 3, 4, 5]);
        let mut sorted = names(&library);
        sorted.sort();
        assert_eq!(sorted, ["A", "B", "C", "D", "E", "F"].map(|name| Some(name.to_owned())));

        library.remove_from_queue(&ids[2]).unwrap();
        let positions: Vec<i64> = library.list_queue().unwrap().iter().map(|entry| entry.position).collect();
        assert_eq!(positions, [0, 1, 2, 3, 4]);
    }
}
