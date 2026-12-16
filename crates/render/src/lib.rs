//! Display list: what the engine hands to the UI shell. Plain data, no UI
//! dependency. Units are logical pixels, y grows downwards.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FontId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// 0xRRGGBBAA
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color(pub u32);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub font: FontId,
    pub id: u32,
    /// Offset from the run origin, which lies on the baseline.
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Rect {
        rect: Rect,
        color: Color,
    },
    Line {
        from: Point,
        to: Point,
        width: f32,
        color: Color,
    },
    Glyphs {
        origin: Point,
        size: f32,
        color: Color,
        glyphs: Vec<Glyph>,
    },
    /// A picture, by the key of its bytes in the document's media.
    Image {
        rect: Rect,
        media: String,
    },
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct DisplayList {
    pub items: Vec<Item>,
}

/// Glyph outline, already scaled to the requested size, y down, origin on the
/// baseline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathCmd {
    MoveTo(Point),
    LineTo(Point),
    QuadTo(Point, Point),
    CubicTo(Point, Point, Point),
    Close,
}
