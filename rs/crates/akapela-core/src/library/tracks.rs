//! What the Library page does to Tracks: lists them with their Jobs, brings
//! a file in through an `import` Job, renames them, gives them cover art,
//! and retries a failed import.

use std::collections::HashMap;

use super::*;
use crate::audio_files;
use crate::cover::{
    COVER_BASENAME, COVER_TOO_LARGE_MESSAGE, COVER_WHILE_IMPORTING_MESSAGE, MAX_COVER_BYTES, UNSUPPORTED_COVER_MESSAGE,
    placeholder_cover_svg, uploaded_cover_extension,
};
use crate::jobs::{JobContext, NewJob};
use crate::{TrackDetails, TrackWithJob};

impl Library {
    /// Every Track, newest first, with its latest import and Separation Jobs,
    /// narrowed to titles or artists containing `query`.
    pub fn tracks_with_jobs(&self, query: &str) -> Result<Vec<TrackWithJob>> {
        let tracks = self.tracks()?.into_iter().filter(|track| crate::api::track_matches(track, query));
        let mut imports: HashMap<String, Job> = HashMap::new();
        let mut separations: HashMap<String, String> = HashMap::new();
        // Oldest first, so the latest on each Track is the one left standing.
        for job in self.query(
            &format!(
                "SELECT {JOB_COLUMNS} FROM jobs WHERE type IN ('import', 'separate') AND target_id IS NOT NULL
                 ORDER BY created_at, rowid"
            ),
            [],
            job_from_row,
        )? {
            let target = job.target_id.clone().unwrap_or_default();
            match job.job_type {
                JobType::Import => drop(imports.insert(target, job)),
                _ => drop(separations.insert(target, job.id)),
            }
        }
        Ok(tracks
            .map(|track| TrackWithJob {
                job: imports.remove(&track.id.0),
                separation_job_id: separations.remove(&track.id.0),
                track,
            })
            .collect())
    }

    /// One Track, with its Jobs.
    pub fn track_with_job(&self, id: &TrackId) -> Result<TrackWithJob> {
        let track = self.track(id)?;
        let latest = |job_type: &str| -> Result<Option<Job>> {
            let db = self.db.lock().unwrap();
            db.query_row(
                &format!(
                    "SELECT {JOB_COLUMNS} FROM jobs WHERE target_id = ?1 AND type = ?2
                     ORDER BY created_at DESC, rowid DESC LIMIT 1"
                ),
                params![id.0, job_type],
                job_from_row,
            )
            .optional()
            .map_err(database)
        };
        Ok(TrackWithJob { job: latest("import")?, separation_job_id: latest("separate")?.map(|job| job.id), track })
    }

    /// Takes an uploaded file in as a new Track: kept as its original, with
    /// a placeholder cover, `importing` until its `import` Job has written
    /// the Backing Track. Titled after the file, without its extension.
    /// The caller wakes the Job runner.
    pub fn start_upload(&self, file_name: &str, bytes: &[u8]) -> Result<TrackWithJob> {
        let extension = crate::upload_extension(file_name)
            .ok_or_else(|| Error::new(ErrorCode::unsupportedUpload, crate::UNSUPPORTED_UPLOAD_MESSAGE))?;
        let title = match file_name.rsplit_once('.') {
            Some((stem, _)) if !stem.trim().is_empty() => stem.trim().to_owned(),
            _ => "Untitled".to_owned(),
        };
        let id = TrackId(new_id());
        let dir = self.track_dir(&id);
        let written = (|| -> Result<TrackWithJob> {
            std::fs::create_dir_all(&dir)?;
            std::fs::write(dir.join(format!("original.{extension}")), bytes)?;
            self.start_import(&id, &title, SourceKind::Upload, file_name)
        })();
        if written.is_err() {
            let _ = std::fs::remove_dir_all(&dir);
        }
        written
    }

    /// Starts importing a YouTube video as a new Track: titled with a stand-in
    /// until its `import` Job has read the video's own title and thumbnail,
    /// which it does before downloading, so the card fills in early.
    /// The caller wakes the Job runner.
    pub fn start_youtube(&self, url: &str) -> Result<TrackWithJob> {
        let video = crate::youtube_video_id(url)
            .ok_or_else(|| Error::new(ErrorCode::invalidYoutubeUrl, crate::INVALID_YOUTUBE_URL_MESSAGE))?;
        let id = TrackId(new_id());
        let dir = self.track_dir(&id);
        std::fs::create_dir_all(&dir)?;
        let started = self.start_import(
            &id,
            &crate::youtube_placeholder_title(&video),
            SourceKind::Youtube,
            &crate::canonical_youtube_url(&video),
        );
        if started.is_err() {
            let _ = std::fs::remove_dir_all(&dir);
        }
        started
    }

