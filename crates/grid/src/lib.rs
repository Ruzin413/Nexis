//! Spreadsheet view: cells, editing, formulas and undo. See Plan.md.
//!
//! [`Book`] holds the logic and works without a window; [`SheetView`] is
//! the GPUI view over it.

pub mod book;
pub mod clip;
pub mod edit;
pub mod entry;
pub mod format;
pub mod nav;
mod paint;
pub mod view;

pub use book::{
    AcceptError, Book, BookError, BorderEdges, Changed, SheetMove, Stats, rewrite_formula,
};
pub use clip::Clip;
pub use entry::{Entry, EntryError, parse_entry};
pub use format::{Align, Shown};
pub use nav::{Dir, Rect, Selection};
pub use view::{PendingCell, SelectionInfo, SheetEvent, SheetView, bind_keys};
