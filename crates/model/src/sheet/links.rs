//! Links of cells: to the web, to mail, to a file or to a place in the
//! workbook.

use super::CellRange;

/// The longest address Excel opens.
pub const MAX_LINK: usize = 2_079;
/// The most letters of the text shown over a link.
pub const MAX_LINK_TIP: usize = 255;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellLink {
    pub range: CellRange,
    /// An address; `#Sheet2!A1` or `#Name` for a place in the workbook.
    pub target: String,
    /// Shown when the pointer rests on the link; empty for the address.
    pub tip: String,
}

impl CellLink {
    /// The place in the workbook it leads to, without the `#`.
    pub fn place(&self) -> Option<&str> {
        self.target.strip_prefix('#')
    }

    pub fn is_valid(&self) -> bool {
        let long = |s: &str, most| s.encode_utf16().count() > most;
        self.range.is_valid()
            && !self.target.is_empty()
            && !long(&self.target, MAX_LINK)
            && !long(&self.tip, MAX_LINK_TIP)
            && !self.target.chars().any(char::is_control)
    }
}
