//! The app's words, from the locale files the Nuxt app used, as they are:
//! nested keys, `{param}` parameters, and `a | b` plurals read the way
//! vue-i18n read them. English is the source of truth; any other Language
//! falls back to it a key at a time (ADR 0014).

use std::collections::HashMap;
use std::sync::LazyLock;

use serde_json::Value;

use crate::{CodedFailure, Error, ErrorCode};

const EN: &str = include_str!("../../../../i18n/locales/en.json");
const ID: &str = include_str!("../../../../i18n/locales/id.json");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Language {
    #[default]
    En,
    Id,
}

impl Language {
    pub const ALL: [Language; 2] = [Language::En, Language::Id];

    pub fn as_str(self) -> &'static str {
        match self {
            Language::En => "en",
            Language::Id => "id",
        }
    }

    pub fn parse(text: &str) -> Option<Language> {
        match text {
            "en" => Some(Language::En),
            "id" => Some(Language::Id),
            _ => None,
        }
    }

    /// The Language named in its own words, which is how a picker lists it.
    pub fn name(self) -> &'static str {
        match self {
            Language::En => "English",
            Language::Id => "Bahasa Indonesia",
        }
    }

    fn source(self) -> &'static str {
        match self {
            Language::En => EN,
            Language::Id => ID,
        }
    }
}

/// The Web App keeps the singer's Language in this cookie.
pub const LANGUAGE_COOKIE: &str = "akapela-language";

/// The first of the system's or browser's languages Akapela has, or English.
/// Only the primary subtag counts, so `id-ID` is Indonesian; Malay is not.
pub fn preferred_language<'a>(preferred: impl IntoIterator<Item = &'a str>) -> Language {
    preferred
        .into_iter()
        .find_map(|tag| Language::parse(&tag.split(['-', '_']).next().unwrap_or("").to_lowercase()))
        .unwrap_or_default()
}

/// The singer's own pick when there is one, otherwise the system's.
pub fn resolve_language<'a>(chosen: Option<&str>, preferred: impl IntoIterator<Item = &'a str>) -> Language {
    chosen.and_then(Language::parse).unwrap_or_else(|| preferred_language(preferred))
}

/// An `Accept-Language` header as a list of tags, most preferred first.
pub fn parse_accept_language(header: &str) -> Vec<String> {
    let mut tags: Vec<(String, f64, usize)> = header
        .split(',')
        .enumerate()
        .filter_map(|(index, part)| {
            let mut pieces = part.trim().split(';');
            let tag = pieces.next()?.trim();
            let quality = pieces
                .map(str::trim)
                .find_map(|param| param.strip_prefix("q="))
                .map_or(1.0, |q| q.parse::<f64>().unwrap_or(f64::NAN));
            (!tag.is_empty() && tag != "*" && quality > 0.0).then(|| (tag.to_owned(), quality, index))
        })
        .collect();
    tags.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.2.cmp(&b.2)));
    tags.into_iter().map(|(tag, ..)| tag).collect()
}

type Messages = HashMap<String, String>;

fn flatten(value: &Value, prefix: &str, into: &mut Messages) {
    match value {
        Value::String(text) => {
            into.insert(prefix.to_owned(), text.clone());
        }
        Value::Object(map) => {
            for (key, child) in map {
                let path = if prefix.is_empty() { key.clone() } else { format!("{prefix}.{key}") };
                flatten(child, &path, into);
            }
        }
        _ => {}
    }
}

/// Every string in a locale file, by its dotted key.
pub fn messages(language: Language) -> &'static Messages {
    static LOADED: LazyLock<[Messages; 2]> = LazyLock::new(|| {
        Language::ALL.map(|language| {
            let value: Value = serde_json::from_str(language.source()).expect("the locale files are valid JSON");
            let mut messages = Messages::new();
            flatten(&value, "", &mut messages);
            messages
        })
    });
    &LOADED[language as usize]
}

/// A parameter's value, written into a message.
#[derive(Clone, Debug, PartialEq)]
pub enum Param {
    Text(String),
    Number(f64),
}

impl std::fmt::Display for Param {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Param::Text(text) => f.write_str(text),
            Param::Number(n) if n.fract() == 0.0 && n.abs() < 1e15 => write!(f, "{}", *n as i64),
            Param::Number(n) => write!(f, "{n}"),
        }
    }
}

