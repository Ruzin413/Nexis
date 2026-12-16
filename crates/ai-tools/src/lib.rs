//! Spreadsheet tools for the AI: their JSON schemas, their execution
//! against `ed_model`, and a [`Session`] that runs them through
//! `ed_ai_client`. See Plan.md, section 6.
//!
//! Reading tools run at once. Editing tools only add suggestions; the user's
//! workbook changes only when the app accepts one. How a request sees its own
//! proposals is described in [`tools`].

mod address;
mod describe;
mod formula;
mod prompt;
mod session;
pub mod tools;

pub use address::{
    Range, area_name, cell_name, find_sheet, parse_cell, parse_range, quote_sheet, range_name,
};
pub use describe::describe_call;
pub use formula::{check_formula, rewrite_formula};
pub use prompt::{SYSTEM_PROMPT, request_message, request_text};
pub use session::{Request, Selection, Session, SessionEvent, SessionSummary, utc_now};
pub use tools::{Proposal, TOOL_NAMES, Tools, definitions};
