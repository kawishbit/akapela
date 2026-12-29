//! The Lyrics of one Track and the Song it represents: where a singer's choice
//! of Lyrics Provider meets the words already on the Track.
//!
//! Storing is plain SQL on the Library. Anything that asks a provider is an
//! async function over the Library and `Services`, holding no lock while it
//! waits on the network.

use rusqlite::{OptionalExtension, params};

use super::{Library, SETTINGS_ROW_ID, database, now_ms};
use crate::cover::{MAX_COVER_BYTES, cover_extension};
use crate::{
    CodedFailure, Error, ErrorCode, FetchedLyrics, Lyrics, LyricsFetch, LyricsProviderName, LyricsSettings,
    LyricsTrouble, Result, Services, SongGuess, SongSearch, SongSearchQuery, Track, TrackId, TrackLyrics, TrackSong,
    guess_songs, parse_manual_lyrics_text,
};

pub const MANUAL_LYRICS_OVERWRITE_MESSAGE: &str =
    "These Lyrics were typed by hand. Fetching from a provider replaces them.";
pub const SONG_IN_LIBRARY_MESSAGE: &str = "Another Track already has this Song";

fn manual_lyrics_overwrite() -> Error {
    Error::new(ErrorCode::manualLyricsOverwrite, MANUAL_LYRICS_OVERWRITE_MESSAGE)
}

fn song_in_library(other_title: &str) -> Error {
    Error::coded(
        CodedFailure::new(ErrorCode::songInLibrary).with("title", other_title),
        format!("{SONG_IN_LIBRARY_MESSAGE}: {other_title}"),
    )
}

pub(crate) fn unavailable(name: LyricsProviderName) -> Error {
    Error::coded(
        CodedFailure::new(ErrorCode::lyricsProviderUnavailable).with("provider", name.label()),
        name.unavailable_message(),
    )
}

impl Library {
    /// A Track with its Lyrics, and why a fetch brought none when it failed.
    pub fn track_lyrics(&self, id: &TrackId, error: Option<Error>) -> Result<TrackLyrics> {
        Ok(TrackLyrics {
            track: self.track_with_job(id)?,
            lyrics: self.lyrics(id)?,
            lyrics_error: error.map(LyricsTrouble::from),
        })
    }

    /// Puts what a provider returned in place of whatever the Track had.
    /// `None` clears them: the previous Song's words would be worse than none.
    pub fn replace_lyrics(&self, id: &TrackId, found: Option<(LyricsProviderName, FetchedLyrics)>) -> Result<()> {
        self.with_db(|db| -> rusqlite::Result<()> {
            let tx = db.unchecked_transaction()?;
            tx.execute("DELETE FROM lyrics WHERE track_id = ?1", [&id.0])?;
            if let Some((provider, found)) = found {
                let lines = serde_json::to_string(&found.lines).expect("Lyrics lines serialize");
                tx.execute(
                    "INSERT INTO lyrics (track_id, provider, kind, lines, fetched_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![id.0, provider.as_str(), found.kind.as_str(), lines, now_ms()],
                )?;
            }
            tx.commit()
        })
        .map_err(database)
    }

    /// Remembers where the Track's Lyrics come from.
    pub fn save_lyrics_provider(&self, id: &TrackId, name: LyricsProviderName) -> Result<()> {
        self.with_db(|db| {
            db.execute(
                "UPDATE tracks SET lyrics_provider = ?2, updated_at = ?3 WHERE id = ?1 AND lyrics_provider != ?2",
                params![id.0, name.as_str(), now_ms()],
            )
        })
        .map_err(database)?;
        Ok(())
    }

    /// Saves the Lyrics Offset. It lives on the Track, not the Lyrics, so
    /// fetching again does not reset it.
    pub fn save_lyrics_offset(&self, id: &TrackId, offset_ms: i64) -> Result<Track> {
        self.track(id)?;
        self.with_db(|db| {
            db.execute(
                "UPDATE tracks SET lyrics_offset_ms = ?2, updated_at = ?3 WHERE id = ?1",
                params![id.0, offset_ms, now_ms()],
            )
        })
        .map_err(database)?;
        self.track(id)
    }

    /// Stores Lyrics the singer typed or pasted. They are Plain, and Manual
    /// however they got there: editing fetched words makes them the singer's
    /// own, and a later fetch has to ask before replacing them.
    pub fn save_manual_lyrics(&self, id: &TrackId, text: &serde_json::Value) -> Result<TrackLyrics> {
        self.track(id)?;
        let lines = parse_manual_lyrics_text(text)?;
        self.save_lyrics_provider(id, LyricsProviderName::Manual)?;
        let kind = crate::LyricsKind::Plain;
        self.replace_lyrics(id, Some((LyricsProviderName::Manual, FetchedLyrics { kind, lines })))?;
        self.track_lyrics(id, None)
    }

