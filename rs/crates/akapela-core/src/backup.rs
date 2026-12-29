//! Backup and restore, as every Backend offers them (#100).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{Error, ErrorCode};

/// What a backup downloads as, before the date goes in.
pub const BACKUP_FILE_NAME: &str = "akapela-backup.tar.gz";
pub const RESTORE_NEEDS_CONFIRMATION_MESSAGE: &str = "Restoring replaces your entire library. Confirm to continue.";
pub const NO_DATABASE_MESSAGE: &str = "This file is not an Akapela backup: it has no database in it.";

pub fn restore_needs_confirmation() -> Error {
    Error::new(ErrorCode::restoreNeedsConfirmation, RESTORE_NEEDS_CONFIRMATION_MESSAGE)
}

/// The name a backup made on `date` (`YYYY-MM-DD`) is saved under.
pub fn backup_file_name(date: &str) -> String {
    format!("akapela-backup-{date}.tar.gz")
}

/// The UTC day `ms` after the epoch falls on, as `YYYY-MM-DD`: what a backup's name carries.
pub fn utc_date(ms: i64) -> String {
    // Howard Hinnant's days-to-civil.
    let days = ms.div_euclid(86_400_000);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// A backup to restore from: a file on this device, or one the browser read.
#[derive(Clone, Debug, PartialEq)]
pub enum BackupFile {
    Path(PathBuf),
    Bytes(Vec<u8>),
}

/// How a restore ended. A Server restarts on the restored library, so the
/// page waits for it to come back; a Standalone App has reopened it already.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreOutcome {
    pub restarting: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backup_is_named_for_its_day() {
        assert_eq!(backup_file_name("2026-12-29"), "akapela-backup-2026-12-29.tar.gz");
        assert_eq!(utc_date(0), "1970-01-01");
        assert_eq!(utc_date(951_782_400_000), "2000-02-29");
        assert_eq!(utc_date(1_798_761_599_999), "2026-12-31");
        assert_eq!(utc_date(1_798_761_600_000), "2027-01-01");
    }
}
