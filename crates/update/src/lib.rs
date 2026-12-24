//! New versions of Nexis: which one there is, getting it, and putting it in
//! the place of the one that runs.
//!
//! Each push to GitHub makes a release with a small file, `latest.json`, that
//! names the build and the checksum of its program. Nothing else is asked for
//! before the user wants the update, and nothing is sent but the request.
//! Everything comes over HTTPS from GitHub; what does not match its size and
//! its SHA-256 is thrown away.
//!
//! The program is not signed. The checksum comes from the same place as the
//! program, so it guards against broken downloads, not against somebody who
//! can write to the releases.
//!
//! Windows lets a running program be renamed but not deleted. So the new one
//! takes the place of the old one while that still runs, and the old one stays
//! beside it until the new one has started well.

mod exchange;
mod latest;
mod net;

use thiserror::Error;

pub use exchange::{
    Lock, Start, answer, exchange, is_installed, skip, skipped, started_well, starting, tidy,
};
pub use latest::{Latest, Packed};
pub use net::{Source, check, download};

/// The build that is running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Build {
    /// Counts the runs on GitHub, so a later one is larger.
    pub number: u32,
    pub commit: &'static str,
    /// Such as `2026-12-24`.
    pub date: &'static str,
    /// Such as `somebody/nexis`.
    pub repo: &'static str,
    /// The tag of the releases it follows; empty for a trial, which follows
    /// none.
    pub channel: &'static str,
}

impl Build {
    /// `None` for a program that was not made on GitHub.
    pub fn this() -> Option<Self> {
        Some(Self {
            number: option_env!("NEXIS_BUILD")?.parse().ok()?,
            commit: option_env!("NEXIS_COMMIT")?,
            date: option_env!("NEXIS_DATE")?,
            repo: option_env!("NEXIS_REPO")?,
            channel: option_env!("NEXIS_CHANNEL").unwrap_or_default(),
        })
    }

    /// Where its new versions come from.
    pub fn source(&self) -> Option<Source> {
        Source::github(self.repo, self.channel)
    }
}

/// Why there is no update now. Each is one line for the user.
#[derive(Debug, Error)]
pub enum Error {
    #[error("There is no connection to GitHub. Nexis tries again later.")]
    NoNetwork,
    /// Also while a release is made anew, for some seconds.
    #[error("The new version is not there yet. Nexis tries again later.")]
    NotThere,
    #[error("GitHub does not answer as expected ({0}). Nexis tries again later.")]
    Server(u16),
    #[error("The download led to another address than GitHub and was stopped.")]
    Foreign,
    #[error("The download was damaged and was thrown away. Nexis tries again later.")]
    Damaged,
    #[error("The download was stopped.")]
    Stopped,
    #[error("There is not enough room on the disk for the new version.")]
    DiskFull,
    #[error("The new version could not be put in place: {0}")]
    Files(String),
    #[error("The new version does not run on this PC, so this one stays.")]
    DoesNotRun,
    #[error("Another window of Nexis is updating right now.")]
    Busy,
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        match error.kind() {
            std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => Self::DiskFull,
            // Without the path, which has the name of the user.
            kind => Self::Files(kind.to_string()),
        }
    }
}

/// `2026-12-24` as `24 December 2026`; anything else as it is.
pub fn written_date(date: &str) -> String {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let mut parts = date.split('-').map(|part| part.parse::<usize>().ok());
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(Some(year)), Some(Some(month)), Some(Some(day)), None) if month > 0 => MONTHS
            .get(month - 1)
            .map_or_else(|| date.to_owned(), |month| format!("{day} {month} {year}")),
        _ => date.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_written_out() {
        assert_eq!(written_date("2026-12-04"), "4 December 2026");
        for odd in ["", "2026-13-01", "2026-00-01", "today", "2026-12-24-1"] {
            assert_eq!(written_date(odd), odd);
        }
    }
}
