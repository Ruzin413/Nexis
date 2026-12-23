//! Pictures, charts and shapes: how they are cropped, where they are on the
//! page and how text goes around them.
//!
//! The text of a text box is a story of blocks in a container of its own,
//! [`Container::Box`], as notes have. The shape is an object in the text of
//! the paragraph it is anchored to.

use ed_shapes::{Adjust, Dash};

use super::*;
use crate::slides::{CustomForm, Gradient, LineEnds, Shadow, Warp};

/// The text in a shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BoxId(pub u32);

/// The content type of a chart part, as [`Media::content_type`].
pub const CHART_TYPE: &str = "application/vnd.openxmlformats-officedocument.drawingml.chart+xml";

/// [`Shape::form`] of a shape with an outline of its own, [`Shape::custom`].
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
    /// A file or a line for a signature. Such a picture is always in the
    /// line, upright and whole.
    pub stands: Option<Box<Stands>>,
    /// The markup this image was read from.
    pub origin: Option<Arc<str>>,
}

impl Image {
    /// All it needs of [`Doc::media`].
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        let file = match self.stands.as_deref() {
            Some(Stands::File(e)) => Some(e.file.as_str()),
            _ => None,
        };
        std::iter::once(self.media.as_str()).chain(file)
    }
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
    /// 1 to 3: as thick as this line of the theme, whatever `width` says.
    /// [`Theme::line_width`] knows.
    pub themed: Option<u8>,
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
            themed: None,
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
    /// own.
    pub form: String,
    pub custom: Option<CustomForm>,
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
    /// The text is stretched and bent into this form.
    pub warp: Option<Warp>,
    pub shadow: Option<Shadow>,
    /// 1 to 3: without a shadow of its own it has this one of the theme.
    /// [`Theme::shape_shadow`] knows.
    pub effect: Option<u8>,
    /// What it is called in the list of objects.
    pub name: String,
    /// Alternative text.
    pub description: String,
    /// It only pleases the eye, and needs no alternative text.
    pub decorative: bool,
    /// Not shown and not printed.
    pub hidden: bool,
    pub origin: Option<Arc<str>>,
    /// For a group: what it holds. Its own fill, line and text are not used.
    pub group: Option<ShapeGroup>,
}

/// Objects that are moved, turned and made larger together.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct ShapeGroup {
    /// The left, top, width and height that the places of its parts are
    /// stated for: it is stretched to the size of the group.
    pub space: [Emu; 4],
    /// From the back to the front.
    pub parts: Vec<GroupPart>,
}

/// A picture, chart, shape or group in a group. It has no placement and no
/// origin of its own.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GroupPart {
    pub x: Emu,
    pub y: Emu,
    pub object: Inline,
}

impl ShapeGroup {
    /// The left, top, width and height of a part when the group is `width`
    /// by `height`, from its left top corner.
    pub fn place(&self, part: &GroupPart, width: f64, height: f64) -> [f64; 4] {
        let [x, y, w, h] = self.space.map(|v| v as f64);
        let (sx, sy) = (width / w.max(1.0), height / h.max(1.0));
        let ([pw, ph], turn) = part.object.size_and_turn();
        let (pw, ph) = (pw as f64, ph as f64);
        let (cx, cy) = (part.x as f64 + pw / 2.0, part.y as f64 + ph / 2.0);
        // One that lies on its side becomes higher when the group gets
        // wider.
        let side = (turn.rem_euclid(HALF_TURN) - HALF_TURN / 2).abs() < HALF_TURN / 4;
        let (w, h) = match side {
            true => (pw * sy, ph * sx),
            false => (pw * sx, ph * sy),
        };
        [(cx - x) * sx - w / 2.0, (cy - y) * sy - h / 2.0, w, h]
    }
}

/// 180 degrees.
const HALF_TURN: i32 = 10_800_000;

impl Shape {
    /// The containers of all text in it: its own, or those of its parts.
    pub fn boxes(&self) -> Vec<BoxId> {
        let mut out = Vec::from_iter(self.text);
        self.each_part(&mut |o| {
            if let Inline::Shape(s) = o {
                out.extend(s.text);
            }
        });
        out
    }

    /// Calls `f` for everything in a group and in the groups in it.
    pub fn each_part(&self, f: &mut dyn FnMut(&Inline)) {
        for part in self.group.iter().flat_map(|g| &g.parts) {
            f(&part.object);
            if let Inline::Shape(s) = &part.object {
                s.each_part(f);
            }
        }
    }

    /// The same, to change it.
    pub fn each_part_mut(&mut self, f: &mut dyn FnMut(&mut Inline)) {
        for part in self.group.iter_mut().flat_map(|g| &mut g.parts) {
            f(&mut part.object);
            if let Inline::Shape(s) = &mut part.object {
                s.each_part_mut(f);
            }
        }
    }

    /// The shape with this text: itself or one in it.
    pub fn with_text(&self, id: BoxId) -> Option<&Shape> {
        if self.text == Some(id) {
            return Some(self);
        }
        let parts = self.group.iter().flat_map(|g| &g.parts);
        parts
            .filter_map(|p| match &p.object {
                Inline::Shape(s) => s.with_text(id),
                _ => None,
            })
            .next()
    }
}

impl Default for Shape {
    /// Word's plain text box, 5 by 2.5 cm.
    fn default() -> Self {
        Shape {
            form: "rect".into(),
            custom: None,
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
            warp: None,
            shadow: None,
            effect: None,
            name: String::new(),
            description: String::new(),
            decorative: false,
            hidden: false,
            origin: None,
            group: None,
        }
    }
}

/// The content type of a workbook.
pub const BOOK_TYPE: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

/// Where [`Doc::media`] has the workbook with the numbers of the chart `key`,
/// if it has one that Nexis can open.
pub fn workbook_key(key: &str) -> String {
    format!("{key}#workbook")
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

    /// Width and height, and how it is turned, in 1/60000 of a degree.
    pub fn size_and_turn(&self) -> ([Emu; 2], i32) {
        match self {
            Inline::Image(i) => ([i.width, i.height], i.rotation),
            Inline::Shape(s) => ([s.width, s.height], s.rotation),
            _ => ([0; 2], 0),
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
