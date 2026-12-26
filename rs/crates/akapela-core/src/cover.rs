//! Cover art: what a Track shows in the Library and the only colour on the
//! Sing screen. This module knows the shapes and types of cover files;
//! writing one into a Track's directory belongs to the Library.

/// The cover files in a Track directory are all named this, with the type as the extension.
pub const COVER_BASENAME: &str = "cover";

/// Larger than any album cover, so a body this big is not one.
pub const MAX_COVER_BYTES: usize = 8 * 1024 * 1024;

pub const UNSUPPORTED_COVER_MESSAGE: &str = "Cover art must be a PNG, JPEG, or WebP image";
/// An import writes the Source's artwork into the same files, so a cover
/// uploaded mid-import could be overwritten before the import sees it.
pub const COVER_WHILE_IMPORTING_MESSAGE: &str = "Cover art can be changed once the Track has finished importing";
pub const COVER_TOO_LARGE_MESSAGE: &str = "That image is too large for cover art (8 MB at most)";

/// Every cover the app serves, and how it says what it is. Nothing else is written.
const COVER_TYPES: [(&str, &str); 5] = [
    ("svg", "image/svg+xml"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("webp", "image/webp"),
];

/// How the app answers when it serves a cover file.
pub fn cover_content_type(cover_path: &str) -> &'static str {
    let extension = cover_path.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    COVER_TYPES.iter().find(|(e, _)| *e == extension).map(|(_, t)| *t).unwrap_or("application/octet-stream")
}

/// The extension a cover fetched over HTTP is stored under, or `None` when
/// what arrived is not an image Akapela serves. A host that named a type is
/// believed: art that says it is HTML is an error page, not artwork.
pub fn cover_extension(content_type: &str, url: &str) -> Option<&'static str> {
    if let Some((extension, _)) = COVER_TYPES.iter().find(|(e, t)| *t == content_type && *e != "jpeg") {
        return Some(extension);
    }
    if !["", "application/octet-stream", "binary/octet-stream"].contains(&content_type) {
        return None;
    }
    let path = url.split('?').next().unwrap_or_default();
    let suffix = path.rsplit_once('.').map(|(_, e)| e.to_lowercase())?;
    let suffix = if suffix == "jpeg" { "jpg".to_owned() } else { suffix };
    COVER_TYPES.iter().find(|(e, _)| *e == suffix && *e != "jpeg").map(|(e, _)| *e)
}

/// The extension an uploaded cover is stored under, or `None` when the file
/// is not a PNG, JPEG or WebP. Judged by the bytes, since the stored extension
/// is what the cover is later served as. SVG is deliberately absent even
/// though placeholders are SVG: one from outside can carry script.
pub fn uploaded_cover_extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("webp")
    } else {
        None
    }
}