    /// Whether fetching from `name` would throw away words the singer typed.
    /// Manual is never fetched from, so choosing it loses nothing.
    pub fn overwrites_manual_lyrics(&self, id: &TrackId, name: LyricsProviderName) -> Result<bool> {
        Ok(name != LyricsProviderName::Manual
            && self.lyrics(id)?.is_some_and(|lyrics| lyrics.provider == LyricsProviderName::Manual))
    }

    /// The title of the other Track confirming this Song on `track` would
    /// clash with. A Track confirming the Song it already has clashes with
    /// nothing, even a duplicate from before the rule.
    fn other_track_with_song(&self, track: &Track, artist: &str, title: &str) -> Result<Option<String>> {
        if track.song.as_ref().is_some_and(|song| song.artist == artist && song.title == title) {
            return Ok(None);
        }
        self.with_db(|db| {
            db.query_row(
                "SELECT title FROM tracks WHERE coalesce(song_artist, '') = ?1 AND song_title = ?2 AND id != ?3
                 ORDER BY created_at, rowid LIMIT 1",
                params![artist, title, track.id.0],
                |row| row.get(0),
            )
            .optional()
        })
        .map_err(database)
    }

    /// Refuses a Song another Track already has, naming that Track.
    pub fn check_song_free(&self, id: &TrackId, song: &TrackSong) -> Result<()> {
        let track = self.track(id)?;
        match self.other_track_with_song(&track, song.artist.trim(), song.title.trim())? {
            Some(other) => Err(song_in_library(&other)),
            None => Ok(()),
        }
    }