impl From<&str> for Param {
    fn from(text: &str) -> Param {
        Param::Text(text.to_owned())
    }
}
impl From<String> for Param {
    fn from(text: String) -> Param {
        Param::Text(text)
    }
}
impl From<&String> for Param {
    fn from(text: &String) -> Param {
        Param::Text(text.clone())
    }
}
macro_rules! number_param {
    ($($t:ty),*) => { $(impl From<$t> for Param { fn from(n: $t) -> Param { Param::Number(n as f64) } })* };
}
number_param!(i32, i64, u32, u64, usize, f32, f64);

impl From<&Value> for Param {
    fn from(value: &Value) -> Param {
        match value {
            Value::Number(n) => Param::Number(n.as_f64().unwrap_or(0.0)),
            Value::String(text) => Param::Text(text.clone()),
            other => Param::Text(other.to_string()),
        }
    }
}

/// Words in one Language.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Translator {
    pub language: Language,
}

impl Translator {
    pub fn new(language: Language) -> Translator {
        Translator { language }
    }

    /// The message for `key`, in this Language or else English, or the key
    /// itself when neither has it, which is what vue-i18n showed.
    pub fn raw(&self, key: &str) -> Option<&'static str> {
        messages(self.language).get(key).or_else(|| messages(Language::En).get(key)).map(String::as_str)
    }

    pub fn has(&self, key: &str) -> bool {
        self.raw(key).is_some()
    }

    /// The message for `key` with its parameters filled in.
    pub fn t(&self, key: &str) -> String {
        self.with(key, &[])
    }

    pub fn with(&self, key: &str, params: &[(&str, Param)]) -> String {
        match self.raw(key) {
            Some(message) => interpolate(message.split(" | ").next().unwrap_or(message), params, None),
            None => key.to_owned(),
        }
    }

    /// A plural message: `one | many`, or `none | one | many`, chosen by
    /// `count` as vue-i18n chose. `{count}` and `{n}` are `count` unless given.
    pub fn plural(&self, key: &str, count: i64, params: &[(&str, Param)]) -> String {
        let Some(message) = self.raw(key) else { return key.to_owned() };
        let choices: Vec<&str> = message.split('|').map(str::trim).collect();
        let index = plural_index(count, choices.len());
        interpolate(choices[index.min(choices.len() - 1)], params, Some(count))
    }
}

/// vue-i18n's default rule.
fn plural_index(count: i64, choices: usize) -> usize {
    let count = count.unsigned_abs() as usize;
    if choices == 2 {
        if count == 1 { 0 } else { 1 }
    } else if count == 0 {
        0
    } else {
        count.min(2)
    }
}

fn interpolate(message: &str, params: &[(&str, Param)], count: Option<i64>) -> String {
    let mut out = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            out.push_str(&rest[open..]);
            return out;
        };
        let name = after[..close].trim();
        match params.iter().find(|(key, _)| *key == name) {
            Some((_, value)) => out.push_str(&value.to_string()),
            None if (name == "count" || name == "n") && count.is_some() => out.push_str(&count.unwrap().to_string()),
            None => {}
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    out
}

/// A failure as the singer reads it: a sentence in their Language and, when
/// there was no code for it, the raw text, which the UI shows under Details.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErrorText {
    pub message: String,
    pub details: Option<String>,
}

impl ErrorText {
    /// A failure the app raised itself, which has nothing more to show.
    pub fn plain(message: impl Into<String>) -> ErrorText {
        ErrorText { message: message.into(), details: None }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DescribeOptions<'a> {
    /// Keep the raw text as Details even when the code has words of its own.
    pub keep_details: bool,
    /// What to say in place of "Something went wrong" when there is no code.
    pub headline: Option<&'a str>,
}

impl Translator {
    /// The words for a coded failure. `unexpected` reads as "Something went
    /// wrong", with `raw` as the Details.
    pub fn describe_failure(
        &self,
        failure: Option<&CodedFailure>,
        raw: Option<&str>,
        options: DescribeOptions,
    ) -> ErrorText {
        let details = raw.map(str::trim).filter(|raw| !raw.is_empty()).map(str::to_owned);
        if let Some(failure) = failure.filter(|failure| failure.code != ErrorCode::unexpected) {
            let params: Vec<(&str, Param)> =
                failure.params.iter().map(|(key, value)| (key.as_str(), value.into())).collect();
            let message = self.with(&format!("errors.{}", failure.code.as_str()), &params);
            return ErrorText { message, details: if options.keep_details { details } else { None } };
        }
        ErrorText { message: options.headline.map_or_else(|| self.t("errors.unexpected"), str::to_owned), details }
    }

