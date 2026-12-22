//! Excel-compatible formula engine: tokenizer and parser, evaluator with
//! about 150 functions, dependency graph with incremental recalculation, and
//! reference rewriting. See Plan.md, section 4.
//!
//! The crate has no dependency on the workbook model. Callers supply cell
//! values through [`CellSource`] and receive results through [`CellStore`].

mod array;
mod ast;
mod coerce;
pub mod date;
mod eval;
mod functions;
mod graph;
mod lexer;
mod parser;
mod rewrite;
mod value;

pub use array::Array;
pub use ast::{
    APPLY, ARRAY_CONSTANT, BinaryOp, CellRef, Expr, LineRef, RefTarget, Reference, SINGLE,
    SPILL_RANGE, UnaryOp,
};
pub use coerce::{number_to_text, parse_number};
pub use date::DateTime;
pub use eval::{CellSource, EvalContext, evaluate, evaluate_array};
pub use functions::{is_supported, is_volatile};
pub use graph::{CellStore, DependencyGraph, RecalcOptions, RecalcReport};
pub use parser::{MAX_ARGS, MAX_DEPTH, MAX_FORMULA_LEN, ParseError, parse};
pub use rewrite::{
    StructuralChange, apply_structural_change, delete_sheet, rename_sheet, shift_relative,
};
pub use value::{Area, CellAddr, ErrorKind, MAX_COLS, MAX_ROWS, Value, column_name, parse_column};
