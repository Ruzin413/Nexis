//! PowerPoint files (.pptx): read into [`Presentation`], saved as a patch.
//!
//! [`open`] reads a file into the model and keeps the package it came from
//! in a [`PptxFile`]. [`PptxFile::save`] writes the model back:
//! - With no change, every part keeps its bytes.
//! - An edited slide changes only its own part, and in it only the shapes
//!   that changed; each changed shape keeps its markup except the position,
//!   fill, outline, shadow, link or text that changed. Animations, comments,
//!   charts and video stay as they are.
//! - Other theme colours and fonts change only the theme part.
//! - Edited notes change the notes page's text; the first notes of a file
//!   bring a notes master.
//! - Links to a deleted slide are left out.
//! - Animation steps of deleted shapes are removed, so PowerPoint has
//!   nothing to repair.
//! - Added, duplicated, deleted and moved slides keep the presentation
//!   part, relationships, content types and sections consistent. A
//!   duplicate copies its slide's notes and charts; parts only a deleted
//!   slide used are removed.
//!
//! See `shapes.rs` for what becomes opaque.

mod actions;
mod anim;
mod charts;
mod clips;
mod comments;
pub mod effect_names;
pub mod effects;
mod fonts;
mod form;
mod form_cell;
mod form_reuse;
mod form_table;
mod form_theme;
mod headers;
mod look;
mod masters;
mod notes;
mod properties;
mod props;
mod read;
mod resize;
mod shapes;
mod show;
mod single;
mod snippet;
mod template;
mod text;
mod transitions;
mod write;
mod xml;

#[cfg(test)]
mod anim_tests;
#[cfg(test)]
mod charts_tests;
#[cfg(test)]
mod form_tests;
#[cfg(test)]
mod look_tests;
#[cfg(test)]
mod masters_tests;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use ed_model::slides::{LayoutId, Presentation, SlideId};
use ed_opc::{Package, resolve_target};
use thiserror::Error;

pub use fonts::EmbeddedFont;
pub use form_reuse::Reused;
pub use properties::{Properties, read_properties, write_properties};
pub use single::{SingleLink, read_single, write_single};
pub use snippet::read_shapes;
pub use template::{blank, save_new};

pub(crate) const REL_BASE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Package(#[from] ed_opc::Error),
    #[error("malformed XML in {0}")]
    Xml(String),
    #[error("the file has no {0}")]
    Missing(&'static str),
    #[error("the presentation does not fit the model: {0}")]
    Model(String),
}

/// A slide as it was in the file.
#[derive(Clone, Debug)]
pub(crate) struct OrigSlide {
    pub id: SlideId,
    pub part: String,
    /// Its `p:sldId` number.
    pub number: u32,
    /// Its relationship from the presentation part.
    pub rel_id: String,
}

/// The file a presentation was read from, kept for saving.
#[derive(Clone, Debug)]
pub struct PptxFile {
    package: Package,
    main_part: String,
    /// The presentation part's text as read.
    xml: String,
    slides: Vec<OrigSlide>,
    layout_parts: HashMap<LayoutId, String>,
    /// Sections as read, if the model holds them.
    sections: Option<Vec<(String, String, usize)>>,
    /// The model as read.
    snapshot: Presentation,
    taken: form_reuse::Taken,
}

/// Reads a presentation.
pub fn open(bytes: &[u8]) -> Result<(Presentation, PptxFile), Error> {
    let package = Package::open(bytes)?;
    let main_part = package
        .relationships(None)?
        .into_iter()
        .find(|r| !r.external && r.rel_type.ends_with("/officeDocument"))
        .map(|r| resolve_target(None, &r.target))
        .transpose()?
        .ok_or(Error::Missing("presentation part"))?;
    read::read_package(package, main_part)
}
