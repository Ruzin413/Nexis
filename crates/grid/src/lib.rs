//! Spreadsheet view: cells, editing, formulas and undo. See Plan.md.
//!
//! [`Book`] holds the logic and works without a window; [`SheetView`] is
//! the GPUI view over it.

pub mod book;
mod chart_form;
mod chart_view;
mod charts;
pub mod clip;
mod dates;
pub mod edit;
pub mod entry;
mod field;
mod fill;
mod filter;
mod filter_menu;
mod find;
mod find_bar;
mod form;
pub mod format;
mod icons;
mod menu;
mod name_box;
pub mod nav;
mod notes;
mod paint;
mod rule_form;
mod rules;
mod shape;
mod shown;
mod sort;
mod sort_form;
mod validate;
mod validate_form;
pub mod view;

pub use book::{
    AcceptError, Book, BookError, BorderEdges, Changed, SheetMove, Stats, rewrite_formula,
};
pub use chart_form::ChartEdit;
pub use chart_view::ListPainter;
pub use charts::ChartKind;
pub use clip::Clip;
pub use entry::{Entry, EntryError, parse_entry};
pub use filter::{Choice, Records};
pub use find::{Query, Replaced};
pub use format::{Align, Shown};
pub use nav::{Dir, Rect, Selection};
pub use rule_form::RuleStart;
pub use rules::{Bar, Effect, Icon};
pub use shape::Merge;
pub use sort::SortKey;
pub use view::{PendingCell, SelectionInfo, SheetEvent, SheetView, bind_keys};
