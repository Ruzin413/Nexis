//! Reads PDF files: objects, stream filters, the page tree, text with
//! positions, and pages as display lists.
//!
//! Files are untrusted. Every loop and allocation is bounded by the size of
//! the file or by [`Limits`].

mod annotations;
mod canvas;
mod cmap;
mod color;
mod document;
mod encoding;
mod fax;
mod field_look;
mod filter;
mod font;
mod forms;
mod function;
mod glyphs;
mod image;
mod jbig2;
mod jpeg;
mod matrix;
mod navigation;
mod object;
mod pages;
mod parse;
mod path;
mod raster;
mod resources;
mod security;
mod shading;
mod spelling;
mod tables;
mod text;
mod view;
mod write;
mod xref;

pub use annotations::{Annotation, AnnotationKind, Mark, Style};
pub use document::{Document, Page, Permissions, Rect, text_string};
pub use field_look::{ShapeText, ShapedLine};
pub use filter::{Decoded, ImageFormat};
pub use forms::{Field, FieldKind, Signature, Widget};
pub use glyphs::{FontFile, FontRequest, FontSource, text_width};
pub use image::Picture;
pub use navigation::{Bookmark, Goal, PageLink};
pub use object::{Dict, Object, Reference, Stream};
pub use text::{PageText, TextGlyph, TextRun};
pub use view::{Figure, PageParts, PageView, Renderer, TextPart};

/// Errors from reading a PDF file.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("this is not a PDF file")]
    NotPdf,
    #[error("the PDF file is protected with a password")]
    Encrypted,
    #[error("the PDF file is protected in a way that is not supported")]
    UnknownEncryption,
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
    #[error("a PDF file needs at least one page")]
    LastPage,
    #[error("there is no such annotation")]
    NoSuchAnnotation,
    #[error("the annotation marks nothing")]
    EmptyAnnotation,
    #[error("there is no such form field")]
    NoSuchField,
    #[error("{0}")]
    WrongValue(&'static str),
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
    /// Most points in the outlines of one page.
    pub path_points: usize,
    /// Most pixels of one picture; larger ones are made smaller.
    pub picture_pixels: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            decoded_bytes: 256 << 20,
            object_stream_bytes: 128 << 20,
            pages: 1_000_000,
            operators: 5_000_000,
            glyphs: 2_000_000,
            path_points: 4_000_000,
            picture_pixels: 16_000_000,
        }
    }
}
