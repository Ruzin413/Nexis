//! Pictures, charts and shapes: how they are cropped, where they are on the
//! page and how text goes around them.
//!
//! The text of a text box is a story of blocks in a container of its own,
//! [`Container::Box`], as notes have. The shape is an object in the text of
//! the paragraph it is anchored to.

use ed_shapes::{Adjust, Dash};

use super::*;
use crate::slides::{Gradient, LineEnds, Shadow};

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
    /// What it is called in the list of objects.
    pub name: String,
    /// Alternative text.
    pub description: String,
    /// It only pleases the eye, and needs no alternative text.
    pub decorative: bool,
    /// Not shown and not printed.
    pub hidden: bool,
    /// Its border.
    pub line: Option<ShapeLine>,
    /// The form it is cut to, as [`Shape::form`]; `None` for its rectangle.
    pub form: Option<String>,
    pub tone: Tone,
    pub shadow: Option<Shadow>,
    /// The markup this image was read from.
    pub origin: Option<Arc<str>>,
}

/// How the colours of a picture are changed when it is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Tone {
    /// In 1/1000 percent, from -100,000 to 100,000; 0 is as it is.
    pub bright: i32,
    pub contrast: i32,
    pub gray: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub enum ShapeFill {
    #[default]
    None,
    Solid(Color),
    Gradient(Gradient),
    /// A pattern or picture, which stays in the file.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ShapeLine {
    pub color: Color,
    pub width: Emu,
    pub dash: Dash,
    /// Arrowheads, for lines with ends.
    pub ends: LineEnds,
}

impl Default for ShapeLine {
    /// Word's: thin and black.
    fn default() -> Self {
        ShapeLine {
            color: Color::Rgb(0),
            width: 6350,
            dash: Dash::default(),
            ends: LineEnds::default(),
        }
    }
}

/// A simple shape, with text in it or not.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Shape {
    /// DrawingML's name of the form: `rect`, `roundRect`, `ellipse`,
    /// `line`, `rightArrow` and so on. [`CUSTOM_FORM`] for an outline of its
    /// own, which stays in the file.
    pub form: String,
    /// Where its yellow handles are; those not stated are the form's own.
    pub adjusts: Vec<Adjust>,
    pub width: Emu,
    pub height: Emu,
    /// Clockwise, in 1/60000 of a degree.
    pub rotation: i32,
    /// Mirrored left to right, and top to bottom.
    pub flip: [bool; 2],
    pub placement: Option<Placement>,
    pub fill: ShapeFill,
    /// How much shines through a plain fill, in 1/1000 percent.
    pub clear: u32,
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
    pub shadow: Option<Shadow>,
    /// What it is called in the list of objects.
    pub name: String,
    /// Alternative text.
    pub description: String,
    /// It only pleases the eye, and needs no alternative text.
    pub decorative: bool,
    /// Not shown and not printed.
    pub hidden: bool,
    pub origin: Option<Arc<str>>,
}

impl Default for Shape {
    /// Word's plain text box, 5 by 2.5 cm.
    fn default() -> Self {
        Shape {
            form: "rect".into(),
            adjusts: Vec::new(),
            width: 1_800_000,
            height: 900_000,
            rotation: 0,
            flip: [false; 2],
            placement: Some(Placement::default()),
            fill: ShapeFill::Solid(Color::Rgb(0xFF_FFFF)),
            clear: 0,
            line: Some(ShapeLine::default()),
            text: None,
            text_color: None,
            grow: false,
            insets: [91_440, 45_720, 91_440, 45_720],
            text_place: Place::Start,
            shadow: None,
            name: String::new(),
            description: String::new(),
            decorative: false,
            hidden: false,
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

    /// Whether it is a picture or shape that is not shown.
    pub fn is_hidden(&self) -> bool {
        match self {
            Inline::Image(i) => i.hidden,
            Inline::Shape(s) => s.hidden,
            _ => false,
        }
    }
}

impl Doc {
    /// A container for the text of a new shape.
    pub fn new_box_id(&self) -> BoxId {
        let last = self.boxes.keys().next_back();
        BoxId(last.map_or(1, |b| b.0.saturating_add(1)))
    }

    /// A key for a new picture whose file ends with `ending`; `skip` for
    /// one that comes after others that are not in the document yet.
    pub fn new_media_key(&self, ending: &str, skip: usize) -> String {
        let numbers = self.media.len() + 1 + skip..;
        let key = |n: usize| format!("image{n}.{ending}");
        // More numbers than keys: one is free.
        let mut free = numbers.map(key).filter(|k| !self.media.contains_key(k));
        free.next().unwrap_or_default()
    }

    /// The object at a place in the text.
    pub fn object_at(&self, at: Pos) -> Option<&Inline> {
        self.paragraph(at.block)?.text.object_at(at.offset)
    }
}
