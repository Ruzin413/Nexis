//! Reads PDF files: objects, stream filters, the page tree and text with
//! positions.
//!
//! Files are untrusted. Every loop and allocation is bounded by the size of
//! the file or by [`Limits`].

mod cmap;
mod document;
mod encoding;
mod filter;
mod font;
mod object;
mod parse;
mod tables;
mod text;
mod xref;

pub use document::{Document, Page, Rect, text_string};
pub use filter::{Decoded, ImageFormat};
pub use object::{Dict, Object, Reference, Stream};
pub use text::{PageText, TextGlyph, TextRun};

/// Errors from reading a PDF file.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("this is not a PDF file")]
    NotPdf,
    #[error("the PDF file is encrypted; encrypted files cannot be read")]
    Encrypted,
    #[error("the PDF file is damaged near byte {offset}: {message}")]
    Syntax {
        offset: usize,
        message: &'static str,
    },
    #[error("the PDF file is damaged: {0}")]
    Damaged(&'static str),
    #[error("the PDF file is too large to read: {0}")]
    LimitExceeded(&'static str),
    #[error("unsupported stream filter {0}")]
    UnsupportedFilter(String),
    #[error("the PDF file has no page {0}")]
    NoSuchPage(usize),
}

/// Bounds on what an untrusted file may make the reader do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Largest size of one decoded stream, and of everything decoded to read
    /// the content or the text of one page.
    pub decoded_bytes: usize,
    /// Largest total size of decoded object streams and cross-reference
    /// streams, which stay in memory.
    pub object_stream_bytes: usize,
    /// Most pages a document may have.
    pub pages: usize,
    /// Most content-stream operators run for the text of one page.
    pub operators: usize,
    /// Most glyphs in the text of one page.
    pub glyphs: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            decoded_bytes: 256 << 20,
            object_stream_bytes: 128 << 20,
            pages: 1_000_000,
            operators: 5_000_000,
            glyphs: 2_000_000,
        }
    }
}