    /// A failed Job's reason. The raw text always stays under Details: a
    /// tool's own output is what a bug report needs.
    pub fn describe_job_failure(&self, job: &crate::Job) -> ErrorText {
        let failure =
            job.error_code.map(|code| CodedFailure { code, params: job.error_params.clone().unwrap_or_default() });
        self.describe_failure(
            failure.as_ref(),
            job.error.as_deref(),
            DescribeOptions { keep_details: true, headline: None },
        )
    }

    /// The words for an error a backend returned. `invalidRequest` means a
    /// bug or a hand-made request, and `invalidBackup` a file that isn't one;
    /// either way the English says what was wrong, so it stays as Details.
    pub fn describe_error(&self, error: &Error, headline: Option<&str>) -> ErrorText {
        let keep_details = matches!(error.code(), ErrorCode::invalidRequest | ErrorCode::invalidBackup);
        self.describe_failure(Some(&error.failure), Some(&error.message), DescribeOptions { keep_details, headline })
    }
}

/// How complete a Language other than English is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completeness {
    pub total: usize,
    pub translated: usize,
    /// Keys English has and this Language doesn't.
    pub missing: Vec<String>,
    /// Keys this Language has and English doesn't, left behind by a rename.
    pub stale: Vec<String>,
}

pub fn completeness(language: Language) -> Completeness {
    let english = messages(Language::En);
    let other = messages(language);
    let mut missing: Vec<String> = english.keys().filter(|key| !other.contains_key(*key)).cloned().collect();
    let mut stale: Vec<String> = other.keys().filter(|key| !english.contains_key(*key)).cloned().collect();
    missing.sort();
    stale.sort();
    Completeness { total: english.len(), translated: english.len() - missing.len(), missing, stale }
}

