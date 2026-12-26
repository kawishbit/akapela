//! How numbers read on screen: durations, pitch, tempo and the Effects'
//! readouts, written with the chosen Language's decimal mark.

use crate::LOWPASS_HZ_MAX;
use crate::i18n::Language;

/// `value` to exactly `digits` decimals, rounding halves away from zero as a
/// browser does, with the Language's decimal mark (Indonesian writes `1,5`)
/// and no digit grouping.
fn decimal(value: f64, digits: usize, language: Language) -> String {
    let scale = 10f64.powi(digits as i32);
    let text = format!("{:.*}", digits, (value * scale).round() / scale);
    match language {
        Language::En => text,
        Language::Id => text.replace('.', ","),
    }
}

/// `m:ss`, or `h:mm:ss` from an hour up; `--:--` while it is unknown.
pub fn format_duration(ms: Option<i64>) -> String {
    let Some(ms) = ms.filter(|ms| *ms >= 0) else { return "--:--".into() };
    let total = (ms as f64 / 1000.0).round() as i64;
    let (hours, minutes, seconds) = (total / 3600, (total % 3600) / 60, total % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

fn sign(value: f64) -> &'static str {
    if value > 0.0 {
        "+"
    } else if value < 0.0 {
        "-"
    } else {
        ""
    }
}

/// A pitch shift in semitones with its sign, to one decimal when it is not a whole semitone.
pub fn format_pitch(semitones: f64, language: Language) -> String {
    if semitones.fract() == 0.0 {
        return format!("{}{} st", sign(semitones), semitones.abs());
    }
    let rounded = (semitones * 10.0).round() / 10.0;
    format!("{}{} st", sign(rounded), decimal(rounded.abs(), 1, language))
}

/// A Lyrics Offset in seconds with its sign, always to one decimal, since it moves in tenths.
pub fn format_lyrics_offset(offset_ms: i64, language: Language) -> String {
    let seconds = offset_ms as f64 / 1000.0;
    format!("{}{} s", sign(seconds), decimal(seconds.abs(), 1, language))
}

/// A tempo as a percentage of the original.
pub fn format_tempo(percent: i64) -> String {
    format!("{percent}%")
}

/// A reverb amount, the dry/wet crossfade percentage.
pub fn format_reverb_amount(amount: i64) -> String {
    format!("{amount}%")
}

/// A low-pass cutoff in Hz; its top of range reads as `off`, since that bypasses the filter.
pub fn format_lowpass_hz(hz: i64, off: &str, language: Language) -> String {
    if hz >= LOWPASS_HZ_MAX {
        return off.to_owned();
    }
    if hz >= 1000 {
        format!("{} kHz", decimal(hz as f64 / 1000.0, if hz % 1000 == 0 { 0 } else { 1 }, language))
    } else {
        format!("{hz} Hz")
    }
}

/// A latency nudge in milliseconds with its sign, since it moves the vocal earlier or later.
pub fn format_latency_nudge(nudge_ms: i64) -> String {
    format!("{}{} ms", sign(nudge_ms as f64), nudge_ms.abs())
}

/// A linear gain multiplier as a percentage of unity, matching the Tempo readout's style.
pub fn format_gain(gain: f64) -> String {
    format!("{}%", (gain * 100.0).round() as i64)
}

/// A Stem Level, from silent to as separated, as a whole percentage.
pub fn format_stem_level(level: f64) -> String {
    format_gain(level)
}

/// A byte count as megabytes, the unit Stems land in.
pub fn format_megabytes(bytes: u64, language: Language) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb < 10.0 {
        format!("{} MB", decimal(mb, 1, language))
    } else {
        format!("{} MB", decimal(mb.round(), 0, language))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LATENCY_NUDGE_MS_MAX, LATENCY_NUDGE_MS_MIN};

    const EN: Language = Language::En;
    const ID: Language = Language::Id;
    const MB: f64 = 1024.0 * 1024.0;

    #[test]
    fn pitch_shows_whole_semitones_with_an_explicit_sign() {
        assert_eq!(format_pitch(0.0, EN), "0 st");
        assert_eq!(format_pitch(2.0, EN), "+2 st");
        assert_eq!(format_pitch(-12.0, EN), "-12 st");
    }

    #[test]
    fn pitch_shows_one_decimal_when_it_follows_tempo() {
        assert_eq!(format_pitch(-3.157, EN), "-3.2 st");
        assert_eq!(format_pitch(1.96, EN), "+2.0 st");
    }

    #[test]
    fn tempo_reverb_and_gain_are_percentages() {
        assert_eq!(format_tempo(100), "100%");
        assert_eq!(format_tempo(85), "85%");
        assert_eq!(format_reverb_amount(0), "0%");
        assert_eq!(format_reverb_amount(42), "42%");
        assert_eq!(format_reverb_amount(100), "100%");
        assert_eq!(format_gain(1.0), "100%");
        assert_eq!(format_gain(0.0), "0%");
        assert_eq!(format_gain(1.5), "150%");
    }

    #[test]
    fn a_stem_level_is_a_whole_percentage_of_as_separated() {
        assert_eq!(format_stem_level(0.0), "0%");
        assert_eq!(format_stem_level(0.3), "30%");
        assert_eq!(format_stem_level(0.555), "56%");
        assert_eq!(format_stem_level(1.0), "100%");
    }

    #[test]
    fn lowpass_shows_hz_below_1000_and_khz_from_there() {
        assert_eq!(format_lowpass_hz(200, "Off", EN), "200 Hz");
        assert_eq!(format_lowpass_hz(999, "Off", EN), "999 Hz");
        assert_eq!(format_lowpass_hz(1000, "Off", EN), "1 kHz");
        assert_eq!(format_lowpass_hz(1500, "Off", EN), "1.5 kHz");
        assert_eq!(format_lowpass_hz(8000, "Off", EN), "8 kHz");
        assert_eq!(format_lowpass_hz(20000, "Off", EN), "Off");
    }

    #[test]
    fn lyrics_offset_shows_tenths_of_a_second_with_an_explicit_sign() {
        assert_eq!(format_lyrics_offset(0, EN), "0.0 s");
        assert_eq!(format_lyrics_offset(300, EN), "+0.3 s");
        assert_eq!(format_lyrics_offset(-1500, EN), "-1.5 s");
        assert_eq!(format_lyrics_offset(10000, EN), "+10.0 s");
    }

    #[test]
    fn latency_nudge_shows_milliseconds_with_an_explicit_sign() {
        assert_eq!(format_latency_nudge(0), "0 ms");
        assert_eq!(format_latency_nudge(80), "+80 ms");
        assert_eq!(format_latency_nudge(-40), "-40 ms");
        assert_eq!(format_latency_nudge(LATENCY_NUDGE_MS_MAX), "+5000 ms");
        assert_eq!(format_latency_nudge(LATENCY_NUDGE_MS_MIN), "-5000 ms");
    }

    #[test]
    fn duration_shows_minutes_and_zero_padded_seconds() {
        assert_eq!(format_duration(Some(0)), "0:00");
        assert_eq!(format_duration(Some(5_000)), "0:05");
        assert_eq!(format_duration(Some(213_400)), "3:33");
    }

    #[test]
    fn duration_adds_hours_from_an_hour_up() {
        assert_eq!(format_duration(Some(3_600_000)), "1:00:00");
        assert_eq!(format_duration(Some(3_725_000)), "1:02:05");
    }

    #[test]
    fn duration_is_a_placeholder_while_unknown() {
        assert_eq!(format_duration(None), "--:--");
        assert_eq!(format_duration(Some(-1)), "--:--");
    }

    #[test]
    fn megabytes_to_one_decimal_under_10_then_whole() {
        assert_eq!(format_megabytes(0, EN), "0.0 MB");
        assert_eq!(format_megabytes((5.5 * MB) as u64, EN), "5.5 MB");
        assert_eq!(format_megabytes((162.0 * MB) as u64, EN), "162 MB");
    }

    #[test]
    fn indonesian_writes_a_decimal_comma_without_grouping() {
        assert_eq!(format_pitch(-3.157, ID), "-3,2 st");
        assert_eq!(format_lyrics_offset(-1500, ID), "-1,5 s");
        assert_eq!(format_lowpass_hz(1500, "Mati", ID), "1,5 kHz");
        assert_eq!(format_megabytes((1.5 * MB) as u64, ID), "1,5 MB");
        assert_eq!(format_lowpass_hz(999, "Mati", ID), "999 Hz");
        assert_eq!(format_megabytes((1234.0 * MB) as u64, ID), "1234 MB");
    }
}
