//! A Track's identity and states, what a singer can rename, which uploads are
//! accepted, and the Audio Format a Track's audio is stored in.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Adjustments, BackingSource, Error, LyricsProviderName, Result, SeparationModel, StemLevels};

/// A Track's identifier: a UUID, so ids never collide across devices.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TrackId(pub String);

/// A Take's identifier, made the same way.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TakeId(pub String);

impl std::fmt::Display for TrackId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::fmt::Display for TakeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

macro_rules! text_enum {
    ($(#[$doc:meta])* $name:ident { $($variant:ident = $text:literal),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name { $(#[serde(rename = $text)] $variant,)* }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant,)*];
            pub fn as_str(self) -> &'static str {
                match self { $($name::$variant => $text,)* }
            }
            pub fn parse(text: &str) -> Option<$name> {
                match text { $($text => Some($name::$variant),)* _ => None }
            }
        }
    };
}
pub(crate) use text_enum;

text_enum!(
    /// Where a Track's audio came from.
    SourceKind { Upload = "upload", Youtube = "youtube" }
);
text_enum!(ImportState { Importing = "importing", Ready = "ready", Failed = "failed" });
text_enum!(
    /// How far vocal removal has got: `none` until the singer asks, and back
    /// to `none` when the Stems are deleted.
    SeparationState { None = "none", Separating = "separating", Ready = "ready", Failed = "failed" }
);
text_enum!(
    /// What a Track's Backing Track master and Stems are stored as (ADR 0016).
    /// Files already written keep theirs; readers take each file as they find it.
    AudioFormat { Wav = "wav", Flac = "flac", Mp3 = "mp3" }
);

// `text_enum!` makes the enum, so its default can't be a derive.
#[allow(clippy::derivable_impls)]
impl Default for AudioFormat {
    fn default() -> Self {
        AudioFormat::Wav
    }
}

impl AudioFormat {
    pub fn label(self) -> &'static str {
        match self {
            AudioFormat::Wav => "WAV",
            AudioFormat::Flac => "FLAC",
            AudioFormat::Mp3 => "MP3",
        }
    }
}

pub const INVALID_AUDIO_FORMAT_MESSAGE: &str = "An Audio Format is one of wav, flac, mp3.";

/// The confirmed Song embedded on a Track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackSong {
    pub artist: String,
    pub title: String,
    pub provider_ids: crate::SongProviderIds,
    pub album_art_url: Option<String>,
}

/// An entry in the library, created by importing one Source. Every file it
/// owns lives under `tracks/<id>/`; the paths stored here are relative to that.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: TrackId,
    pub title: String,
    pub artist: Option<String>,
    /// Length of the Backing Track; `None` until the import has run.
    pub duration_ms: Option<i64>,
    pub cover_path: Option<String>,
    pub source_kind: SourceKind,
    /// The YouTube URL, or the original upload's file name.
    pub source_ref: String,
    pub import_state: ImportState,
    pub separation_state: SeparationState,
    pub backing_source: BackingSource,
    pub stem_levels: StemLevels,
    pub stems_model: Option<SeparationModel>,
    pub adjustments: Adjustments,
    pub song: Option<TrackSong>,
    pub lyrics_provider: LyricsProviderName,
    pub lyrics_offset_ms: i64,
    pub title_edited: bool,
    pub artist_edited: bool,
    pub cover_edited: bool,
    /// Milliseconds since the Unix epoch.
    pub created_at: i64,
    pub updated_at: i64,
}

/// A Track as the Library lists it: with its latest import Job, whose
/// progress and error its card shows, and its latest Separation's Job, which
/// the card links to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackWithJob {
    #[serde(flatten)]
    pub track: Track,
    pub job: Option<crate::Job>,
    pub separation_job_id: Option<String>,
}

impl AsRef<Track> for TrackWithJob {
    fn as_ref(&self) -> &Track {
        &self.track
    }
}

impl TrackWithJob {
    /// A Playlist Import's Track that found nothing on YouTube: retrying it needs a link from the singer.
    pub fn needs_youtube_link(&self) -> bool {
        self.track.source_kind == SourceKind::Youtube && self.track.source_ref.is_empty()
    }
}

