//! Spreadsheet view: cells, editing, formulas and undo. See Plan.md.
//!
//! [`Book`] holds the logic and works without a window; [`SheetView`] is
//! the GPUI view over it.

pub mod book;
mod chart_edit;
mod chart_form;
mod chart_gallery;
mod chart_host;
mod chart_quick;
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
mod page_layout;
mod pages;
mod pages_draw;
mod pages_view;
mod paint;
mod paste;
pub mod pivot;
mod ranges;
mod rule_form;
mod rules;
mod screen;
mod shape;
mod shown;
mod sort;
mod sort_form;
mod table;
mod table_view;
mod tabs;
mod trace;
mod trace_functions;
mod trace_names;
mod validate;
mod validate_form;
pub mod view;

pub use book::{
    AcceptError, Book, BookError, BorderEdges, Changed, SheetMove, Stats, rewrite_formula,
};
pub use chart_form::ChartEdit;
pub use chart_gallery::chart_groups;
pub use chart_host::HostedChart;
pub use chart_quick::{ChartLooks, ChartPart};
pub use chart_view::ListPainter;
pub use charts::ChartKind;
pub use clip::Clip;
pub use ed_chart::LegendPosition;
pub use entry::{Entry, EntryError, parse_entry};
pub use filter::{Choice, FilterColumn, FilterOf, Records};
pub use find::{Query, Replaced};
pub use format::{Align, Shown};
pub use nav::{Dir, Rect, Selection};
pub use pages::{DOTS, NotePage, PageArea, SheetPage, SheetPages};
pub use pages_draw::{DrawnPage, PageAbout};
pub use pages_view::{EdgeKind, PageEdge};
pub use paste::{PasteMath, PasteSpecial, PasteWhat};
pub use pivot::{PivotDone, PivotPlace};
pub use rule_form::RuleStart;
pub use rules::{Bar, Effect, Icon};
pub use shape::Merge;
pub use sort::SortKey;
pub use table_view::{TablePart, TableState};
pub use tabs::TAB_COLORS;
pub use trace::Arrow;
pub use trace_functions::{FunctionShelf, function_shelves};
pub use trace_names::{FormulaState, Labels};
pub use view::{PendingCell, SelectionInfo, SheetEvent, SheetView, bind_keys};
