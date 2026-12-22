//! What a document says about itself: title, author, comments and so on.

/// Document properties; an empty text is one that is not there.
///
/// An editor that saves keeps `last_author` and `modified` up to date
/// itself, right in [`crate::doc::Doc::properties`]: that is no edit to undo.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Properties {
    pub title: String,
    pub subject: String,
    pub author: String,
    /// Words to find the document by, as the user typed them.
    pub keywords: String,
    pub comments: String,
    pub category: String,
    /// Such as "Draft".
    pub status: String,
    pub company: String,
    pub manager: String,
    pub last_author: String,
    /// In UTC, such as `2026-12-22T08:30:00Z`. A writer leaves out what is
    /// no such time.
    pub created: String,
    pub modified: String,
}

/// Whether `s` is a time such as `2026-12-22T08:30:00Z`.
pub fn is_utc_time(s: &str) -> bool {
    let Some((date, time)) = s.strip_suffix('Z').and_then(|s| s.split_once('T')) else {
        return false;
    };
    let mut parts = time.splitn(3, ':');
    let mut two = |max: u32| {
        let p = parts.next().unwrap_or("");
        let whole = p.split('.').next().unwrap_or("");
        let digits = p.bytes().all(|b| b.is_ascii_digit() || b == b'.');
        whole.len() == 2 && digits && whole.parse().is_ok_and(|n: u32| n <= max)
    };
    super::parse_date(date).is_some() && two(23) && two(59) && two(59)
}
