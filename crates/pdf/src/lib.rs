//! From-scratch PDF writer for new files. See Plan.md, section 4.
//!
//! Turns a [`ed_render::DisplayList`] page into PDF objects, embeds TrueType
//! fonts and writes a PDF 1.7 file with a cross-reference table. Reading and
//! editing existing PDFs is out of scope.

pub mod export;
pub mod file;
pub mod object;
mod picture;
mod sfnt;

pub use export::{PdfExport, TextSpan};
pub use object::Object;
pub use picture::Picture;

/// Everything that can go wrong while building a PDF.
#[derive(Debug, PartialEq, thiserror::Error)]
pub enum Error {
    #[error("invalid font: {0}")]
    InvalidFont(String),
    /// The font's licence bits (OS/2 `fsType`) do not allow embedding it.
    #[error("the font's licence does not allow embedding it in a PDF: {0}")]
    EmbeddingNotAllowed(String),
    #[error("font {0:?} was already added")]
    DuplicateFont(ed_render::FontId),
    #[error("font {0:?} has not been added")]
    UnknownFont(ed_render::FontId),
    #[error("glyph id {gid} is outside the font's {count} glyphs")]
    GlyphOutOfRange { gid: u32, count: u32 },
    #[error("number is not finite")]
    NonFiniteNumber,
    #[error("coordinate is not finite: {0}")]
    NonFiniteCoordinate(&'static str),
    #[error("page size must be positive")]
    InvalidPageSize,
    #[error("scale must be positive")]
    InvalidScale,
    #[error("invalid geometry: {0}")]
    InvalidGeometry(&'static str),
    #[error("invalid text span: {0}")]
    InvalidTextSpan(&'static str),
    #[error("invalid object number {0}")]
    InvalidObjectNumber(u32),
}
