//! A Playlist Import in the Library: the checklist's states, the Tracks it
//! creates, and what each of them gets once imported. The playlist itself is
//! not kept: its Jobs remember only its name and whether to separate, as
//! their label.

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use super::tracks::{NewImport, insert_import};
use super::{Library, database, new_id, now_ms};
use crate::jobs::JobContext;
use crate::{
    Error, ErrorCode, LyricsProviderName, Playlist, PlaylistImportLabel, PlaylistLink, PlaylistPreview,
    PlaylistService, PlaylistSong, PreviewSong, PreviewSongState, Result, SEPARATION_SAMPLES, SeparationModel,
    SeparationSample, SeparationState, Services, SkippedSong, SongGuess, SongProviderIds, SongSearchQuery, SourceKind,
    StartedPlaylistImport, TrackId, TrackSong, canonical_youtube_url, lyrics_search_title, separation_ms_per_audio_ms,
    youtube_placeholder_title,
};

/// How long the Lyrics Provider is given before the Track goes on without Lyrics.
const LYRICS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// The first Track a YouTube video is already the Source of.
fn track_with_source(db: &Connection, video_id: &str) -> Result<Option<String>> {
    db.query_row(
        "SELECT id FROM tracks WHERE source_kind = 'youtube' AND source_ref = ?1 ORDER BY created_at, rowid LIMIT 1",
        [canonical_youtube_url(video_id)],
        |row| row.get(0),
    )
    .optional()
    .map_err(database)
}

/// The first Track with this Song: the same artist and title, once trimmed.
fn track_with_song(db: &Connection, artist: &str, title: &str) -> Result<Option<String>> {
    db.query_row(
        "SELECT id FROM tracks WHERE coalesce(song_artist, '') = ?1 AND song_title = ?2 ORDER BY created_at, rowid LIMIT 1",
        params![artist.trim(), title.trim()],
        |row| row.get(0),
    )
    .optional()
    .map_err(database)
}

/// What makes an entry the same as another, which is what decides it is
/// already in the Library: from Spotify, its Song; from YouTube, its video,
/// since a video's channel and title are not a Song. Answers the key and the
/// Track that already has it.
fn same_as(db: &Connection, link: &PlaylistLink, song: &PlaylistSong) -> Result<(String, Option<String>)> {
    Ok(match link.service {
        PlaylistService::Youtube => (song.service_id.clone(), track_with_source(db, &song.service_id)?),
        PlaylistService::Spotify => (
            format!("{}\u{0}{}", song.artist.trim(), song.title.trim()),
            track_with_song(db, &song.artist, &song.title)?,
        ),
    })
}

impl Library {
    /// This install's latest succeeded Separations with one Separation Model,
    /// newest first. A Job from before there was a choice ran the default
    /// model, and counts as it.
    pub fn recent_separations(&self, model: SeparationModel) -> Result<Vec<SeparationSample>> {
        self.with_db(|db| {
            let mut statement = db.prepare(
                "SELECT j.finished_at - j.started_at, t.duration_ms
                 FROM jobs j JOIN tracks t ON t.id = j.target_id
                 WHERE j.type = 'separate' AND j.state = 'succeeded'
                   AND coalesce(j.separation_model, ?1) = ?2
                   AND j.started_at IS NOT NULL AND j.finished_at IS NOT NULL AND t.duration_ms IS NOT NULL
                 ORDER BY j.finished_at DESC, j.rowid DESC
                 LIMIT ?3",
            )?;
            let rows = statement.query_map(
                params![SeparationModel::default().as_str(), model.as_str(), SEPARATION_SAMPLES as i64],
                |row| Ok(SeparationSample { elapsed_ms: row.get(0)?, duration_ms: row.get(1)? }),
            )?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })
        .map_err(database)
    }

    /// The checklist for a playlist just read: song by song, whether
    /// importing it would make a new Track. One already in the Library
    /// (`same_as`) is `InLibrary`, with that Track; one that appears earlier
    /// in this playlist is a `Duplicate`. Neither can be ticked.
    pub fn preview_playlist(&self, link: &PlaylistLink, playlist: Playlist) -> Result<PlaylistPreview> {
        let model = self.settings()?.separation_model.unwrap_or_default();
        let rate = separation_ms_per_audio_ms(&self.recent_separations(model)?);
        let songs = self.with_db(|db| -> Result<Vec<PreviewSong>> {
            let mut seen = HashSet::new();
            playlist
                .songs
                .into_iter()
                .map(|song| {
                    let (key, in_library) = same_as(db, link, &song)?;
                    let duplicate = !seen.insert(key);
                    Ok(match in_library {
                        Some(track_id) => {
                            PreviewSong { song, state: PreviewSongState::InLibrary, track_id: Some(track_id) }
                        }
                        None if duplicate => PreviewSong { song, state: PreviewSongState::Duplicate, track_id: None },
                        None => PreviewSong { song, state: PreviewSongState::New, track_id: None },
                    })
                })
                .collect()
        })?;
        Ok(PlaylistPreview {
            name: playlist.name,
            service: link.service,
            kind: playlist.kind,
            total: playlist.total,
            left_out: playlist.left_out,
            songs,
            separation_ms_per_audio_ms: rate,
        })
    }

