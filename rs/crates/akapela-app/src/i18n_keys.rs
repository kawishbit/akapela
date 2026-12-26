//! Every translation key the App names exists in English and Indonesian.
//!
//! A key is any string literal in `src/` that starts with one of the
//! top-level groups of the locale files, such as `"nav.library"`, so keys
//! kept in tables are checked as well as keys passed straight to `t`.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use akapela_core::i18n::{Language, messages};

fn string_literals(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '\'' => {
                // A char literal such as 'x' or '\n'; a lifetime has no closing quote.
                let mut ahead = chars.clone();
                let skip = match (ahead.next(), ahead.next()) {
                    (Some('\\'), _) => 3,
                    (Some(_), Some('\'')) => 2,
                    _ => 0,
                };
                for _ in 0..skip {
                    chars.next();
                }
            }
            '"' => {
                let mut text = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '\\' => {
                            chars.next();
                        }
                        '"' => break,
                        c => text.push(c),
                    }
                }
                found.push(text);
            }
            _ => {}
        }
    }
    found
}

fn looks_like_key(text: &str, groups: &BTreeSet<&str>) -> bool {
    let Some((group, rest)) = text.split_once('.') else { return false };
    groups.contains(group)
        && !rest.is_empty()
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
}

#[test]
fn every_key_the_app_names_is_translated() {
    let english = messages(Language::En);
    let indonesian = messages(Language::Id);
    let groups: BTreeSet<&str> = english.keys().filter_map(|key| key.split('.').next()).collect();

    let mut missing = Vec::new();
    let mut checked = 0;
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for entry in fs::read_dir(&src).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "rs") || path.ends_with("i18n_keys.rs") {
            continue;
        }
        let source = fs::read_to_string(&path).unwrap();
        for key in string_literals(&source).into_iter().filter(|text| looks_like_key(text, &groups)) {
            checked += 1;
            for (language, words) in [("en", english), ("id", indonesian)] {
                // A plural key is enough on its own; so is a group of keys under it.
                let present = words.contains_key(&key) || words.keys().any(|k| k.starts_with(&format!("{key}.")));
                if !present {
                    missing.push(format!("{} names {key:?}, missing from {language}.json", path.display()));
                }
            }
        }
    }
    assert!(checked > 0, "found no translation keys at all");
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}

#[test]
fn reads_string_literals() {
    let source = r#"t.t("nav.home"); let c = '"'; let n = '\n'; // "not.this"
        let s = "a \"quoted\" one"; f::<'a>("nav.x")"#;
    assert_eq!(string_literals(source), ["nav.home", "a quoted one", "nav.x"]);
}