    /// Inserts an `importing` Track with a placeholder cover and queues the
    /// Job that imports it, together, so neither is ever there without the other.
    fn start_import(&self, id: &TrackId, title: &str, kind: SourceKind, source_ref: &str) -> Result<TrackWithJob> {
        let lyrics_provider = self.settings()?.default_lyrics_provider;
        let new = NewImport { title, kind, source_ref, ..NewImport::default() };
        self.with_db(|db| insert_import(db, &self.track_dir(id), id, &new, lyrics_provider))?;
        self.track_with_job(id)
    }

    /// Renames a Track. Whatever actually changed is marked as the singer's,
    /// so nothing automatic writes over it later. A Track still on its
    /// generated cover gets it redrawn, since it shows the title's first letter.
    pub fn save_track_details(&self, id: &TrackId, details: &TrackDetails) -> Result<TrackWithJob> {
        let details = &TrackDetails::new(&details.title, details.artist.as_deref())?;
        let track = self.track(id)?;
        self.with_db(|db| {
            db.execute(
                "UPDATE tracks SET title = ?2, artist = ?3, title_edited = ?4, artist_edited = ?5, updated_at = ?6
                 WHERE id = ?1",
                params![
                    id.0,
                    details.title,
                    details.artist,
                    track.title_edited || details.title != track.title,
                    track.artist_edited || details.artist != track.artist,
                    now_ms()
                ],
            )
        })
        .map_err(database)?;
        let placeholder = format!("{COVER_BASENAME}.svg");
        if !track.cover_edited && track.cover_path.as_deref() == Some(placeholder.as_str()) {
            std::fs::write(self.track_dir(id).join(placeholder), placeholder_cover_svg(&details.title))?;
        }
        self.track_with_job(id)
    }

    /// Replaces a Track's cover with an image the singer uploaded. From then
    /// on the cover is theirs, and album art from a Song confirmed later does
    /// not replace it. Refused while the Track is importing, since the import
    /// writes the Source's own artwork into the same files.
    pub fn replace_cover_with_upload(&self, id: &TrackId, bytes: &[u8]) -> Result<TrackWithJob> {
        let track = self.track(id)?;
        if track.import_state == ImportState::Importing {
            return Err(Error::new(ErrorCode::coverWhileImporting, COVER_WHILE_IMPORTING_MESSAGE));
        }
        if bytes.len() > MAX_COVER_BYTES {
            let mut error = Error::new(ErrorCode::coverTooLarge, COVER_TOO_LARGE_MESSAGE);
            error.failure.params.insert("megabytes".into(), (MAX_COVER_BYTES / 1024 / 1024).into());
            return Err(error);
        }
        let extension = uploaded_cover_extension(bytes)
            .ok_or_else(|| Error::new(ErrorCode::unsupportedCover, UNSUPPORTED_COVER_MESSAGE))?;
        self.write_cover(id, bytes, extension, true)?;
        self.track_with_job(id)
    }