/// What a singer can rename on a Track: the names the library lists it by,
/// not the confirmed Song.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackDetails {
    pub title: String,
    pub artist: Option<String>,
}

/// Longer than any YouTube title or file name a Track is imported with.
pub const TRACK_FIELD_MAX_LENGTH: usize = 300;
pub const INVALID_TRACK_DETAILS_MESSAGE: &str =
    "A Track needs a title, and its title and artist can each be at most 300 characters.";

impl TrackDetails {
    /// A title and artist from a request, trimmed, with a blank artist as none.
    pub fn parse(body: &Value) -> Result<TrackDetails> {
        let invalid = || Error::invalid(INVALID_TRACK_DETAILS_MESSAGE);
        let title = body.get("title").and_then(Value::as_str).ok_or_else(invalid)?;
        let artist = match body.get("artist") {
            None | Some(Value::Null) => None,
            Some(Value::String(artist)) => Some(artist.as_str()),
            Some(_) => return Err(invalid()),
        };
        TrackDetails::new(title, artist)
    }

    /// A title and artist as the singer typed them, trimmed, with a blank
    /// artist as none. Refused when the title is blank or either is too long.
    pub fn new(title: &str, artist: Option<&str>) -> Result<TrackDetails> {
        let invalid = || Error::invalid(INVALID_TRACK_DETAILS_MESSAGE);
        let title = title.trim();
        let artist = artist.map(str::trim).filter(|a| !a.is_empty());
        let too_long = |text: &str| text.chars().count() > TRACK_FIELD_MAX_LENGTH;
        if title.is_empty() || too_long(title) || artist.is_some_and(too_long) {
            return Err(invalid());
        }
        Ok(TrackDetails { title: title.to_owned(), artist: artist.map(str::to_owned) })
    }
}

/// Upload extensions Akapela accepts.
pub const UPLOAD_EXTENSIONS: [&str; 5] = ["mp3", "m4a", "wav", "flac", "ogg"];
pub const UNSUPPORTED_UPLOAD_MESSAGE: &str = "Unsupported file type. Upload mp3, m4a, wav, flac, or ogg.";

/// The lower-cased supported extension of a file name, or `None` when the type is not supported.
pub fn upload_extension(file_name: &str) -> Option<String> {
    let (_, extension) = file_name.rsplit_once('.')?;
    let extension = extension.to_lowercase();
    UPLOAD_EXTENSIONS.contains(&extension.as_str()).then_some(extension)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn track_details_are_trimmed_and_a_blank_artist_is_none() {
        assert_eq!(
            TrackDetails::parse(&json!({ "title": "  Song ", "artist": "  " })).unwrap(),
            TrackDetails { title: "Song".into(), artist: None }
        );
        assert_eq!(
            TrackDetails::parse(&json!({ "title": "S", "artist": " A " })).unwrap().artist.as_deref(),
            Some("A")
        );
        for bad in [
            json!({ "title": "  " }),
            json!({ "artist": "A" }),
            json!({ "title": "S", "artist": 3 }),
            json!({ "title": "x".repeat(301) }),
            json!({ "title": "S", "artist": "x".repeat(301) }),
        ] {
            assert!(TrackDetails::parse(&bad).is_err(), "{bad}");
        }
        assert!(TrackDetails::parse(&json!({ "title": "x".repeat(300) })).is_ok());
    }

    #[test]
    fn only_supported_uploads_have_an_extension() {
        assert_eq!(upload_extension("Song.MP3").as_deref(), Some("mp3"));
        assert_eq!(upload_extension("a.b.flac").as_deref(), Some("flac"));
        assert_eq!(upload_extension("notes.txt"), None);
        assert_eq!(upload_extension("noextension"), None);
    }

    #[test]
    fn audio_formats_read_as_the_settings_store_them() {
        assert_eq!(AudioFormat::parse("flac"), Some(AudioFormat::Flac));
        assert_eq!(AudioFormat::parse("ogg"), None);
        assert_eq!(AudioFormat::default(), AudioFormat::Wav);
        assert_eq!(AudioFormat::Mp3.label(), "MP3");
    }
}