    /// Starts a Playlist Import of the songs ticked, named by their service
    /// ids, from a playlist read again rather than trusted from the request.
    /// One transaction, song by song: a song already in the Library by now
    /// (`same_as`) is skipped and said to be, since another import of the same
    /// playlist may have raced this one, and every other becomes a Track with
    /// its own import Job, labelled with this Playlist Import and whether to
    /// separate. From Spotify, its Song is confirmed and it has no link yet;
    /// from YouTube, it has its video's link and no Song.
    pub fn start_playlist_import(
        &self,
        link: &PlaylistLink,
        playlist: Playlist,
        service_ids: &[String],
        separate: bool,
    ) -> Result<StartedPlaylistImport> {
        let lyrics_provider = self.settings()?.default_lyrics_provider;
        let label = PlaylistImportLabel { id: new_id(), name: playlist.name.clone(), separate };
        let mut chosen: HashSet<&str> = service_ids.iter().map(String::as_str).collect();
        let mut created = Vec::new();
        let mut skipped = Vec::new();
        let written = self.with_db(|db| -> Result<()> {
            let tx = rusqlite::Transaction::new_unchecked(db, TransactionBehavior::Immediate).map_err(database)?;
            for song in playlist.songs {
                if !chosen.remove(song.service_id.as_str()) {
                    continue;
                }
                if let (_, Some(track_id)) = same_as(&tx, link, &song)? {
                    skipped.push(SkippedSong { song, track_id });
                    continue;
                }
                let id = TrackId(new_id());
                created.push(id.clone());
                let (artist, title) = (song.artist.trim(), song.title.trim());
                let placeholder = youtube_placeholder_title(&song.service_id);
                let source_ref = canonical_youtube_url(&song.service_id);
                let new = match link.service {
                    PlaylistService::Spotify => NewImport {
                        title,
                        kind: SourceKind::Youtube,
                        source_ref: "",
                        artist: Some(artist),
                        duration_ms: Some(song.duration_ms),
                        song: Some((artist, title)),
                        playlist_import: Some(label.clone()),
                    },
                    PlaylistService::Youtube => NewImport {
                        title: if title.is_empty() { &placeholder } else { title },
                        kind: SourceKind::Youtube,
                        source_ref: &source_ref,
                        duration_ms: (song.duration_ms > 0).then_some(song.duration_ms),
                        playlist_import: Some(label.clone()),
                        ..NewImport::default()
                    },
                };
                insert_import(&tx, &self.track_dir(&id), &id, &new, lyrics_provider)?;
            }
            tx.commit().map_err(database)
        });
        if written.is_err() {
            for id in &created {
                let _ = std::fs::remove_dir_all(self.track_dir(id));
            }
        }
        written?;
        let created = created.iter().map(|id| self.track_with_job(id)).collect::<Result<Vec<_>>>()?;
        Ok(StartedPlaylistImport { playlist_import_id: label.id, created, skipped })
    }

    /// Adds a provider's handle and album art for the Track's Song, leaving
    /// the Song itself as it is, so fetching again finds the same match.
    fn add_song_match(&self, id: &TrackId, ids: &SongProviderIds, album_art_url: Option<&str>) -> Result<()> {
        let track = self.track(id)?;
        let Some(song) = track.song else { return Ok(()) };
        let mut merged = song.provider_ids;
        merged.extend(ids.iter().map(|(name, id)| (*name, id.clone())));
        let merged = serde_json::to_string(&merged).expect("provider ids serialize");
        self.with_db(|db| {
            db.execute(
                "UPDATE tracks SET song_provider_ids = ?2, song_album_art_url = ?3, updated_at = ?4 WHERE id = ?1",
                params![id.0, merged, album_art_url, now_ms()],
            )
        })
        .map_err(database)
        .map(drop)
    }
}

/// What a Playlist Import's Track gets once its Backing Track is in place,
/// run by its import Job. A Track with no Song yet (one from a YouTube
/// playlist) first gets the Song YouTube names for its video, unless another
/// Track has it. Then Lyrics from its Lyrics Provider, if it has a Song, and a
/// Separation with the default Separation Model carrying the same label, if
/// the singer asked the Playlist Import for one. Lyrics that cannot be found
/// are logged, and the Separation is still queued.
pub(crate) fn follow_up(
    ctx: &JobContext,
    id: &TrackId,
    listed_duration_ms: Option<i64>,
    named_song: Option<SongGuess>,
) -> Result<()> {
    let library = ctx.library;
    let track = library.track(id)?;
    if let (Some(named), None) = (named_song, &track.song) {
        let song = TrackSong {
            artist: named.artist,
            title: named.title,
            provider_ids: Default::default(),
            album_art_url: None,
        };
        match library.save_song(id, &song) {
            // Another Track has this Song: this one goes on without one.
            Err(error) if error.code() != ErrorCode::songInLibrary => return Err(error),
            _ => {}
        }
    }
    let looked_up = on_own_runtime(|| async {
        tokio::time::timeout(LYRICS_TIMEOUT, fetch_playlist_song_lyrics(library, ctx.services, id, listed_duration_ms))
            .await
            .unwrap_or_else(|_| Err(Error::unexpected(format!("no answer within {} s", LYRICS_TIMEOUT.as_secs()))))
    });
    if ctx.cancelled() {
        return Ok(());
    }
    if let Err(error) = looked_up {
        eprintln!("Lyrics for Track {id} could not be fetched: {error}");
    }
    let Some(label) = ctx.job.playlist_import().filter(|label| label.separate) else { return Ok(()) };
    let Ok(current) = library.track(id) else { return Ok(()) };
    // The singer may have asked for one already, while the Lyrics were looked up.
    if matches!(current.separation_state, SeparationState::Separating | SeparationState::Ready) {
        return Ok(());
    }
    let model = library.settings()?.separation_model.unwrap_or_default();
    library.start_separation(id, model, Some(label)).map(drop)
}