    /// Puts new cover art in place of the Track's current cover, whatever type
    /// either is: written beside it and moved into place, so a half-written
    /// file is never what is served.
    pub(crate) fn write_cover(&self, id: &TrackId, bytes: &[u8], extension: &str, edited: bool) -> Result<()> {
        let dir = self.track_dir(id);
        let cover = format!("{COVER_BASENAME}.{extension}");
        let part = dir.join(format!("{COVER_BASENAME}.part"));
        std::fs::write(&part, bytes)?;
        std::fs::rename(&part, dir.join(&cover))?;
        for entry in std::fs::read_dir(&dir)?.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(&format!("{COVER_BASENAME}.")) && name != cover {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        self.with_db(|db| {
            db.execute(
                "UPDATE tracks SET cover_path = ?2, cover_edited = cover_edited OR ?3, updated_at = ?4 WHERE id = ?1",
                params![id.0, cover, edited, now_ms()],
            )
        })
        .map_err(database)?;
        Ok(())
    }

    /// The Track's cover file, to serve.
    /// What the Track page's poster paints below the cover; None when the
    /// Track has no cover, or it cannot be read.
    pub fn poster_field(&self, id: &TrackId) -> Result<Option<crate::cover::PosterField>> {
        let path = match self.cover_file(id) {
            Ok(path) => path,
            Err(error) if error.failure.code == ErrorCode::fileNotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let bytes =
            std::fs::read(&path).map_err(|error| Error::unexpected(format!("The cover could not be read: {error}")))?;
        Ok(crate::cover::poster_field(&bytes))
    }

    pub fn cover_file(&self, id: &TrackId) -> Result<PathBuf> {
        let track = self.track(id)?;
        let path = track.cover_path.map(|cover| self.track_dir(id).join(cover)).filter(|path| path.exists());
        path.ok_or_else(|| Error::new(ErrorCode::fileNotFound, "Cover not found"))
    }

    /// Puts a failed Track back into importing and queues a fresh import.
    /// A Playlist Import's Track that found nothing on YouTube has no link to
    /// retry, so it takes one, which becomes its Source. One a Playlist
    /// Import started stays part of it.
    pub fn retry_import(&self, id: &TrackId, url: Option<&str>) -> Result<TrackWithJob> {
        let track = self.track_with_job(id)?;
        if track.track.import_state != ImportState::Failed {
            return Err(Error::new(ErrorCode::notRetryable, "Only a failed import can be retried"));
        }
        if track.needs_youtube_link() {
            let url = url.map(str::trim).filter(|url| !url.is_empty()).ok_or_else(|| {
                Error::new(ErrorCode::youtubeLinkNeeded, "Paste a YouTube link to import this Track from")
            })?;
            let video = crate::youtube_video_id(url)
                .ok_or_else(|| Error::new(ErrorCode::invalidYoutubeUrl, crate::INVALID_YOUTUBE_URL_MESSAGE))?;
            self.with_db(|db| {
                db.execute(
                    "UPDATE tracks SET source_ref = ?2 WHERE id = ?1",
                    params![id.0, crate::canonical_youtube_url(&video)],
                )
            })
            .map_err(database)?;
        }
        self.with_db(|db| {
            db.execute(
                "UPDATE tracks SET import_state = 'importing', updated_at = ?2 WHERE id = ?1",
                params![id.0, now_ms()],
            )
        })
        .map_err(database)?;
        self.enqueue_job(NewJob {
            playlist_import: track.job.as_ref().and_then(Job::playlist_import),
            ..NewJob::new(JobType::Import, Some(id.0.clone()))
        })?;
        self.track_with_job(id)
    }

    fn set_import_state(&self, id: &TrackId, state: ImportState, duration_ms: Option<i64>) -> Result<()> {
        self.with_db(|db| {
            db.execute(
                "UPDATE tracks SET import_state = ?2, duration_ms = COALESCE(?3, duration_ms), updated_at = ?4
                 WHERE id = ?1",
                params![id.0, state.as_str(), duration_ms, now_ms()],
            )
        })
        .map_err(database)
        .map(drop)
    }
}

/// A Track about to be imported, as `insert_import` writes it.
pub(crate) struct NewImport<'a> {
    pub title: &'a str,
    pub kind: SourceKind,
    pub source_ref: &'a str,
    pub artist: Option<&'a str>,
    pub duration_ms: Option<i64>,
    /// A Song confirmed as the Track is created, which only a Playlist Import does.
    pub song: Option<(&'a str, &'a str)>,
    pub playlist_import: Option<crate::PlaylistImportLabel>,
}

impl Default for NewImport<'_> {
    fn default() -> Self {
        NewImport {
            title: "",
            kind: SourceKind::Upload,
            source_ref: "",
            artist: None,
            duration_ms: None,
            song: None,
            playlist_import: None,
        }
    }
}

/// Writes a placeholder cover into `dir`, inserts the Track `importing`, and
/// queues its import Job, over `db`, which may be inside the caller's transaction.
pub(crate) fn insert_import(
    db: &rusqlite::Connection,
    dir: &Path,
    id: &TrackId,
    new: &NewImport,
    lyrics_provider: crate::LyricsProviderName,
) -> Result<Job> {
    let cover = format!("{COVER_BASENAME}.svg");
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(&cover), placeholder_cover_svg(new.title))?;
    let now = now_ms();
    db.execute(
        "INSERT INTO tracks (id, title, artist, duration_ms, cover_path, source_kind, source_ref, import_state,
         separation_state, backing_source, stem_levels, adjustments, song_artist, song_title, song_provider_ids,
         lyrics_provider, lyrics_offset_ms, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'importing', 'none', 'original', ?8, ?9, ?10, ?11, ?12, ?13, 0, ?14, ?14)",
        params![
            id.0,
            new.title,
            new.artist,
            new.duration_ms,
            cover,
            new.kind.as_str(),
            new.source_ref,
            serde_json::to_string(&StemLevels::default()).unwrap(),
            serde_json::to_string(&Adjustments::default()).unwrap(),
            new.song.map(|(artist, _)| artist),
            new.song.map(|(_, title)| title),
            new.song.map(|_| "{}"),
            lyrics_provider.as_str(),
            now
        ],
    )
    .map_err(database)?;
    crate::jobs::insert_job(
        db,
        NewJob { playlist_import: new.playlist_import.clone(), ..NewJob::new(JobType::Import, Some(id.0.clone())) },
    )
}

