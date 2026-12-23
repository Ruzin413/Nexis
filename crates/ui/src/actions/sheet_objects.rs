//! Pictures, shapes, text boxes and diagrams over the cells: what can be
//! done with them, and what the ribbon shows of the selected ones.

use super::word_object::{ObjectAlign, ObjectKind, ObjectOrder};
use crate::colors::Paint;
use crate::shape_picker::Pick;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetObjectCommand {
    /// Asks for picture files and puts them at the active cell.
    Pictures,
    /// The next drag over the cells draws a box for text.
    TextBox,
    /// The next drag over the cells draws this shape.
    Draw(Pick),
    /// An icon of `ed-shapes`.
    Icon(&'static str),
    Diagram(ed_shapes::Diagram),
    /// The list that the selected diagram is drawn from.
    DiagramList,
    /// Fancy Text in the style at this index of
    /// [`SlideFancyState::styles`](super::SlideFancyState::styles): new, or
    /// for the marked text.
    Fancy(usize),
    /// The same for the text of the selected shapes.
    LetterStyle(usize),
    /// Bends the text into a form by its name in the file.
    Bend(Option<&'static str>),
    /// 0xRRGGBB for the line around the letters.
    LetterLine(Option<u32>),
    LetterShadow(bool),
    Order(ObjectOrder),
    Align(ObjectAlign),
    /// The same gaps between three or more objects.
    Distribute {
        across: bool,
    },
    Group,
    Ungroup,
    /// Clockwise, in degrees.
    Turn(i32),
    /// Left to right, or top to bottom.
    Flip {
        across: bool,
    },
    EditText,
    ChangeShape(&'static str),
    /// Arrows at the start and the end of the selected lines.
    Arrows([bool; 2]),
    Fill(Paint),
    Outline(Paint),
    /// Thickness of the outline, in eighths of a point.
    Weight(u16),
    /// A dash by its name in the file.
    Dash(&'static str),
    Shadow(bool),
    /// Size and rotation in a dialog.
    Size,
    AltText,
    /// Shows or hides the list of all objects.
    Pane,
    Delete,
}

/// The selected objects on a sheet, for the ribbon. Looks are those of the
/// first one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SheetObject {
    pub kind: ObjectKind,
    pub count: usize,
    pub can_group: bool,
    pub can_ungroup: bool,
    pub takes_text: bool,
    pub diagram: bool,
    pub fill: Paint,
    pub outline: Paint,
    /// Eighths of a point.
    pub weight: u16,
    pub arrows: Option<[bool; 2]>,
    /// The colors of the workbook's theme.
    pub theme: [u32; 12],
}
