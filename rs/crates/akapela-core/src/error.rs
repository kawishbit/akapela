//! Every failure a singer can be shown, as a stable code the UI turns into
//! words (ADR 0014). The English message is kept for logs and for the Details
//! under a failure; the code and its parameters are what the UI reads.
//!
//! Codes are coarse on purpose: two failures share one when telling them apart
//! wouldn't change what the singer does next. Each code's parameter names match
//! the `errors.<code>` entry in `i18n/locales/en.json`, which a test checks.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

macro_rules! error_codes {
    ($($(#[$doc:meta])* $code:ident => [$($param:literal),*],)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        #[allow(non_camel_case_types)]
        pub enum ErrorCode {
            $($(#[$doc])* $code,)*
        }

        impl ErrorCode {
            pub const ALL: &'static [ErrorCode] = &[$(ErrorCode::$code,)*];

            /// The names of this code's parameters.
            pub fn params(self) -> &'static [&'static str] {
                match self { $(ErrorCode::$code => &[$($param),*],)* }
            }

            /// The code as the wire and the locale files spell it.
            pub fn as_str(self) -> &'static str {
                match self { $(ErrorCode::$code => stringify!($code),)* }
            }

            pub fn parse(text: &str) -> Option<ErrorCode> {
                match text { $(stringify!($code) => Some(ErrorCode::$code),)* _ => None }
            }
        }
    };
}

error_codes! {
    /// Anything without a code of its own: "Something went wrong", with the raw text as Details.
    unexpected => [],
    // Jobs: what an import, a Separation, or a Mix can run into.
    diskFull => [],
    /// A program Akapela runs (yt-dlp) isn't installed or can't be found.
    toolMissing => ["tool"],
    jsRuntimeMissing => [],
    jsRuntimeFailed => [],
    videoUnavailable => [],
    sourceNotFound => [],
    sourceIsPlaylist => [],
    ytDlpFailed => [],
    ytDlpDownloadFailed => [],
    modelDownloadFailed => ["model"],
    audioUndecodable => [],
    noYoutubeMatch => ["artist", "title"],
    // Playlist Import.
    playlistTooLong => ["total"],
    playlistNotFound => [],
    playlistUnreadable => [],
    unsupportedYoutubeList => [],
    // Requests.
    /// A request the app's own screens never send. Its English says which part.
    invalidRequest => [],
    noFileUploaded => [],
    unsupportedUpload => [],
    invalidYoutubeUrl => [],
    invalidPlaylistLink => [],
    youtubeLinkNeeded => [],
    trackNotFound => [],
    takeNotFound => [],
    mixNotFound => [],
    presetNotFound => [],
    jobNotFound => [],
    queueEntryGone => [],
    memoNotFound => [],
    memoNotExported => [],
    memoPresetNotFound => [],
    memoPresetNameTaken => [],
    memoPresetBuiltIn => [],
    fileNotFound => [],
    mixNotReady => [],
    trackNotImported => [],
    alreadySeparating => [],
    notRetryable => [],
    jobFinished => [],
    jobTargetGone => [],
    noStems => [],
    tempoLocked => [],
    coverWhileImporting => [],
    coverTooLarge => ["megabytes"],
    unsupportedCover => [],
    presetNameTaken => [],
    presetBuiltIn => [],
    manualLyricsOverwrite => [],
    /// Another Track already has this Song.
    songInLibrary => ["title"],
    restoreNeedsConfirmation => [],
    invalidBackup => [],
    ytDlpNotManaged => [],
    // Lyrics.
    lyricsProviderUnreachable => ["provider"],
    lyricsProviderUnavailable => ["provider"],
}

impl std::fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a coded failure carries across the wire: in an API error's `data`, or
/// a Job's `error_code` and `error_params` columns.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CodedFailure {
    pub code: ErrorCode,
    #[serde(default)]
    pub params: Map<String, Value>,
}

impl CodedFailure {
    pub fn new(code: ErrorCode) -> CodedFailure {
        CodedFailure { code, params: Map::new() }
    }

    pub fn with(mut self, name: &str, value: impl Into<Value>) -> CodedFailure {
        debug_assert!(self.code.params().contains(&name), "{} has no parameter {name}", self.code);
        self.params.insert(name.to_owned(), value.into());
        self
    }
}

/// A failure anywhere in the core: its code for the singer, and the English
/// for logs and Details.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("{message}")]
pub struct Error {
    pub failure: CodedFailure,
    pub message: String,
}

impl Error {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Error {
        Error { failure: CodedFailure::new(code), message: message.into() }
    }

    pub fn coded(failure: CodedFailure, message: impl Into<String>) -> Error {
        Error { failure, message: message.into() }
    }

    /// A request that could not be parsed: `invalidRequest`, with the English saying why.
    pub fn invalid(message: impl Into<String>) -> Error {
        Error::new(ErrorCode::invalidRequest, message)
    }

    /// Anything without a code of its own, unless it is a full disk, which
    /// says so the same way whichever write hit it.
    pub fn unexpected(message: impl Into<String>) -> Error {
        let message = message.into();
        if is_disk_full(&message) {
            Error::new(ErrorCode::diskFull, message)
        } else {
            Error::new(ErrorCode::unexpected, message)
        }
    }

    pub fn code(&self) -> ErrorCode {
        self.failure.code
    }
}

pub(crate) fn is_disk_full(message: &str) -> bool {
    message.contains("ENOSPC") || message.contains("No space left on device") || message.contains("not enough space")
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Error {
        if error.kind() == std::io::ErrorKind::StorageFull {
            return Error::new(ErrorCode::diskFull, error.to_string());
        }
        Error::unexpected(error.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Error {
        Error::unexpected(format!("JSON: {error}"))
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_round_trip_through_their_wire_spelling() {
        for &code in ErrorCode::ALL {
            assert_eq!(ErrorCode::parse(code.as_str()), Some(code));
            assert_eq!(serde_json::to_value(code).unwrap(), Value::String(code.as_str().into()));
        }
        assert_eq!(ErrorCode::parse("nope"), None);
    }

    /// The locale file is what the UI renders a code with, so every code needs
    /// an entry there that uses exactly its parameters, and nothing else
    /// under `errors` but the shared Details label.
    #[test]
    fn every_code_has_an_english_sentence_with_its_parameters() {
        let en: Value = serde_json::from_str(include_str!("../../../../i18n/locales/en.json")).unwrap();
        let errors = en["errors"].as_object().unwrap();
        for &code in ErrorCode::ALL {
            let sentence =
                errors.get(code.as_str()).and_then(Value::as_str).unwrap_or_else(|| panic!("no errors.{code}"));
            let mut used: Vec<&str> =
                sentence.split('{').skip(1).filter_map(|part| part.split_once('}').map(|(name, _)| name)).collect();
            used.sort();
            used.dedup();
            let mut expected = code.params().to_vec();
            expected.sort();
            assert_eq!(used, expected, "errors.{code} uses the wrong parameters");
        }
        let extra: Vec<&String> =
            errors.keys().filter(|key| *key != "details" && ErrorCode::parse(key).is_none()).collect();
        assert!(extra.is_empty(), "en.json has errors with no code: {extra:?}");
    }

    #[test]
    fn a_full_disk_says_so_whatever_raised_it() {
        assert_eq!(Error::unexpected("write failed: ENOSPC").code(), ErrorCode::diskFull);
        assert_eq!(Error::unexpected("No space left on device (os error 28)").code(), ErrorCode::diskFull);
        assert_eq!(Error::unexpected("boom").code(), ErrorCode::unexpected);
        let io = std::io::Error::from(std::io::ErrorKind::StorageFull);
        assert_eq!(Error::from(io).code(), ErrorCode::diskFull);
    }

    #[test]
    fn a_failure_serializes_as_code_and_params() {
        let failure = CodedFailure::new(ErrorCode::modelDownloadFailed).with("model", "Inst_Main");
        assert_eq!(
            serde_json::to_value(&failure).unwrap(),
            serde_json::json!({ "code": "modelDownloadFailed", "params": { "model": "Inst_Main" } })
        );
    }
}
