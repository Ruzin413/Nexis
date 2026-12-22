//! Pictures, charts and shapes: how they are cropped, where they are on the
//! page and how text goes around them.
//!
//! The text of a text box is a story of blocks in a container of its own,
//! [`Container::Box`], as notes have. The shape is an object in the text of
//! the paragraph it is anchored to.

use super::*;

/// The text in a shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BoxId(pub u32);

/// The content type of a chart part, as [`Media::content_type`].
pub const CHART_TYPE: &str = "application/vnd.openxmlformats-officedocument.drawingml.chart+xml";

/// [`Shape::form`] of a shape with an outline of its own.
pub const CUSTOM_FORM: &str = "custom";

/// How much of a picture is cut off at each side, in 1/1000 percent of its
/// size. Negative values add empty space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Crop {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// How text goes around an object that is not in the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Wrap {
    #[default]
    Square,
    /// Along the outline of the picture; draw as [`Wrap::Square`] if that is
    /// not known.
    Tight,
    /// As tight, and into gaps in the picture too.
    Through,
    TopAndBottom,
    /// Not at all: the object lies on the text.
    Front,
    /// The text lies on the object.
    Behind,
}

/// The sides of the object that text goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum WrapSide {
    #[default]
    Both,
    Left,
    Right,
    /// The side with more room.
    Largest,
}

/// What a horizontal place is measured from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum FromX {
    Page,
    Margin,
    #[default]
    Column,
    Character,
    LeftMargin,
    RightMargin,
    InsideMargin,
    OutsideMargin,
}

/// What a vertical place is measured from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum FromY {
    Page,
    Margin,
    /// The top of the paragraph the object is anchored to.
    #[default]
    Paragraph,
    Line,
    TopMargin,
    BottomMargin,
    InsideMargin,
    OutsideMargin,
}

/// A place in one direction: a distance, or aligned with what it is
/// measured from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    At(Emu),
    /// Left or top.
    Start,
    Center,
    /// Right or bottom.
    End,
    Inside,
    Outside,
}

/// Where an object is that is not in the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Placement {
    pub wrap: Wrap,
    pub side: WrapSide,
    pub from_x: FromX,
    pub x: Place,
    pub from_y: FromY,
    pub y: Place,
    /// Room that text leaves: left, top, right and bottom.
    pub distance: [Emu; 4],
    /// Objects with a higher number lie on those with a lower one.
    pub order: u32,
}

impl Default for Placement {
    /// Where Word puts a picture that has just left the line.
    fn default() -> Self {
        Placement {
            wrap: Wrap::Square,
            side: WrapSide::Both,
            from_x: FromX::Column,
            x: Place::At(0),
            from_y: FromY::Paragraph,
            y: Place::At(0),
            distance: [114_300, 0, 114_300, 0],
            order: 251_658_240,
        }
    }
}

/// A picture or chart. Its bytes are in [`Doc::media`]: for a chart they
/// are the chart part, with [`CHART_TYPE`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Image {
    /// Key into [`Doc::media`].
    pub media: String,
    pub width: Emu,
    pub height: Emu,
    pub crop: Crop,
    /// Clockwise, in 1/60000 of a degree.
    pub rotation: i32,
    /// Mirrored left to right, and top to bottom.
    pub flip: [bool; 2],
    /// `None` for a picture in the line, like a letter.
    pub placement: Option<Placement>,
    /// Alternative text.
    pub description: String,
    /// The markup this image was read from.
    pub origin: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub enum ShapeFill {
    #[default]
    None,
    Solid(Color),
    /// A gradient, pattern or picture, which stays in the file.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ShapeLine {
    pub color: Color,
    pub width: Emu,
}

/// A simple shape, with text in it or not.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Shape {
    /// DrawingML's name of the form: `rect`, `roundRect`, `ellipse`,
    /// `line`, `rightArrow` and so on. [`CUSTOM_FORM`] for an outline of its
    /// own, which stays in the file.
    pub form: String,
    pub width: Emu,
    pub height: Emu,
    /// Clockwise, in 1/60000 of a degree.
    pub rotation: i32,
    /// Mirrored left to right, and top to bottom.
    pub flip: [bool; 2],
    pub placement: Option<Placement>,
    pub fill: ShapeFill,
    pub line: Option<ShapeLine>,
    /// The container of its text.
    pub text: Option<BoxId>,
    /// The colour of text that has none of its own.
    pub text_color: Option<Color>,
    /// The shape becomes as high as its text needs.
    pub grow: bool,
    /// Room around the text: left, top, right and bottom.
    pub insets: [Emu; 4],
    /// Where the text is in a shape that is higher: start, center or end.
    pub text_place: Place,
    /// Alternative text.
    pub description: String,
    pub origin: Option<Arc<str>>,
}

impl Default for Shape {
    /// Word's plain text box, 5 by 2.5 cm.
    fn default() -> Self {
        Shape {
            form: "rect".into(),
            width: 1_800_000,
            height: 900_000,
            rotation: 0,
            flip: [false; 2],
            placement: Some(Placement::default()),
            fill: ShapeFill::Solid(Color::Rgb(0xFF_FFFF)),
            line: Some(ShapeLine {
                color: Color::Rgb(0),
                width: 6350,
            }),
            text: None,
            text_color: None,
            grow: false,
            insets: [91_440, 45_720, 91_440, 45_720],
            text_place: Place::Start,
            description: String::new(),
            origin: None,
        }
    }
}

impl Media {
    pub fn is_chart(&self) -> bool {
        self.content_type == CHART_TYPE
    }
}

impl Inline {
    /// Size and place of a picture or shape.
    pub fn placement(&self) -> Option<Placement> {
        match self {
            Inline::Image(i) => i.placement,
            Inline::Shape(s) => s.placement,
            Inline::Control(_) | Inline::Watermark(_) | Inline::Opaque(_) => None,
        }
    }
}

impl Doc {
    /// A container for the text of a new shape.
    pub fn new_box_id(&self) -> BoxId {
        let last = self.boxes.keys().next_back();
        BoxId(last.map_or(1, |b| b.0.saturating_add(1)))
    }

    /// The object at a place in the text.
    pub fn object_at(&self, at: Pos) -> Option<&Inline> {
        self.paragraph(at.block)?.text.object_at(at.offset)
    }
}
