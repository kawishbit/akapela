//! A `.env` file for development: `KEY=value` lines put into the environment
//! at startup, so the Server and the desktop App can be configured the same
//! way from PowerShell, Git Bash or WSL. A variable already set wins over the
//! file, so a one-off `AKAPELA_DATA_DIR=... cargo run` still does what it says.

use std::path::Path;

/// The `KEY=value` pairs in a `.env` file's text. Blank lines and `#`
/// comments are skipped; `export ` in front is allowed; a value may be
/// wrapped in single or double quotes, which are taken off.
pub fn parse(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let line = line.strip_prefix("export ").unwrap_or(line);
            let (key, value) = line.split_once('=')?;
            let key = key.trim();
            if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return None;
            }
            let value = value.trim();
            let unquoted = [('"', '"'), ('\'', '\'')]
                .iter()
                .find_map(|(open, close)| value.strip_prefix(*open)?.strip_suffix(*close))
                .unwrap_or(value);
            Some((key.to_owned(), unquoted.to_owned()))
        })
        .collect()
}

/// Puts the file's variables into the environment, leaving any already set
/// alone. A missing file is no error. Answers the keys it set.
///
/// Call it first thing in `main`, before any thread starts: changing the
/// environment while another thread reads it is undefined behaviour.
pub fn load(path: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let mut set = Vec::new();
    for (key, value) in parse(&text) {
        if std::env::var_os(&key).is_none() {
            // SAFETY: called from `main` before any other thread exists, as documented above.
            unsafe { std::env::set_var(&key, value) };
            set.push(key);
        }
    }
    set
}

/// `.env` in the current directory: `rs/.env` when run from `rs/`, as the dev scripts do.
pub fn load_from_current_dir() -> Vec<String> {
    load(Path::new(".env"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_become_pairs_and_the_rest_is_skipped() {
        let text = "# a comment\n\nAKAPELA_DATA_DIR=target/dev-library\nexport A_B = \"with spaces\"\nQ='single'\nEMPTY=\nnot a line\nBAD KEY=x\nURL=https://x.y/?a=b\n";
        assert_eq!(
            parse(text),
            [
                ("AKAPELA_DATA_DIR", "target/dev-library"),
                ("A_B", "with spaces"),
                ("Q", "single"),
                ("EMPTY", ""),
                ("URL", "https://x.y/?a=b"),
            ]
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
        );
    }

    #[test]
    fn windows_line_endings_are_read_too() {
        assert_eq!(parse("A=1\r\nB=2\r\n"), [("A".to_owned(), "1".to_owned()), ("B".to_owned(), "2".to_owned())]);
    }
}
