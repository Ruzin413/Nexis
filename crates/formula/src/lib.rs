//! Excel-compatible formula engine: tokenizer and parser, evaluator with
//! about 250 functions, dependency graph with incremental recalculation, and
//! reference rewriting. See Plan.md, section 4.
//!
//! The crate has no dependency on the workbook model. Callers supply cell
//! values through [`CellSource`] and receive results through [`CellStore`].
//!
//! # Showing spilled arrays
//!
//! A formula typed into a cell can fill the cells next to it, as
//! `=SEQUENCE(3)` does. The graph holds these values; the workbook stores
//! only the formula and the value of its own cell, the anchor.
//!
//! - **Typed formulas** go in with [`DependencyGraph::set_dynamic_formula`],
//!   and so do those a file marks as arrays. Other formulas from a file go in
//!   with [`DependencyGraph::set_formula_with_names`]: they show one value.
//! - **Recalculate** with every cell whose content changed. Pass also cells
//!   that were merged or unmerged, as they can end or allow a spill. After
//!   rows were hidden, shown or filtered pass the cells
//!   [`DependencyGraph::hidden_rows_changed`] gives, and after a change of
//!   the defined names those of [`DependencyGraph::names_changed`].
//! - **Paint** a cell that is blank in the workbook with
//!   [`DependencyGraph::spilled_value`]. A cell with content of its own is
//!   never covered. [`RecalcReport::spilled`] lists the areas to paint again
//!   besides the cells that were set.
//! - **Everything else that reads cells** (copying, sorting, charts, the sum
//!   in the status bar, saving the values) has to ask the same way.
//! - **The frame** around an array: [`DependencyGraph::spill_anchor`] of the
//!   selected cell, then [`DependencyGraph::spill_area`] of the anchor.
//!   [`DependencyGraph::spills_in`] gives all arrays in the visible part.
//! - **The formula bar** shows the formula of the anchor in grey for the
//!   other cells of an array. Typing into one of them is allowed: the anchor
//!   then shows `#SPILL!`, and [`DependencyGraph::blocked_spill`] gives the
//!   area it wants. Clearing the cell brings the array back; clearing the
//!   anchor removes it.
//!
//! The caller's [`CellSource`] should give `defined_name`, `used_extent`,
//! `row_hidden` (true for filtered rows too), `row_filtered`, and
//! `blocks_spill` for merged cells. `value` must not return spilled values.
//!
//! ```
//! use ed_formula::*;
//! # use std::collections::HashMap;
//! # #[derive(Default)]
//! # struct Sheet(HashMap<CellAddr, Value>);
//! # impl CellSource for Sheet {
//! #     fn value(&self, a: CellAddr) -> Value { self.0.get(&a).cloned().unwrap_or_default() }
//! #     fn sheet_index(&self, _: &str) -> Option<u32> { None }
//! # }
//! # impl CellStore for Sheet {
//! #     fn set_value(&mut self, a: CellAddr, v: Value) { self.0.insert(a, v); }
//! # }
//! # let now = DateTime { year: 2026, month: 1, day: 1, hour: 0, minute: 0, second: 0 };
//! let (mut sheet, mut graph) = (Sheet::default(), DependencyGraph::new());
//! let (a1, a2) = (CellAddr::new(0, 0, 0), CellAddr::new(0, 1, 0));
//! graph.set_dynamic_formula(a1, parse("=SEQUENCE(3)")?, &sheet);
//! let options = RecalcOptions { now, date1904: false };
//! graph.recalculate(&mut sheet, &[a1], &options);
//! assert_eq!(sheet.value(a2), Value::Blank);
//! assert_eq!(graph.spilled_value(a2), Some(&Value::Number(2.0)));
//!
//! sheet.set_value(a2, Value::Number(9.0));
//! graph.recalculate(&mut sheet, &[a2], &options);
//! assert_eq!(sheet.value(a1), Value::Error(ErrorKind::Spill));
//! # Ok::<(), ParseError>(())
//! ```
//!
//! # Tables
//!
//! The [`CellSource`] gives the tables as [`TableInfo`] by name and by cell.
//!
//! - **A formula that is typed** goes through [`bind_tables`], which writes
//!   the name of the table into `[@Amount]` and refuses unknown tables and
//!   columns. The formula bar leaves the name out again with
//!   [`hide_own_table`] for cells of the same table.
//! - **After a change of a table** (its size, name or columns) call
//!   [`DependencyGraph::table_changed`] and recalculate what it returns.
//!   Formulas are rewritten with [`rename_table`], [`rename_table_column`],
//!   [`delete_table_columns`], [`delete_table`] and, when the table becomes
//!   plain cells, [`table_to_cells`].
//! - **Filling a formula sideways** moves its columns with
//!   [`shift_table_columns`]; copying it does not.
//!
//! # Formulas in files
//!
//! [`to_file_formula`] gives the text an .xlsx file needs, with the prefixes
//! of newer functions, and says whether to mark it as an array formula.
//! [`without_file_prefixes`] turns what was read into what users see.

mod area_index;
mod array;
mod ast;
mod cache;
mod coerce;
pub mod date;
mod eval;
mod file_text;
mod functions;
mod graph;
mod guide;
mod lexer;
mod order;
mod parser;
mod rewrite;
mod smoothing;
mod tables;
mod value;
mod what_if;

pub use array::Array;
pub use ast::{
    APPLY, ARRAY_CONSTANT, BinaryOp, CellRef, Expr, INTERSECTION, LineRef, RefTarget, Reference,
    SINGLE, SPILL_RANGE, UnaryOp,
};
pub use coerce::{number_to_text, parse_number};
pub use date::DateTime;
pub use eval::{CellSource, EvalContext, evaluate, evaluate_array};
pub use file_text::{FileFormula, to_file_formula, without_file_prefixes};
pub use functions::forecast::times_after;
pub use functions::{
    is_array_formula, is_array_formula_with_names, is_supported, is_volatile, rows_that_meet,
};
pub use graph::{CellStore, DependencyGraph, RecalcOptions, RecalcReport};
pub use guide::{
    ArgumentGuide, FunctionGuide, FunctionKind, argument_at, function_guide, function_guides,
    search_functions,
};
pub use parser::{MAX_ARGS, MAX_DEPTH, MAX_FORMULA_LEN, ParseError, parse};
pub use rewrite::{
    StructuralChange, apply_structural_change, delete_sheet, rename_sheet, shift_relative,
    visit_parts,
};
pub use tables::{
    TableColumns, TableError, TableInfo, TableRef, TableRows, bind_tables, delete_table,
    delete_table_columns, hide_own_table, rename_table, rename_table_column, shift_table_columns,
    table_to_cells,
};
pub use value::{Area, CellAddr, ErrorKind, MAX_COLS, MAX_ROWS, Value, column_name, parse_column};
pub use what_if::DataTable;