/// The `import` Job: decodes the Source, writes it as the 44.1 kHz stereo
/// Backing Track in the singer's Audio Format, and reads the duration back
/// from what was written. A failure marks the Track failed; a cancel leaves
/// it to the cancel, which deletes the half-imported Track.
pub(crate) fn run_import(ctx: &JobContext) -> Result<()> {
    let library = ctx.library;
    let id = TrackId(ctx.job.target_id.clone().ok_or_else(crate::jobs::target_gone)?);
    // The song's length as its playlist listed it, before the video's own replaces it.
    let listed_duration_ms = library.track(&id).ok().and_then(|track| track.duration_ms);
    let imported = match import_upload(ctx, &id) {
        Ok(imported) => imported,
        Err(error) => {
            if !ctx.cancelled() && library.track(&id).is_ok() {
                library.set_import_state(&id, ImportState::Failed, None)?;
            }
            return Err(error);
        }
    };
    // The Track is ready whatever happens next: Lyrics that cannot be found,
    // or a Separation that cannot be queued, leave it ready to sing over its
    // original audio, the way a lookup that finds nothing does.
    if let Some(named_song) = imported
        && ctx.job.playlist_import_id.is_some()
        && !ctx.cancelled()
        && let Err(error) = super::playlist_imports::follow_up(ctx, &id, listed_duration_ms, named_song)
        && !ctx.cancelled()
    {
        eprintln!("The follow-up to importing Track {id} failed: {error}");
    }
    Ok(())
}

// Progress milestones. A YouTube download fills the gap between the first two.
const PROGRESS_SOURCE_KNOWN: f64 = 10.0;
const PROGRESS_AUDIO_ON_DISK: f64 = 50.0;
const PROGRESS_NORMALIZED: f64 = 80.0;

/// Imports the Track's Source. Answers `None` when it was cancelled or the
/// Track deleted along the way, and otherwise the Song YouTube named for the
/// video, if it named one.
fn import_upload(ctx: &JobContext, id: &TrackId) -> Result<Option<Option<crate::SongGuess>>> {
    let library = ctx.library;
    let track = library.track(id)?;
    let dir = library.track_dir(id);
    let mut named_song = None;
    let original = match track.source_kind {
        SourceKind::Upload => {
            let original = crate::UPLOAD_EXTENSIONS
                .iter()
                .map(|extension| dir.join(format!("original.{extension}")))
                .find(|path| path.exists())
                .ok_or_else(|| Error::new(ErrorCode::sourceNotFound, "The uploaded file is missing"))?;
            ctx.progress(PROGRESS_SOURCE_KNOWN)?;
            original
        }
        SourceKind::Youtube => {
            // A Spotify Playlist Import's Track starts with no link: its song is found on YouTube first.
            let url = if track.source_ref.is_empty() {
                match match_on_youtube(ctx, &track)? {
                    Some(url) => url,
                    None => return Ok(None),
                }
            } else {
                track.source_ref.clone()
            };
            // A Playlist Import's title is the playlist's: Spotify's names the
            // song, and YouTube's listing already gave the video's.
            let keep_title = ctx.job.playlist_import_id.is_some();
            match fetch_from_youtube(ctx, id, &url, &dir, keep_title)? {
                Some((original, song)) => {
                    named_song = song;
                    original
                }
                None => return Ok(None),
            }
        }
    };

    let audio = decode::file(&original)?
        .to_backing_layout()
        .map_err(|why| Error::new(ErrorCode::audioUndecodable, format!("could not resample the audio: {why}")))?;
    if ctx.cancelled() {
        return Ok(None);
    }
    let format = library.settings()?.audio_format;
    let backing = audio_files::store(&dir, BACKING_BASENAME, &audio, format)?;
    ctx.progress(PROGRESS_NORMALIZED)?;

    let duration = audio_files::duration_ms(&backing)?;
    // Deleted or cancelled while it was being written: what was written goes with it.
    if ctx.cancelled() || library.track(id).is_err() {
        let _ = std::fs::remove_dir_all(&dir);
        return Ok(None);
    }
    library.set_import_state(id, ImportState::Ready, Some(duration))?;
    Ok(Some(named_song))
}