/// Generated cover art for a Track with none yet. Nearly colourless by design
/// (DESIGN.md §8): a purple-black tile whose shade comes from the title, with
/// the title's first letter set large in muted lavender.
pub fn placeholder_cover_svg(title: &str) -> String {
    let initial: String = title.trim().chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
    const SHADES: [&str; 5] = ["#1c1528", "#211932", "#261d39", "#2c2241", "#322749"];
    let shade = SHADES[(hash(title) % SHADES.len() as u32) as usize];
    [
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" width="512" height="512">"#.to_owned(),
        format!(r#"<rect width="512" height="512" fill="{shade}"/>"#),
        r##"<text x="256" y="256" fill="#a99cc0" font-family="Figtree, Helvetica Neue, Helvetica, Arial, sans-serif""##
            .to_owned(),
        format!(
            r#" font-size="288" font-weight="700" text-anchor="middle" dominant-baseline="central">{}</text>"#,
            escape_xml(&initial)
        ),
        "</svg>".to_owned(),
        String::new(),
    ]
    .join("\n")
}

/// The same 31-hash over UTF-16 units the Nuxt app used, so a title gets the
/// shade it always had.
fn hash(s: &str) -> u32 {
    s.encode_utf16().fold(0u32, |h, unit| h.wrapping_mul(31).wrapping_add(unit as u32))
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The colour field under a Track's cover on the poster: the cover's
/// commonest colour along its bottom fifth, and whether text on it should be dark.
#[derive(Clone, Debug, PartialEq)]
pub struct CoverField {
    /// The field colour, as `rgb(r g b)`.
    pub color: String,
    /// True when the field is pale enough that text on it should be dark.
    pub pale: bool,
}

/// Picks the field colour from RGBA pixels. Colours are grouped into coarse
/// buckets and the fullest wins, so a line of black lettering does not muddy
/// a cream cover into grey. Every fourth pixel is enough.
pub fn cover_field_from_pixels(pixels: &[u8]) -> Option<CoverField> {
    // In the order first seen, so a tie goes to the first, as it always has.
    let mut buckets: Vec<(u16, [u32; 4])> = Vec::new();
    let mut i = 0;
    while i + 2 < pixels.len() {
        let (r, g, b) = (pixels[i], pixels[i + 1], pixels[i + 2]);
        let key = ((r as u16 >> 4) << 8) | ((g as u16 >> 4) << 4) | (b as u16 >> 4);
        let bucket = match buckets.iter_mut().find(|(k, _)| *k == key) {
            Some((_, bucket)) => bucket,
            None => {
                buckets.push((key, [0; 4]));
                &mut buckets.last_mut().unwrap().1
            }
        };
        bucket[0] += 1;
        bucket[1] += r as u32;
        bucket[2] += g as u32;
        bucket[3] += b as u32;
        i += 16;
    }
    let mut top: Option<[u32; 4]> = None;
    for (_, bucket) in &buckets {
        if top.is_none_or(|t| bucket[0] > t[0]) {
            top = Some(*bucket);
        }
    }
    let [n, r, g, b] = top?;
    let mean = |sum: u32| (sum as f64 / n as f64).round() as u32;
    let (r, g, b) = (mean(r), mean(g), mean(b));
    Some(CoverField {
        color: format!("rgb({r} {g} {b})"),
        pale: (0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * b as f64) / 255.0 > 0.55,
    })
}

/// What the Track page's poster paints below the cover: its colour field,
/// and the cover's bottom row as an image to smear under the fade.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PosterField {
    /// The field colour, as `rgb(r g b)`.
    pub color: String,
    /// True when the field is pale enough that text on it should be dark.
    pub pale: bool,
    /// The cover's bottom row, as a PNG data URL. None for a placeholder, whose bottom is all one shade.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge: Option<String>,
}

impl PosterField {
    fn new(field: CoverField, edge: Option<String>) -> PosterField {
        PosterField { color: field.color, pale: field.pale, edge }
    }
}

/// A placeholder cover's field: the shade of its tile.
pub fn placeholder_field(svg: &str) -> Option<PosterField> {
    let fill = svg.split("<rect").nth(1)?.split("fill=\"#").nth(1)?.get(..6)?;
    let channel = |at: usize| u8::from_str_radix(fill.get(at..at + 2)?, 16).ok();
    let pixel = [channel(0)?, channel(2)?, channel(4)?, 255];
    Some(PosterField::new(cover_field_from_pixels(&pixel)?, None))
}

/// The size a cover is drawn at to be sampled: plenty for a colour and a soft edge.
#[cfg(feature = "local")]
const SAMPLE_SIZE: u32 = 96;

/// Samples a cover for the poster: the commonest colour along the bottom
/// fifth of its centre square, as the poster shows it (YouTube thumbnails are
/// wide), and its bottom row. None when the cover cannot be read.
#[cfg(feature = "local")]
pub fn poster_field(bytes: &[u8]) -> Option<PosterField> {
    use base64::Engine as _;
    if let Ok(text) = std::str::from_utf8(bytes)
        && text.contains("<svg")
    {
        return placeholder_field(text);
    }
    let image = image::load_from_memory(bytes).ok()?;
    let side = image.width().min(image.height());
    let square = image.crop_imm((image.width() - side) / 2, (image.height() - side) / 2, side, side);
    let sample = square.resize_exact(SAMPLE_SIZE, SAMPLE_SIZE, image::imageops::FilterType::Triangle).to_rgba8();
    let fifth = (SAMPLE_SIZE as f64 / 5.0).round() as u32;
    let rows = image::imageops::crop_imm(&sample, 0, SAMPLE_SIZE - fifth, SAMPLE_SIZE, fifth).to_image();
    let field = cover_field_from_pixels(rows.as_raw())?;
    let strip = image::imageops::crop_imm(&sample, 0, SAMPLE_SIZE - 2, SAMPLE_SIZE, 1).to_image();
    let mut png = std::io::Cursor::new(Vec::new());
    strip.write_to(&mut png, image::ImageFormat::Png).ok()?;
    let edge = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png.into_inner()));
    Some(PosterField::new(field, Some(edge)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_placeholder_is_painted_its_tiles_shade() {
        let field = placeholder_field(&placeholder_cover_svg("yesterday")).unwrap();
        assert_eq!(field.color, "rgb(38 29 57)");
        assert!(!field.pale);
        assert_eq!(field.edge, None);
        assert_eq!(placeholder_field("<svg/>"), None);
    }

    #[cfg(feature = "local")]
    #[test]
    fn a_cover_is_painted_the_colour_along_its_bottom() {
        // Black on top, cream along the bottom quarter.
        let mut cover = image::RgbaImage::from_pixel(200, 200, image::Rgba([0, 0, 0, 255]));
        for y in 150..200 {
            for x in 0..200 {
                cover.put_pixel(x, y, image::Rgba([240, 230, 200, 255]));
            }
        }
        let mut png = std::io::Cursor::new(Vec::new());
        cover.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let field = poster_field(png.get_ref()).unwrap();
        assert_eq!(field.color, "rgb(240 230 200)");
        assert!(field.pale);
        assert!(field.edge.unwrap().starts_with("data:image/png;base64,"));
        assert_eq!(poster_field(b"not an image"), None);
        assert_eq!(poster_field(placeholder_cover_svg("yesterday").as_bytes()).unwrap().color, "rgb(38 29 57)");
    }

    #[test]
    fn each_cover_is_served_as_its_type() {
        for (path, kind) in [
            ("cover.svg", "image/svg+xml"),
            ("cover.jpg", "image/jpeg"),
            ("cover.JPEG", "image/jpeg"),
            ("cover.png", "image/png"),
            ("cover.webp", "image/webp"),
            ("cover.tiff", "application/octet-stream"),
        ] {
            assert_eq!(cover_content_type(path), kind, "{path}");
        }
    }

    #[test]
    fn fetched_artwork_is_named_after_the_type_the_host_gave() {
        assert_eq!(cover_extension("image/jpeg", "https://images.genius.com/art"), Some("jpg"));
        assert_eq!(cover_extension("image/png", "https://images.genius.com/art.jpg"), Some("png"));
    }

    #[test]
    fn fetched_artwork_falls_back_to_the_url_when_the_host_said_nothing_useful() {
        assert_eq!(cover_extension("", "https://images.genius.com/art.jpeg?w=500"), Some("jpg"));
        assert_eq!(cover_extension("application/octet-stream", "https://images.genius.com/art.webp"), Some("webp"));
    }

    #[test]
    fn fetched_artwork_is_refused_when_it_is_not_artwork() {
        assert_eq!(cover_extension("text/html", "https://images.genius.com/art.jpg"), None);
        assert_eq!(cover_extension("", "https://images.genius.com/art"), None);
    }

    #[test]
    fn the_placeholder_is_the_title_initial_on_a_dark_tile() {
        let svg = placeholder_cover_svg("yesterday");
        assert!(svg.contains(">Y</text>"));
        assert!(regex::Regex::new(r##"fill="#[123]"##).unwrap().is_match(&svg));
    }

    #[test]
    fn the_placeholder_shade_is_the_one_the_nuxt_app_drew() {
        // What the Nuxt app's hash gives, worked out in node.
        assert!(placeholder_cover_svg("yesterday").contains(r##"fill="#261d39""##));
        assert!(placeholder_cover_svg("Ünïcödé 🎤").contains(r##"fill="#211932""##));
    }

    #[test]
    fn the_placeholder_escapes_a_title_that_would_break_the_svg() {
        assert!(placeholder_cover_svg("<script>").contains("&lt;</text>"));
    }

    fn padded(head: &[u8]) -> Vec<u8> {
        [head, &[0; 8]].concat()
    }

    #[test]
    fn an_upload_is_stored_as_what_its_bytes_say() {
        assert_eq!(uploaded_cover_extension(&padded(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A])), Some("png"));
        assert_eq!(uploaded_cover_extension(&padded(&[0xFF, 0xD8, 0xFF, 0xE0])), Some("jpg"));
        assert_eq!(uploaded_cover_extension(&padded(b"RIFF\x10\0\0\0WEBP")), Some("webp"));
    }

    #[test]
    fn an_upload_is_refused_unless_it_is_png_jpeg_or_webp() {
        assert_eq!(uploaded_cover_extension(b"<html>not a picture</html>"), None);
        assert_eq!(uploaded_cover_extension(br#"<svg xmlns="http://www.w3.org/2000/svg"></svg>"#), None);
        assert_eq!(uploaded_cover_extension(&padded(b"RIFF\x10\0\0\0WAVE")), None);
        assert_eq!(uploaded_cover_extension(&[]), None);
    }

    fn pixels(runs: &[([u8; 3], usize)]) -> Vec<u8> {
        runs.iter().flat_map(|([r, g, b], n)| std::iter::repeat_n([*r, *g, *b, 255], *n).flatten()).collect()
    }

    #[test]
    fn the_field_is_the_commonest_colour_not_the_average() {
        let field = cover_field_from_pixels(&pixels(&[([243, 234, 216], 300), ([22, 19, 28], 100)]));
        assert_eq!(field, Some(CoverField { color: "rgb(243 234 216)".into(), pale: true }));
    }

    #[test]
    fn white_text_stays_on_a_dark_field() {
        let field = cover_field_from_pixels(&pixels(&[([42, 11, 69], 40)]));
        assert_eq!(field, Some(CoverField { color: "rgb(42 11 69)".into(), pale: false }));
    }

    #[test]
    fn the_winning_bucket_is_averaged() {
        let field = cover_field_from_pixels(&pixels(&[([200, 40, 40], 20), ([202, 42, 42], 20)]));
        assert_eq!(field.unwrap().color, "rgb(201 41 41)");
    }

    #[test]
    fn no_pixels_give_no_field() {
        assert_eq!(cover_field_from_pixels(&[]), None);
    }
}
