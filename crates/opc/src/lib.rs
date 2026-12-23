//! Open Packaging Convention: the zip-and-XML container behind `.docx` and
//! `.xlsx`.
//!
//! A package is a zip archive of *parts*. `[Content_Types].xml` says what each
//! part is (by extension or by explicit part name), and relationship files
//! link parts to each other: `_rels/.rels` for the package itself and
//! `<dir>/_rels/<file>.rels` for a part.
//!
//! Nothing here knows about Word or Excel; the format crates build on
//! [`Package`]. See `Plan.md`, section 3.
//!
//! Opening and saving an unmodified package writes every part back with the
//! same bytes, in the same order, so a file this layer does not understand
//! still survives a round trip.

mod content_types;
mod custom;
mod package;
mod rels;
mod xml;

#[cfg(test)]
mod tests;

pub use custom::CustomText;
pub use package::{Limits, Package};
pub use rels::{Relationship, rels_part_name, resolve_target};
pub use xml::uncounted_mark;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("not a readable zip archive: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error("input or output failed: {0}")]
    Io(#[from] std::io::Error),

    #[error("malformed XML: {0}")]
    Xml(String),

    #[error("part name {0:?} is not acceptable")]
    BadPartName(String),

    #[error("part {0:?} appears more than once; names differ only in ASCII case")]
    DuplicatePart(String),

    #[error("the package has no /[Content_Types].xml part")]
    MissingContentTypes,

    #[error("/[Content_Types].xml: {0}")]
    BadContentTypes(String),

    #[error("relationship file {0:?}: {1}")]
    BadRelationships(String, String),

    #[error("relationship Id {0:?} is already used by this source")]
    DuplicateRelationshipId(String),

    #[error("the archive has more than {limit} entries")]
    TooManyEntries { limit: usize },

    #[error("part {name:?} grows past {limit} bytes")]
    PartTooLarge { name: String, limit: u64 },

    #[error("the uncompressed package is larger than {limit} bytes")]
    PackageTooLarge { limit: u64 },

    #[error("target {target:?} of {from:?} leaves the package root")]
    TargetEscapesRoot { from: String, target: String },

    #[error("target {0:?} is not a valid URI path")]
    BadTarget(String),
}
