//! From-scratch PDF writer for new files. See Plan.md, section 4.
//!
//! Turns [`ed_render::DisplayList`] pages into PDF objects, embeds TrueType
//! fonts and writes a PDF 1.7 file. Reading and editing existing PDFs is the
//! work of `ed-pdf-read`.
//!
//! # What the app gives
//!
//! Fonts, pictures and pages are enough for a file that looks right. The rest
//! is optional, and each part works without the others:
//!
//! - [`PdfExport::set_options`], before the first page: `small` for every
//!   file a user saves, `pdf_a` for archives, a [`Protection`] for a password.
//! - [`PdfExport::set_properties`]: title, author, language, times.
//! - [`PdfExport::add_bookmark`] for each heading, in the order of the
//!   document, with the place where it stands.
//! - [`Link`]s of a page, in [`PageMarks::links`]. A link inside the file
//!   leads to a [`Place`] or to the name of one ([`PdfExport::add_place`]),
//!   which may be on a page that is added later.
//! - [`PdfExport::set_page_labels`] when pages are not simply numbered from 1.
//! - The structure, for screen readers and for copying: an [`Element`] for
//!   each heading, paragraph, list, table and picture, in reading order, and
//!   in [`PageMarks::content`] which part of the page belongs to it. The
//!   simplest way is [`Content::Area`] with the boxes of the layout: the lines
//!   of a paragraph, the box of a cell, the frame of a picture. Links need no
//!   element, the writer makes them. A picture needs an alternative text.
//!
//! ```
//! use ed_pdf::*;
//! use ed_render::{DisplayList, Point, Rect};
//!
//! # fn main() -> Result<(), Error> {
//! let mut pdf = PdfExport::new();
//! pdf.set_options(Options { small: true, ..Options::default() })?;
//! pdf.set_properties(Properties {
//!     title: "Annual report".into(),
//!     language: "en-US".into(),
//!     ..Properties::default()
//! });
//! let heading = pdf.add_element(None, Element::new(Role::Heading(1)));
//! let text = pdf.add_element(None, Element::new(Role::Paragraph));
//! let marks = PageMarks {
//!     links: vec![Link {
//!         rect: Rect::new(96.0, 150.0, 80.0, 20.0),
//!         target: Target::Address("https://example.org".into()),
//!         description: "The website".into(),
//!     }],
//!     content: vec![
//!         (Content::Area(Rect::new(96.0, 96.0, 600.0, 30.0)), heading),
//!         (Content::Area(Rect::new(96.0, 130.0, 600.0, 200.0)), text),
//!     ],
//! };
//! // Pixels of 1/96 inch are 0.75 points.
//! let list = DisplayList::default();
//! pdf.add_marked_page(612.0, 792.0, 0.75, &list, &[], &marks)?;
//! pdf.add_bookmark(Bookmark {
//!     level: 1,
//!     title: "Introduction".into(),
//!     target: Target::Place(Place { page: 0, at: Point::new(0.0, 96.0) }),
//! });
//! let file = pdf.finish()?;
//! assert!(file.starts_with(b"%PDF-1.7"));
//! # Ok(())
//! # }
//! ```

pub mod crypt;
pub mod export;
pub mod file;
mod font;
mod layer;
mod meta;
mod navigation;
pub mod object;
mod page;
mod picture;
mod protect;
mod sfnt;
mod structure;

pub use export::{Options, PageMarks, PdfExport, TextSpan};
pub use meta::Properties;
pub use navigation::{Bookmark, LabelStyle, Link, PageLabels, Place, Target};
pub use object::Object;
pub use picture::Picture;
pub use protect::{Allowed, Protection};
pub use structure::{Content, Element, ElementId, ListKind, Names, Role};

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
    #[error("{0}")]
    InvalidOptions(&'static str),
    #[error("the element belongs to another file")]
    UnknownElement,
    #[error("invalid object number {0}")]
    InvalidObjectNumber(u32),
}
