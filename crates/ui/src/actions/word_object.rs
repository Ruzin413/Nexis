//! Pictures, shapes and text boxes of a Word document: what can be done with
//! them, and what the ribbon shows of the selected one.

use crate::colors::Paint;
use crate::shape_picker::Pick;

/// Pictures, shapes, text boxes and charts of a Word document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordObjectCommand {
    /// Asks for picture files and puts them at the caret.
    Pictures,
    /// Asks which window or part of the screen becomes a picture.
    Screen,
    /// Asks for a file that goes into the document.
    File,
    /// Opens or saves the file that the selected picture stands for.
    OpenFile,
    /// Asks who is to sign, for a new line or the selected one.
    Signature,
    TextBox,
    /// One of the icons, by its name.
    Icon(&'static str),
    /// A new diagram, of the selected text if there is any.
    Diagram(ed_shapes::Diagram),
    /// The list of the selected diagram, in a pane.
    DiagramList,
    /// One of the cover pages, by its place in the list; asks what it says.
    Cover(u8),
    RemoveCover,
    /// A large first letter for the paragraph: in the margin, in the text,
    /// or none.
    DropCap(Option<bool>),
    /// Asks how large it is.
    DropCapOptions,
    /// New text with one of the looks of [`crate::actions::WordCatalog`].
    FancyText(usize),
    /// The same look for all text of the selected shape; `None` for plain.
    TextLook(Option<usize>),
    /// The form the text of the shape is bent into.
    Bend(Option<&'static str>),
    /// Asks for the kind of a new chart.
    Chart,
    /// Asks for another kind for the selected chart.
    ChartKind,
    /// The numbers of the selected chart in a small sheet.
    ChartNumbers,
    /// The titles, axes and series of the selected chart.
    ChartParts,
    /// The next drag on the page draws this shape.
    Draw(Pick),
    /// `None`: in the line, like a letter.
    Wrap(Option<ObjectWrap>),
    /// One of the nine places on the page, from 0 at the left and top to 2.
    Position(u8, u8),
    Order(ObjectOrder),
    /// With the margins, or several with each other.
    Align(ObjectAlign),
    /// The same room between several, left to right or top to bottom.
    Distribute {
        across: bool,
    },
    /// Makes one object of the selected ones.
    Group,
    Ungroup,
    /// The list of all objects, in a pane.
    List,
    /// Clockwise, in degrees.
    Turn(i32),
    /// Left to right, or top to bottom.
    Flip {
        across: bool,
    },
    /// The handles cut the picture, until it is clicked again.
    Crop,
    Replace,
    Reset,
    /// Type in the shape.
    EditText,
    ChangeShape(&'static str),
    Fill(Paint),
    Outline(Paint),
    /// Thickness of the outline, in eighths of a point.
    Weight(u16),
    /// Size, place and alternative text in a dialog.
    Details,
    AltText,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectWrap {
    Square,
    Tight,
    Through,
    TopAndBottom,
    Behind,
    Front,
}

impl ObjectWrap {
    pub const ALL: [(ObjectWrap, &str, &str); 6] = [
        (
            ObjectWrap::Square,
            "Square",
            "Text goes around the box of the object.",
        ),
        (
            ObjectWrap::Tight,
            "Tight",
            "Text follows the outline of the object.",
        ),
        (
            ObjectWrap::Through,
            "Through",
            "As tight, and into gaps in the object too.",
        ),
        (
            ObjectWrap::TopAndBottom,
            "Top and Bottom",
            "Text stops above the object and goes on below it.",
        ),
        (
            ObjectWrap::Behind,
            "Behind Text",
            "The object lies under the text, which does not move.",
        ),
        (
            ObjectWrap::Front,
            "In Front of Text",
            "The object lies on the text, which does not move.",
        ),
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectOrder {
    Forward,
    ToFront,
    Backward,
    ToBack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectAlign {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectKind {
    Picture,
    Chart,
    Shape,
    TextBox,
    Line,
    /// A picture that stands for a file.
    File,
    Signature,
}

/// The selected object, for the ribbon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WordObjectState {
    pub kind: ObjectKind,
    pub wrap: Option<ObjectWrap>,
    pub cropping: bool,
    /// How many are selected.
    pub count: usize,
    /// It is a group.
    pub group: bool,
    pub diagram: bool,
    /// It has text.
    pub text: bool,
    pub bend: Option<&'static str>,
    pub fill: Paint,
    pub outline: Paint,
    /// Eighths of a point.
    pub weight: u16,
    /// The colours of the document's theme.
    pub theme: [u32; 12],
}
