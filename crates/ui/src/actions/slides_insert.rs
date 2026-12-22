//! Commands of the Insert tab of a presentation.

use gpui::SharedString;

use crate::shape_picker::Pick;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InsertCommand {
    HeaderFooter,
    /// A field at the caret; without one, the Header & Footer dialog.
    SlideNumber,
    /// The same with a list of formats.
    DateTime,
    /// Puts this at the caret.
    Symbol(SharedString),
    /// The next drag on the slide draws it.
    Shape(Pick),
    /// The same with an icon of `ed-shapes`.
    Icon(&'static str),
    /// Gives the selected shapes this form.
    ChangeShape(&'static str),
    /// Puts arrows at the start and the end of the selected lines, or takes
    /// them off.
    Arrows([bool; 2]),
}

/// What of the Insert tab fits the selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SlideInsertState {
    /// A shape that can get another form.
    pub shape: bool,
    /// The arrows of the selected line.
    pub line: Option<[bool; 2]>,
}