impl Completeness {
    pub fn report(&self, language: Language) -> String {
        let percent = (self.translated * 100).checked_div(self.total).unwrap_or(100);
        let mut lines = vec![format!("{}: {percent}% ({} of {})", language.as_str(), self.translated, self.total)];
        lines.extend(self.missing.iter().map(|key| format!("  missing: {key}")));
        lines.extend(self.stale.iter().map(|key| format!("  stale: {key}")));
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EN_T: Translator = Translator { language: Language::En };

    #[test]
    fn the_system_language_picks_indonesian_by_its_primary_subtag() {
        assert_eq!(preferred_language(["id"]), Language::Id);
        assert_eq!(preferred_language(["id-ID"]), Language::Id);
        assert_eq!(preferred_language(["ID-id"]), Language::Id);
        assert_eq!(preferred_language(["id_ID"]), Language::Id);
        assert_eq!(preferred_language(["ms-MY"]), Language::En);
        assert_eq!(preferred_language(["fr-FR", "fr"]), Language::En);
        assert_eq!(preferred_language([]), Language::En);
        assert_eq!(preferred_language(["fr", "id-ID", "en"]), Language::Id);
        assert_eq!(preferred_language(["en-GB", "id"]), Language::En);
        assert_eq!(preferred_language(["idx"]), Language::En);
        assert_eq!(resolve_language(Some("id"), ["en"]), Language::Id);
        assert_eq!(resolve_language(Some("fr"), ["id"]), Language::Id);
        assert_eq!(resolve_language(None, ["en"]), Language::En);
    }

    #[test]
    fn accept_language_is_read_most_preferred_first() {
        assert_eq!(parse_accept_language("fr;q=0.5, id-ID, en;q=0.8, *;q=0.1"), ["id-ID", "en", "fr"]);
        assert_eq!(parse_accept_language("en;q=0, id"), ["id"]);
        assert!(parse_accept_language("").is_empty());
    }

    #[test]
    fn messages_are_found_by_nested_key_with_parameters() {
        assert_eq!(EN_T.t("errors.unexpected"), "Something went wrong.");
        assert_eq!(
            EN_T.with("errors.toolMissing", &[("tool", "yt-dlp".into())]),
            "yt-dlp isn't installed on the server, or isn't on its PATH."
        );
        assert_eq!(EN_T.t("no.such.key"), "no.such.key");
    }

    #[test]
    fn plurals_choose_as_vue_i18n_chose() {
        let key = "playlistImport.count";
        if EN_T.has(key) {
            assert_eq!(EN_T.plural(key, 1, &[]), "1 song");
            assert_eq!(EN_T.plural(key, 3, &[]), "3 songs");
            assert_eq!(EN_T.plural(key, 0, &[]), "0 songs");
        }
        assert_eq!(plural_index(0, 3), 0);
        assert_eq!(plural_index(1, 3), 1);
        assert_eq!(plural_index(7, 3), 2);
        assert_eq!(interpolate("{a} and {count}", &[("a", 2.into())], Some(5)), "2 and 5");
    }

    #[test]
    fn another_language_falls_back_to_english_a_key_at_a_time() {
        let id = Translator::new(Language::Id);
        for key in messages(Language::En).keys() {
            assert!(id.raw(key).is_some(), "{key}");
        }
        assert_ne!(id.t("errors.unexpected"), "", "Indonesian has its own words");
    }

    #[test]
    fn errors_read_as_the_nuxt_app_read_them() {
        let none = DescribeOptions::default();
        assert_eq!(
            EN_T.describe_failure(None, Some("Server Error"), none),
            ErrorText { message: "Something went wrong.".into(), details: Some("Server Error".into()) }
        );
        let job = crate::Job {
            id: "j".into(),
            job_type: crate::JobType::Separate,
            target_id: None,
            state: crate::JobState::Failed,
            progress: 0,
            error: Some("Error: HTTP 503".into()),
            error_code: Some(ErrorCode::modelDownloadFailed),
            error_params: Some(serde_json::json!({ "model": "Inst_HQ_3" }).as_object().unwrap().clone()),
            created_at: 0,
            started_at: None,
            finished_at: None,
            trace_parent: None,
            separation_model: None,
            detail: None,
            playlist_import_id: None,
            playlist_import_name: None,
            playlist_import_separate: None,
        };
        assert_eq!(
            EN_T.describe_job_failure(&job),
            ErrorText {
                message:
                    "The Separation Model Inst_HQ_3 couldn't be downloaded. Check the server's connection, then retry."
                        .into(),
                details: Some("Error: HTTP 503".into())
            }
        );
        let old = crate::Job {
            error_code: None,
            error_params: None,
            error: Some("RuntimeError: yt-dlp exited 1".into()),
            ..job.clone()
        };
        assert_eq!(EN_T.describe_job_failure(&old).details.as_deref(), Some("RuntimeError: yt-dlp exited 1"));
        let unexpected = crate::Job { error_code: Some(ErrorCode::unexpected), error: None, ..job };
        assert_eq!(EN_T.describe_job_failure(&unexpected), ErrorText::plain("Something went wrong."));

        let coded = Error::new(ErrorCode::sourceNotFound, "yt-dlp found nothing");
        assert_eq!(
            EN_T.describe_error(&coded, Some("Import failed.")),
            ErrorText::plain("There's nothing to import at that link.")
        );
        let uncoded = Error::unexpected("net::ERR_CONNECTION_RESET");
        assert_eq!(
            EN_T.describe_error(&uncoded, Some("The Take couldn't be uploaded.")),
            ErrorText {
                message: "The Take couldn't be uploaded.".into(),
                details: Some("net::ERR_CONNECTION_RESET".into())
            }
        );
        let invalid = Error::invalid("Nothing to save.");
        assert_eq!(EN_T.describe_error(&invalid, None).details.as_deref(), Some("Nothing to save."));
    }

    #[test]
    fn completeness_reports_without_failing() {
        let report = completeness(Language::Id);
        assert_eq!(report.total, messages(Language::En).len());
        assert!(report.report(Language::Id).starts_with("id: "));
    }
}