/// Runs async work to its end on a thread of its own, under a runtime of
/// its own: a Job's thread may already be inside one.
fn on_own_runtime<T: Send, F: std::future::Future<Output = Result<T>>>(work: impl FnOnce() -> F + Send) -> Result<T> {
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|error| Error::unexpected(format!("No runtime for the network: {error}")))?;
                runtime.block_on(work())
            })
            .join()
            .unwrap_or_else(|_| Err(Error::unexpected("the Lyrics lookup panicked")))
    })
}

/// Looks the Track's confirmed Song up on its Lyrics Provider and stores what
/// it has. The search drops an edition note from the title
/// (`lyrics_search_title`) and tries the first artist alone when several are
/// listed, since a provider lists a song once rather than once per remaster;
/// the Song stored on the Track stays exactly what Spotify said. The
/// provider's handle for the match is kept, so fetching again finds the same one.
async fn fetch_playlist_song_lyrics(
    library: &Library,
    services: &Services,
    id: &TrackId,
    duration_ms: Option<i64>,
) -> Result<()> {
    let track = library.track(id)?;
    let Some(song) = track.song.clone() else { return Ok(()) };
    if track.lyrics_provider == LyricsProviderName::Manual {
        return Ok(());
    }
    let Some(provider) = services.lyrics_provider(track.lyrics_provider) else { return Ok(()) };
    let title = lyrics_search_title(&song.title);
    let artist = song.artist.trim().to_owned();
    let first = artist.split(',').next().unwrap_or_default().trim().to_owned();
    let mut artists = vec![artist.clone()];
    if !first.is_empty() && first != artist {
        artists.push(first);
    }
    let mut found = None;
    for each in artists {
        let query = SongSearchQuery { guess: SongGuess { artist: each, title: title.clone() }, duration_ms };
        if let Some(best) = provider.search_songs(query).await?.into_iter().next() {
            found = Some(best);
            break;
        }
    }
    let asked = found.as_ref().map(|best| best.song.clone()).unwrap_or(TrackSong {
        artist,
        title,
        provider_ids: Default::default(),
        album_art_url: None,
    });
    let lyrics = provider.fetch_lyrics(asked).await?;
    if let Some(best) = found {
        library.add_song_match(id, &best.song.provider_ids, best.song.album_art_url.as_deref())?;
        if let Some(url) = &best.song.album_art_url {
            super::lyrics::with_album_art(library, services, id, url).await?;
        }
    }
    if let Some(lyrics) = lyrics {
        library.replace_lyrics(id, Some((provider.name(), lyrics)))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_estimate_reads_this_installs_own_separations_with_the_default_model() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library::open(dir.path()).unwrap();
        let track = library.start_upload("x.mp3", b"ID3").unwrap().track.id;
        library.with_db(|db| {
            db.execute("UPDATE tracks SET duration_ms = 200000 WHERE id = ?1", [&track.0]).unwrap();
            let separation = |id: &str, model: Option<&str>, started: i64, finished: i64, state: &str| {
                db.execute(
                    "INSERT INTO jobs (id, type, target_id, state, progress, created_at, started_at, finished_at, separation_model)
                     VALUES (?1, 'separate', ?2, ?3, 100, ?4, ?4, ?5, ?6)",
                    params![id, track.0, state, started, finished, model],
                )
                .unwrap();
            };
            separation("a", Some("Inst_Main"), 0, 100_000, "succeeded"); // 0.5 per ms of audio
            separation("b", None, 1_000_000, 1_060_000, "succeeded"); // 0.3, from before there was a choice
            separation("c", Some("Inst_HQ_3"), 2_000_000, 2_400_000, "succeeded"); // another model
            separation("d", Some("Inst_Main"), 3_000_000, 3_900_000, "failed"); // failed
        });
        let samples = library.recent_separations(SeparationModel::default()).unwrap();
        assert_eq!(samples.len(), 2);
        assert!((separation_ms_per_audio_ms(&samples) - 0.4).abs() < 1e-9);
        let hq = SeparationModel::parse("Inst_HQ_3").unwrap();
        assert_eq!(
            library.recent_separations(hq).unwrap(),
            [SeparationSample { elapsed_ms: 400_000, duration_ms: 200_000 }]
        );
    }
}