    /// Confirms the Song a Track represents. Its artist becomes the Track's
    /// too, unless the singer typed one. No two Tracks share a Song: the check
    /// and the write happen under one hold of the database, so two requests
    /// for the same Song cannot both succeed. It is not a unique index,
    /// because a library from before the rule may hold duplicates, which stay.
    pub fn save_song(&self, id: &TrackId, song: &TrackSong) -> Result<Track> {
        let (artist, title) = (song.artist.trim(), song.title.trim());
        let ids = serde_json::to_string(&song.provider_ids).expect("provider ids serialize");
        self.with_db(|db| -> Result<()> {
            let tx = db.unchecked_transaction().map_err(database)?;
            let track = tx
                .query_row(
                    &format!("SELECT {} FROM tracks WHERE id = ?1", super::TRACK_COLUMNS),
                    [&id.0],
                    super::track_from_row,
                )
                .optional()
                .map_err(database)?
                .ok_or_else(super::track_not_found)?;
            let current = track.song.as_ref().is_some_and(|song| song.artist == artist && song.title == title);
            if !current {
                let other: Option<String> = tx
                    .query_row(
                        "SELECT title FROM tracks WHERE coalesce(song_artist, '') = ?1 AND song_title = ?2 AND id != ?3
                         ORDER BY created_at, rowid LIMIT 1",
                        params![artist, title, id.0],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(database)?;
                if let Some(other) = other {
                    return Err(song_in_library(&other));
                }
            }
            tx.execute(
                "UPDATE tracks SET song_artist = ?2, song_title = ?3, song_provider_ids = ?4, song_album_art_url = ?5,
                 artist = CASE WHEN artist_edited THEN artist ELSE ?2 END, updated_at = ?6 WHERE id = ?1",
                params![id.0, artist, title, ids, song.album_art_url, now_ms()],
            )
            .map_err(database)?;
            tx.commit().map_err(database)
        })?;
        self.track(id)
    }

    /// Saves the provider new Tracks start on.
    pub fn save_default_lyrics_provider(&self, name: LyricsProviderName) -> Result<()> {
        self.with_db(|db| {
            db.execute(
                "INSERT INTO settings (id, default_lyrics_provider, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(id) DO UPDATE SET default_lyrics_provider = excluded.default_lyrics_provider,
                 updated_at = excluded.updated_at",
                params![SETTINGS_ROW_ID, name.as_str(), now_ms()],
            )
        })
        .map_err(database)?;
        Ok(())
    }

    /// A Track's Lyrics, for the Sing screen and the Lyrics panel.
    pub fn track_lyrics_only(&self, id: &TrackId) -> Result<Option<Lyrics>> {
        self.track(id)?;
        self.lyrics(id)
    }
}

/// The Lyrics settings, with the saved default checked against what this
/// Akapela offers.
pub fn lyrics_settings(library: &Library, services: &Services) -> Result<LyricsSettings> {
    Ok(services.lyrics_settings(library.settings()?.default_lyrics_provider))
}

/// Saves the default provider for new Tracks; one this Akapela cannot offer is refused.
pub fn set_default_lyrics_provider(
    library: &Library,
    services: &Services,
    name: LyricsProviderName,
) -> Result<LyricsSettings> {
    if !services.offers(name) {
        return Err(unavailable(name));
    }
    library.save_default_lyrics_provider(name)?;
    lyrics_settings(library, services)
}

/// The Songs that might be this Track's, best first, from its Lyrics
/// Provider. A guess the singer typed wins; otherwise the confirmed Song is
/// tried, then the artist and title read out of the Track's title, both ways
/// round. The first guess the provider recognises is the one that comes back,
/// so the panel knows what to put in its fields. A Track on Manual searches
/// nowhere: its Song is whatever the singer says.
pub async fn search_songs(
    library: &Library,
    services: &Services,
    id: &TrackId,
    requested: SongGuess,
) -> Result<SongSearch> {
    let track = library.track(id)?;
    let guesses = match requested.title.trim() {
        "" => {
            let mut guesses: Vec<SongGuess> = track
                .song
                .iter()
                .map(|song| SongGuess { artist: song.artist.clone(), title: song.title.clone() })
                .collect();
            guesses.extend(guess_songs(&track.title));
            guesses
        }
        title => vec![SongGuess { artist: requested.artist.trim().to_owned(), title: title.to_owned() }],
    };
    let first = guesses.first().cloned().unwrap_or(SongGuess { artist: String::new(), title: String::new() });
    let empty = SongSearch {
        artist: first.artist.clone(),
        title: first.title.clone(),
        provider: track.lyrics_provider,
        matches: vec![],
    };
    let Some(provider) = services.lyrics_provider(track.lyrics_provider).filter(|_| !first.title.is_empty()) else {
        return Ok(empty);
    };
    for guess in guesses {
        let query = SongSearchQuery { guess: guess.clone(), duration_ms: track.duration_ms };
        let matches = provider.search_songs(query).await?;
        if !matches.is_empty() {
            return Ok(SongSearch { artist: guess.artist, title: guess.title, provider: provider.name(), matches });
        }
    }
    Ok(empty)
}

/// Fetches a Track's Lyrics, which is what picking a provider and asking
/// again both come down to. The provider becomes the Track's. Manual is not
/// fetched from: choosing it says the singer will type the words. A Track
/// with no confirmed Song only remembers where to look.
pub async fn fetch_lyrics(
    library: &Library,
    services: &Services,
    id: &TrackId,
    fetch: LyricsFetch,
) -> Result<TrackLyrics> {
    let track = library.track(id)?;
    let name = fetch.provider.unwrap_or(track.lyrics_provider);
    if fetch.provider.is_some() && !services.offers(name) {
        return Err(unavailable(name));
    }
    let song = track.song.clone();
    let fetching = name != LyricsProviderName::Manual && song.is_some();
    if fetching && !fetch.overwrite_manual && library.overwrites_manual_lyrics(id, name)? {
        return Err(manual_lyrics_overwrite());
    }
    library.save_lyrics_provider(id, name)?;
    let Some(song) = song.filter(|_| fetching) else {
        return library.track_lyrics(id, None);
    };
    // A Track left on a provider this Akapela has since lost says so, rather
    // than leaving the singer wondering why nothing arrived.
    let Some(provider) = services.lyrics_provider(name) else {
        return library.track_lyrics(id, Some(unavailable(name)));
    };
    let (found, error) = match provider.fetch_lyrics(song).await {
        Ok(found) => (found, None),
        Err(error) => (None, Some(error)),
    };
    // The Lyrics always belong to the Song confirmed, so the ones before go
    // even when nothing arrives. Asking again is how a singer retries.
    library.replace_lyrics(id, found.map(|found| (name, found)))?;
    library.track_lyrics(id, error)
}

/// Confirms the Song a Track represents and fetches its Lyrics from the
/// Track's provider, replacing whatever it had. A Song that came with album
/// art brings it to the cover. Nothing is stored when refused: a Song another
/// Track has is refused before the singer is asked about typed Lyrics.
pub async fn confirm_song(
    library: &Library,
    services: &Services,
    id: &TrackId,
    song: TrackSong,
    overwrite_manual: bool,
) -> Result<TrackLyrics> {
    library.check_song_free(id, &song)?;
    let track = library.track(id)?;
    if !overwrite_manual && library.overwrites_manual_lyrics(id, track.lyrics_provider)? {
        return Err(manual_lyrics_overwrite());
    }
    let saved = library.save_song(id, &song)?;
    if let Some(url) = saved.song.as_ref().and_then(|song| song.album_art_url.clone()) {
        with_album_art(library, services, id, &url).await?;
    }
    fetch_lyrics(library, services, id, LyricsFetch { provider: None, overwrite_manual: true }).await
}

/// Puts album art on the Track's cover, unless the singer picked a cover of
/// their own. Art that will not load, or is not an image, leaves the cover
/// alone: the Song is confirmed all the same.
pub(super) async fn with_album_art(library: &Library, services: &Services, id: &TrackId, url: &str) -> Result<()> {
    if library.track(id)?.cover_edited {
        return Ok(());
    }
    let Ok(image) = services.images.fetch(url.to_owned()).await else {
        return Ok(());
    };
    if image.bytes.is_empty() || image.bytes.len() > MAX_COVER_BYTES {
        return Ok(());
    }
    let Some(extension) = cover_extension(&crate::providers::media_type(&image.content_type), url) else {
        return Ok(());
    };
    // Asked again after the fetch: the singer may have uploaded a cover meanwhile.
    if library.track(id)?.cover_edited {
        return Ok(());
    }
    library.write_cover(id, &image.bytes, extension, false)
}
