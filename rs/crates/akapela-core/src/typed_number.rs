//! A number the singer typed into a readout.

use std::sync::LazyLock;

use regex::Regex;

static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([+-]?\d*\.?\d+)\s*(k?)").unwrap());
static NOT_NUMERIC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\d.+\-k]").unwrap());

/// The number typed, or `None` when there is none. Units and spaces are
/// ignored ("120%", "-3 st"), a comma counts as the decimal point the way
/// Indonesian writes it, and "5k" means 5000 for Hz.
pub fn parse_typed_number(text: &str) -> Option<f64> {
    let cleaned = text.trim().to_lowercase().replacen(',', ".", 1);
    let cleaned = NOT_NUMERIC.replace_all(&cleaned, "");
    let found = NUMBER.captures(&cleaned)?;
    let value: f64 = found[1].parse().ok()?;
    let value = if found[2].is_empty() { value } else { value * 1000.0 };
    value.is_finite().then_some(value)
}

/// A typed number held inside a readout's range.
pub fn clamp_typed(value: f64, min: f64, max: f64) -> f64 {
    value.clamp(min, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_a_singer_types() {
        for (text, value) in [
            ("120", 120.0),
            (" 85 ", 85.0),
            ("120%", 120.0),
            ("-3 st", -3.0),
            ("+2st", 2.0),
            ("800 Hz", 800.0),
            ("1,5", 1.5),
            ("1.5", 1.5),
            ("5k", 5000.0),
            ("2,5 kHz", 2500.0),
        ] {
            assert_eq!(parse_typed_number(text), Some(value), "{text}");
        }
        for text in ["", "loud", "-"] {
            assert_eq!(parse_typed_number(text), None, "{text}");
        }
    }

    #[test]
    fn holds_a_value_inside_the_range() {
        assert_eq!(clamp_typed(300.0, 50.0, 150.0), 150.0);
        assert_eq!(clamp_typed(10.0, 50.0, 150.0), 50.0);
        assert_eq!(clamp_typed(90.0, 50.0, 150.0), 90.0);
    }
}
