//! Copied text and cells as other programs hand them over: HTML, with what
//! Office adds to it, to the document model and back.
//!
//! What comes in is not trusted. Scripts are never read, nothing is loaded,
//! and pictures come only from where the caller allows it.

mod content;
mod css;
mod entities;
mod frame;
mod look;
mod read;
mod sheet_xml;
mod tokens;
mod write;

pub use content::{
    Block, Cell, Content, Line, LineKind, ListItem, MAX_CELLS, MAX_DEPTH, Para, Row, Table,
    Upright, Value,
};
pub use frame::{unwrap, wrap};
pub use read::{Pictures, read};
pub use sheet_xml::{number_code, read_sheet};
pub use write::{Addresses, Kind, write};
