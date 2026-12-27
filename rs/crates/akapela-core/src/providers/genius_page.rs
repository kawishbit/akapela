//! Reading the words off a Genius song page.
//!
//! Genius has no lyrics endpoint, so the words come from the page's HTML.
//! That HTML is the one part of the provider that changes without warning, so
//! it is scraped here and nowhere else: when Genius reshapes its pages, this
//! file and its tests are what need fixing.

use std::sync::LazyLock;

use regex::Regex;

/// The attribute Genius puts on each block of words today.
const LYRICS_CONTAINER: &str = "data-lyrics-container";

/// Marks the contributor and translation header inside that element.
const EXCLUDED: &str = "data-exclude-from-selection";

/// How Genius wrapped the words before containers; some pages still do.
static LEGACY_LYRICS_CLASS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)class\s*=\s*["'][^"']*\blyrics\b[^"']*["']"#).unwrap());

/// `[Verse 1]`, `[Chorus]`: how the page is built, not words anyone sings.
static SECTION_MARKER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[[^\]]*\]$").unwrap());

static TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"<(/?)([a-zA-Z][\w:-]*)((?:"[^"]*"|'[^']*'|[^'">])*)>"#).unwrap());

/// Line breaks between sung lines: `<br>`, and the end of a block.
static LINE_BREAK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<br\s*/?>|</(p|div|li|h[1-6])\s*>").unwrap());

static REMAINING_TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").unwrap());

static ENTITY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)&(#\d+|#x[0-9a-f]+|[a-z]+);").unwrap());

static WHITESPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

/// The Lyrics on a Genius song page, one string per sung line, with a single
/// blank line where the page leaves a gap between verses. A page with no
/// words on it reads as none, so the singer is told the provider has no
/// Lyrics rather than shown page furniture.
pub fn lyrics_from_genius_page(html: &str) -> Vec<String> {
    let body =
        remove_elements(html, |tag| tag.name.eq_ignore_ascii_case("script") || tag.name.eq_ignore_ascii_case("style"));
    let mut blocks = find_elements(&body, |tag| tag.attributes.contains(LYRICS_CONTAINER));
    if blocks.is_empty() {
        blocks = find_elements(&body, |tag| {
            tag.name.eq_ignore_ascii_case("div") && LEGACY_LYRICS_CLASS.is_match(tag.attributes)
        });
    }
    let sections = blocks
        .iter()
        .map(|block| text_of(&remove_elements(block, |tag| tag.attributes.contains(EXCLUDED))))
        .map(|text| tidy(text.split('\n')))
        .filter(|lines| !lines.is_empty());
    // Each stretch of words sits in a container of its own, so the seam
    // between two is a gap between verses.
    let mut lines = Vec::new();
    for section in sections {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.extend(section);
    }
    lines
}

/// One opening or closing tag, as the scanner reads it.
struct Tag<'a> {
    name: &'a str,
    /// Everything between the tag name and the closing angle bracket.
    attributes: &'a str,
    closing: bool,
    self_closing: bool,
    start: usize,
    end: usize,
}

fn tags(html: &str) -> impl Iterator<Item = Tag<'_>> {
    TAG.captures_iter(html).map(|found| {
        let whole = found.get(0).unwrap();
        let attributes = found.get(3).map_or("", |m| m.as_str());
        Tag {
            name: found.get(2).unwrap().as_str(),
            attributes,
            closing: !found[1].is_empty(),
            self_closing: attributes.trim_end().ends_with('/'),
            start: whole.start(),
            end: whole.end(),
        }
    })
}

/// The inner HTML of every element whose opening tag `wanted` accepts.
/// Nesting of the same tag name is counted, so an element holding `<div>`s
/// comes back whole. Elements inside a match are not searched again.
fn find_elements(html: &str, wanted: impl Fn(&Tag) -> bool) -> Vec<String> {
    let mut found = Vec::new();
    let mut open: Option<(&str, usize, usize)> = None;
    for tag in tags(html) {
        match &mut open {
            None => {
                if !tag.closing && !tag.self_closing && wanted(&tag) {
                    open = Some((tag.name, tag.end, 1));
                }
            }
            Some((name, from, depth)) => {
                if tag.name != *name || tag.self_closing {
                    continue;
                }
                if tag.closing {
                    *depth -= 1;
                } else {
                    *depth += 1;
                }
                if *depth == 0 {
                    found.push(html[*from..tag.start].to_owned());
                    open = None;
                }
            }
        }
    }
    // An element the page never closed still holds words worth reading.
    if let Some((_, from, _)) = open {
        found.push(html[from..].to_owned());
    }
    found
}

