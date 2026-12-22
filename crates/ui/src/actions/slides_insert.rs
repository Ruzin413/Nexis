//! Commands of the Insert tab of a presentation.

use std::rc::Rc;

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
    /// Asks what a click on the selected shapes does in the slide show.
    Action,
    /// A new diagram of this kind.
    Diagram(ed_shapes::Diagram),
    /// Puts one in the place of the selected shape, with its text.
    TextToDiagram(ed_shapes::Diagram),
    /// Shows or hides the list of the selected diagram.
    DiagramList,
    /// Fancy Text in the style at this index of [`SlideFancyState::styles`]:
    /// a new one, or the selected text.
    Fancy(usize),
    /// Bends the text of the selected shape into this form.
    Bend(Option<&'static str>),
    /// 0xRRGGBB for the line around the letters.
    LetterLine(Option<u32>),
    LetterShadow(bool),
}

/// A style of Fancy Text, for its small picture.
#[derive(Clone, Debug, PartialEq)]
pub struct FancyPicture {
    pub name: &'static str,
    /// From top to bottom; empty for letters without a filling.
    pub fill: Vec<u32>,
    pub line: Option<u32>,
    /// Its color and opacity.
    pub shadow: Option<(u32, u8)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlideFancyState {
    pub styles: Rc<Vec<FancyPicture>>,
    /// Text is chosen that can have a line and a shadow.
    pub text: bool,
    /// The text of the selected shape can be bent.
    pub bends: bool,
    /// The form it is bent into.
    pub form: Option<&'static str>,
    pub line: Option<u32>,
    pub shadow: bool,
}

/// What of the Insert tab fits the selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SlideInsertState {
    /// A shape that can get another form.
    pub shape: bool,
    /// A chart whose kind and numbers can change.
    pub chart: bool,
    /// A diagram whose list can be changed.
    pub diagram: bool,
    /// A shape whose text can become a diagram.
    pub diagram_text: bool,
    /// Something a click can be set for.
    pub action: bool,
    /// The arrows of the selected line.
    pub line: Option<[bool; 2]>,
}
