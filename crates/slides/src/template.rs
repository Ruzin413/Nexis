//! Templates: presentations to start from, what each is for, and the
//! recipes they are made from.
//!
//! - [`make`] builds a presentation from a [`Recipe`].
//! - [`new_slide`] makes one slide from words and a [`Block`] in the design a
//!   presentation has; [`crate::SlideEditor::add_block_slide`] adds it.
//! - [`crate::SlideEditor::change_design`] gives a presentation another design
//!   and leaves its words; `change_colors` changes only the colors.
//! - [`ours`] are the templates of Nexis; [`Templates`] knows all, the
//!   user's own ones too.
//!
//! Nothing in a recipe can break a slide: numbers are brought into range,
//! letters get a color that can be read on what is below them, text is set
//! smaller until it fits. What still does not fit is told.

mod about;
mod blocks;
mod build;
mod change;
mod chart;
mod colors;
mod decor;
mod draw;
mod insert;
pub mod invent;
mod measure;
pub mod ours;
mod package;
mod recipe;
mod settle;
#[cfg(test)]
mod tests;

use ed_model::slides::Presentation;
use ed_pptx::PptxFile;

pub use about::{About, TemplateError, TemplateId, Templates};
pub use blocks::{Bar, Block, Chart, Item, Items, Picture, Plan, PlanRow, Quote, Series, Table};
pub use change::{Redesign, design_ops};
pub use decor::{KINDS as DECORATIONS, is_known as is_decoration};
pub use insert::new_slide;
pub use recipe::{Back, ColorSet, Decor, Fonts, Frame, Look, Page, Place, Recipe, Slide};
pub use settle::{is_dark, readable, settle};

/// A presentation with the package to save it from.
pub struct Made {
    pub pres: Presentation,
    pub file: PptxFile,
    /// What was made smaller, was left out or does not fit, in plain words.
    pub notes: Vec<String>,
}

/// Builds the presentation of a recipe. It fails only when the file cannot
/// be put together, not for what the recipe says.
pub fn make(recipe: &Recipe) -> Result<Made, TemplateError> {
    make_with(recipe, 0, None)
}

/// A picture on every page, .png or .jpg.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Logo {
    pub bytes: Vec<u8>,
    /// "png" or "jpg".
    pub kind: &'static str,
    /// Pixels.
    pub width: u32,
    pub height: u32,
}

/// The same in one of its sets of colors, and with a logo on its pages.
pub fn make_with(recipe: &Recipe, set: usize, logo: Option<&Logo>) -> Result<Made, TemplateError> {
    let (pres, file, notes) = build::make(recipe, logo, set)?;
    Ok(Made { pres, file, notes })
}

/// Where the ornaments of a recipe lie behind text, by the page: left, top,
/// width, height.
pub fn covered_text(recipe: &Recipe) -> Vec<(String, [f64; 4])> {
    build::covered(recipe)
}

/// The sets of colors of a recipe, as readable themes: dark 1, light 1,
/// dark 2, light 2, accents 1 to 6, link, followed link.
pub fn color_sets(recipe: &Recipe) -> Vec<(String, crate::design::Colors)> {
    let sets = colors::clean(&recipe.colors);
    let sets = sets.into_iter();
    sets.map(|(name, set)| (name, colors::numbers(&set)))
        .collect()
}
