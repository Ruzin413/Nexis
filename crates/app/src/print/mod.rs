//! Printing: the page with the settings and the preview, and the work
//! behind it. Nothing decided there changes the file.

mod layout;
mod pane;
pub(crate) mod source;
mod work;

pub use pane::{Leaves, OfWorkbook, PrintPane, Subject};