/// Finds the Track's confirmed Song on YouTube and stores the link as its
/// Source, so a retry downloads it rather than searching again. Nothing close
/// enough in length is `noYoutubeMatch`, which the singer answers with a link
/// of their own; a Track with no Song to search for asks for one straight away.
/// `None` when it was cancelled or the Track deleted meanwhile.
fn match_on_youtube(ctx: &JobContext, track: &Track) -> Result<Option<String>> {
    let Some(song) = &track.song else {
        return Err(Error::new(ErrorCode::youtubeLinkNeeded, "Paste a YouTube link to import this Track from"));
    };
    let query = crate::youtube_search_query(&song.artist, &song.title);
    let cancelled = || ctx.cancelled();
    let results = match ctx.services.sources.search_youtube(&query, &cancelled) {
        Err(_) if ctx.cancelled() => return Ok(None),
        other => other?,
    };
    if ctx.cancelled() {
        return Ok(None);
    }
    let Some(found) = crate::choose_youtube_match(&results, track.duration_ms) else {
        let failure = crate::CodedFailure::new(ErrorCode::noYoutubeMatch)
            .with("artist", song.artist.as_str())
            .with("title", song.title.as_str());
        let within = crate::MATCH_TOLERANCE_MS / 1000;
        let length = track.duration_ms.map_or("unknown".into(), |ms| format!("{ms} ms"));
        return Err(Error::coded(failure, format!("No YouTube result for \"{query}\" within {within} s of {length}")));
    };
    let changed = ctx
        .library
        .with_db(|db| {
            db.execute(
                "UPDATE tracks SET source_ref = ?2, updated_at = ?3 WHERE id = ?1",
                params![track.id.0, found.url, now_ms()],
            )
        })
        .map_err(database)?;
    Ok((changed > 0).then(|| found.url.clone()))
}

/// The video's title, length and thumbnail onto the Track first, then its
/// audio, with the download's progress on the Job. A title or cover the
/// singer set survives a retried import, and `keep_title` keeps the title
/// it has whatever the video is called. Answers the original audio and the
/// Song YouTube names for the video, or None when the import was cancelled
/// or the Track deleted along the way.
fn fetch_from_youtube(
    ctx: &JobContext,
    id: &TrackId,
    url: &str,
    dir: &Path,
    keep_title: bool,
) -> Result<Option<(PathBuf, Option<crate::SongGuess>)>> {
    let library = ctx.library;
    let sources = &ctx.services.sources;
    let cancelled = || ctx.cancelled();
    let metadata = sources.fetch_metadata(url, &cancelled)?;
    if ctx.cancelled() || library.track(id).is_err() {
        return Ok(None);
    }
    library
        .with_db(|db| {
            db.execute(
                "UPDATE tracks SET title = CASE WHEN title_edited OR ?5 THEN title ELSE ?2 END,
                   duration_ms = COALESCE(?3, duration_ms), updated_at = ?4
                 WHERE id = ?1",
                params![id.0, metadata.title, metadata.duration_ms, now_ms(), keep_title],
            )
        })
        .map_err(database)?;
    if let Some(thumbnail) = &metadata.thumbnail_url {
        // A thumbnail that will not load leaves the placeholder; the audio is what matters.
        // On a thread of its own, under a runtime of its own: a Job's thread may already be inside one.
        std::thread::scope(|scope| {
            scope.spawn(|| {
                if let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() {
                    let _ = runtime.block_on(super::lyrics::with_album_art(library, ctx.services, id, thumbnail));
                }
            });
        });
    }
    ctx.progress(PROGRESS_SOURCE_KNOWN)?;

    let span = PROGRESS_AUDIO_ON_DISK - PROGRESS_SOURCE_KNOWN;
    let mut reported = PROGRESS_SOURCE_KNOWN;
    let mut progress = |fraction: f64| {
        let percent = PROGRESS_SOURCE_KNOWN + (span * fraction.clamp(0.0, 1.0)).floor();
        // yt-dlp reports many times a second; the row is only touched when the number moves.
        if percent != reported {
            reported = percent;
            let _ = ctx.progress(percent);
        }
    };
    let original = match sources.download_audio(url, dir, &mut progress, &cancelled) {
        Err(_) if ctx.cancelled() => return Ok(None),
        other => other?,
    };
    if ctx.cancelled() || library.track(id).is_err() {
        return Ok(None);
    }
    ctx.progress(PROGRESS_AUDIO_ON_DISK)?;
    Ok(Some((original, metadata.song)))
}

#[cfg(test)]
mod tests;
