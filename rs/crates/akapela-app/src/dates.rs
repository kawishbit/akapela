//! Moments as the singer's Language writes them, in this device's time zone.

use akapela_core::i18n::{Language, Translator};
use chrono::{DateTime, Datelike, Local, TimeZone, Timelike};

const MONTHS_EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const MONTHS_ID: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agu", "Sep", "Okt", "Nov", "Des"];

fn local(ms: i64) -> Option<DateTime<Local>> {
    Local.timestamp_millis_opt(ms).single()
}

/// `3:04 PM`, or `15.04` in Indonesian.
fn time(moment: &DateTime<Local>, language: Language) -> String {
    match language {
        Language::En => {
            let hour = match moment.hour() % 12 {
                0 => 12,
                hour => hour,
            };
            let half = if moment.hour() < 12 { "AM" } else { "PM" };
            format!("{hour}:{:02} {half}", moment.minute())
        }
        Language::Id => format!("{:02}.{:02}", moment.hour(), moment.minute()),
    }
}

/// `Dec 27`, or `27 Des`.
fn day(moment: &DateTime<Local>, language: Language) -> String {
    let month = moment.month0() as usize;
    match language {
        Language::En => format!("{} {}", MONTHS_EN[month], moment.day()),
        Language::Id => format!("{} {}", moment.day(), MONTHS_ID[month]),
    }
}

/// `Dec 27, 2026`, or `27 Des 2026`.
fn date(moment: &DateTime<Local>, language: Language) -> String {
    match language {
        Language::En => format!("{}, {}", day(moment, language), moment.year()),
        Language::Id => format!("{} {}", day(moment, language), moment.year()),
    }
}

/// The date and time in full: `Dec 27, 2026, 3:04 PM`.
pub fn format_date(ms: i64, t: &Translator) -> String {
    let Some(moment) = local(ms) else { return String::new() };
    format!("{}, {}", date(&moment, t.language), time(&moment, t.language))
}

/// As briefly as stays clear: the time today, the day and time this year,
/// the date before that. For rows with little room.
pub fn format_short_date(ms: i64, now_ms: i64, t: &Translator) -> String {
    let (Some(moment), Some(now)) = (local(ms), local(now_ms)) else { return String::new() };
    if moment.date_naive() == now.date_naive() {
        time(&moment, t.language)
    } else if moment.year() == now.year() {
        format!("{}, {}", day(&moment, t.language), time(&moment, t.language))
    } else {
        date(&moment, t.language)
    }
}

/// The time now, in milliseconds since the epoch.
pub fn now_ms() -> i64 {
    Local::now().timestamp_millis()
}

/// The moment as `datetime` attributes want it.
pub fn iso(ms: i64) -> String {
    local(ms).map(|moment| moment.to_rfc3339()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const EN: Translator = Translator { language: Language::En };
    const ID: Translator = Translator { language: Language::Id };

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
        Local.with_ymd_and_hms(y, mo, d, h, mi, 0).single().unwrap().timestamp_millis()
    }

    #[test]
    fn a_moment_in_full_reads_the_languages_way() {
        assert_eq!(format_date(at(2026, 12, 27, 15, 4), &EN), "Dec 27, 2026, 3:04 PM");
        assert_eq!(format_date(at(2026, 12, 27, 15, 4), &ID), "27 Des 2026, 15.04");
        assert_eq!(format_date(at(2026, 1, 2, 0, 30), &EN), "Jan 2, 2026, 12:30 AM");
    }

    #[test]
    fn a_short_moment_drops_what_goes_without_saying() {
        let now = at(2026, 12, 27, 20, 0);
        assert_eq!(format_short_date(at(2026, 12, 27, 9, 5), now, &EN), "9:05 AM");
        assert_eq!(format_short_date(at(2026, 3, 1, 9, 5), now, &EN), "Mar 1, 9:05 AM");
        assert_eq!(format_short_date(at(2026, 3, 1, 9, 5), now, &ID), "1 Mar, 09.05");
        assert_eq!(format_short_date(at(2025, 3, 1, 9, 5), now, &EN), "Mar 1, 2025");
    }
}