/// The same HTML with every element `unwanted` accepts, and everything inside it, gone.
fn remove_elements(html: &str, unwanted: impl Fn(&Tag) -> bool) -> String {
    let mut out = String::new();
    let mut copied_to = 0;
    let mut open: Option<(&str, usize)> = None;
    for tag in tags(html) {
        match &mut open {
            None => {
                if !tag.closing && !tag.self_closing && unwanted(&tag) {
                    out.push_str(&html[copied_to..tag.start]);
                    open = Some((tag.name, 1));
                }
            }
            Some((name, depth)) => {
                if tag.name != *name || tag.self_closing {
                    continue;
                }
                if tag.closing {
                    *depth -= 1;
                } else {
                    *depth += 1;
                }
                if *depth == 0 {
                    copied_to = tag.end;
                    open = None;
                }
            }
        }
    }
    if open.is_none() {
        out.push_str(&html[copied_to..]);
    }
    out
}

/// The words inside a block of HTML, with a newline wherever the markup broke a line.
fn text_of(html: &str) -> String {
    let broken = LINE_BREAK.replace_all(html, "\n");
    decode_entities(&REMAINING_TAGS.replace_all(&broken, ""))
}

fn named_entity(name: &str) -> Option<&'static str> {
    Some(match name.to_lowercase().as_str() {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => " ",
        "rsquo" => "’",
        "lsquo" => "‘",
        "rdquo" => "”",
        "ldquo" => "“",
        "hellip" => "…",
        "mdash" => "—",
        "ndash" => "–",
        _ => return None,
    })
}

fn decode_entities(text: &str) -> String {
    ENTITY
        .replace_all(text, |found: &regex::Captures| {
            let body = &found[1];
            let decoded = match body.strip_prefix('#') {
                Some(number) => {
                    let code = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok(),
                        None => number.parse().ok(),
                    };
                    code.filter(|code| *code > 0).and_then(char::from_u32).map(String::from)
                }
                None => named_entity(body).map(str::to_owned),
            };
            decoded.unwrap_or_else(|| found[0].to_owned())
        })
        .into_owned()
}

/// The lines as a singer wants them: no section markers, no padding around
/// the words, and one blank line where the page left a gap however wide.
fn tidy<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for line in lines {
        let text = WHITESPACE.replace_all(line, " ").trim().to_owned();
        if SECTION_MARKER.is_match(&text) {
            continue;
        }
        if text.is_empty() && kept.last().is_none_or(String::is_empty) {
            continue;
        }
        kept.push(text);
    }
    while kept.last().is_some_and(String::is_empty) {
        kept.pop();
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Genius song page as shipped today, cut down to what the scraper
    /// reads: a container holding an excluded header, `<br>` between lines,
    /// annotation links around some, and section markers.
    const PAGE: &str = r#"<!doctype html><html><head><title>The Beatles - Yesterday Lyrics | Genius</title>
<script>window.__PRELOADED_STATE__ = {"lyrics":"not here"}</script></head>
<body><div class="SongPage__Section">
<div data-lyrics-container="true" class="Lyrics__Container-sc-1ynbvzw-1">
<div data-exclude-from-selection="true" class="LyricsHeader__Container">42 Contributors<div>Translations</div></div>
[Verse 1]<br/>Yesterday<br/><a href="/12-annotated" class="ReferentFragment"><span>All my troubles seemed so far away</span></a><br/>
<br/>[Chorus]<br/>Why she had to go &amp; I don&#39;t know
</div>
<div data-lyrics-container="true" class="Lyrics__Container-sc-1ynbvzw-1">She wouldn&rsquo;t say<br>Yesterday</div>
</div></body></html>"#;

    #[test]
    fn the_words_come_out_of_every_container_one_line_per_sung_line() {
        assert_eq!(
            lyrics_from_genius_page(PAGE),
            [
                "Yesterday",
                "All my troubles seemed so far away",
                "",
                "Why she had to go & I don't know",
                "",
                "She wouldn’t say",
                "Yesterday"
            ]
        );
        assert!(!lyrics_from_genius_page(PAGE).iter().any(|line| line.contains("Contributors")));
    }

    #[test]
    fn older_pages_wrap_the_words_in_a_lyrics_div() {
        let html = "<div class=\"lyrics\"><p>[Intro]\nYesterday\n\nAll my troubles</p></div>";
        assert_eq!(lyrics_from_genius_page(html), ["Yesterday", "", "All my troubles"]);
    }

    #[test]
    fn a_page_without_words_reads_as_none() {
        assert!(lyrics_from_genius_page("<html><body><h1>Page not found</h1></body></html>").is_empty());
        assert!(lyrics_from_genius_page("<div data-lyrics-container=\"true\">[Instrumental]</div>").is_empty());
    }

    #[test]
    fn one_blank_line_between_verses_however_many_the_page_has() {
        assert_eq!(
            lyrics_from_genius_page("<div data-lyrics-container=\"true\">One<br><br><br>Two</div>"),
            ["One", "", "Two"]
        );
    }
}
