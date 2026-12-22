//! Commands for whole slides on the Home tab of a presentation, and what it
//! shows of them.

use std::rc::Rc;

use gpui::SharedString;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlidePageCommand {
    /// The layout at this index of [`SlidePageState::layouts`].
    Layout(usize),
    /// Everything back in the places of the layout.
    Reset,
    Section(SectionCommand),
}

/// About the section of the shown slide, unless it says otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionCommand {
    /// Asks for a name; the shown slide is the first of the new section.
    Add,
    Rename,
    /// The slides stay.
    Remove,
    RemoveAll,
    DeleteWithSlides,
    Move {
        up: bool,
    },
    /// Shows only the names of all sections in the list of slides, or the
    /// slides as well.
    FoldAll(bool),
}

/// A layout as a small picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlideLayoutPicture {
    pub name: SharedString,
    /// Left, top, width and height of its placeholders in parts of the
    /// slide, and whether it is a title.
    pub places: Vec<([f32; 4], bool)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlidePageState {
    pub layouts: Rc<Vec<SlideLayoutPicture>>,
    /// The one of the shown slide.
    pub layout: Option<usize>,
    /// The section of the shown slide.
    pub section: Option<usize>,
    pub sections: usize,
    /// The shown slide is not the first of a section, so one can start here.
    pub can_add: bool,
}
