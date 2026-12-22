//! Sends pages to a printer.
//!
//! On Windows a page goes to the printer as pixels, in bands from the top, so
//! that a page at 600 dots to an inch never has to be in memory as a whole.
//! Elsewhere a PDF is handed to `lp`.
//!
//! All unsafe code of Nexis is in `windows.rs`, which calls the printing
//! functions of Windows.

#[cfg(windows)]
mod devmode;
#[cfg(not(windows))]
mod lp;
#[cfg(windows)]
mod windows;

#[cfg(not(windows))]
pub use lp::{abilities, default_printer, print_pdf, printers};
#[cfg(windows)]
pub use windows::{Job, abilities, default_printer, printers};

/// Why something was not printed, in words for the user.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("The printer {0} was not found. It may be switched off or removed.")]
    NoPrinter(String),
    #[error("The printer did not take the page. Look whether it shows a message.")]
    Refused,
    #[error("Printing was cancelled.")]
    Cancelled,
    #[error("The printing program of this computer did not start: {0}")]
    NoProgram(String),
}

/// A paper that a printer has.
#[derive(Clone, Debug, PartialEq)]
pub struct Paper {
    /// Its number in Windows, such as 9 for A4.
    pub code: u16,
    pub name: String,
    /// Points, upright.
    pub width: f32,
    pub height: f32,
}

/// What a printer can do.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Abilities {
    pub papers: Vec<Paper>,
    /// The number of the paper it takes when nothing else is said.
    pub paper: u16,
    pub both_sides: bool,
    pub color: bool,
    /// How many copies it makes by itself.
    pub copies: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sides {
    #[default]
    One,
    /// Both sides, turned over the long edge as in a book.
    LongEdge,
    /// Both sides, turned over the short edge as in a calendar.
    ShortEdge,
}

/// What the pages of a job have in common.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    pub printer: String,
    /// Shown in the list of what is being printed.
    pub title: String,
    /// Copies the printer makes, at most [`Abilities::copies`].
    pub copies: u32,
    /// Whole copies one after the other.
    pub collate: bool,
    pub sides: Sides,
    pub gray: bool,
    /// The file a printer that writes files writes, so that it does not ask.
    pub output: Option<std::path::PathBuf>,
}

/// The paper of one page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sheet {
    /// 0 for a paper of its own size.
    pub code: u16,
    /// Points, upright.
    pub width: f32,
    pub height: f32,
    pub landscape: bool,
}

/// The pixels of the page being printed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Surface {
    /// The whole paper as it lies, landscape taken into account.
    pub width: u32,
    pub height: u32,
    /// Dots to an inch.
    pub dpi: (u32, u32),
    /// The part the printer reaches: left, top, width, height.
    pub reach: (u32, u32, u32, u32),
}
