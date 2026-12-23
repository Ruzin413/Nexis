//! Slide model for the PowerPoint editor.
//!
//! A [`Presentation`] holds slides in order, each with a stable [`SlideId`],
//! a layout and its shapes in drawing order (first at the back). Layouts and
//! masters are kept for inheritance and for new slides; they are not edited.
//!
//! Text in a shape is the Word model's formatted text: each paragraph is a
//! [`RichText`] with [`CharFormat`] runs, so the two editors share text
//! editing and layout. Paragraph formatting differs from Word (bullets,
//! levels, EMU indents), so it has its own type, [`SlideParaFormat`].
//! Fields such as slide numbers are [`Inline::Opaque`] objects in the text.
//!
//! As in the Word model, every property is an `Option`: `None` is "not set
//! here" and inherits, `Some(false)` turns a property off. A shape or
//! formatting read from a file keeps the markup it came from in `origin`, so
//! a writer can change only what differs.
//!
//! Lengths are EMU (914,400 per inch), angles 60,000ths of a degree.
//! Edits go through [`crate::slide_ops::SlideOp`].

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use crate::doc::{
    Align, CharFormat, Color, DocError, EffectiveChar, Emu, FontRef, Highlight, Inline, Media,
    Opaque, RichText, Theme, ThemeColor, ThemeFont, Underline, VerticalAlign, allowed_char,
};

mod anim;
mod apart;
mod clip;
mod comments;
mod compare;
mod fancy;
mod form;
mod headers;
mod look;
mod reuse;
mod sections;
mod shape_styles;
mod show;
mod table_look;

pub use anim::*;
pub use clip::*;
pub use comments::*;
pub use compare::*;
pub use fancy::*;
pub use form::*;
pub use headers::*;
pub use look::*;
pub use reuse::*;
pub use shape_styles::*;
pub use show::*;
pub use table_look::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SlideId(pub u64);

/// Unique within a presentation; operations name the slide as well.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ShapeId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LayoutId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MasterId(pub u64);

/// Where text lives: a shape's own text, or a table cell by row and column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextLoc {
    pub slide: SlideId,
    pub shape: ShapeId,
    pub cell: Option<(usize, usize)>,
}

impl TextLoc {
    pub fn shape(slide: SlideId, shape: ShapeId) -> Self {
        TextLoc {
            slide,
            shape,
            cell: None,
        }
    }

    pub fn cell(slide: SlideId, shape: ShapeId, row: usize, col: usize) -> Self {
        TextLoc {
            slide,
            shape,
            cell: Some((row, col)),
        }
    }

    pub fn at(self, para: usize, offset: usize) -> TextPos {
        TextPos {
            loc: self,
            para,
            offset,
        }
    }
}

/// A place in text: a paragraph index and a byte offset on a character
/// boundary of its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextPos {
    pub loc: TextLoc,
    pub para: usize,
    pub offset: usize,
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum SlideError {
    #[error("there is no slide {0:?}")]
    NoSlide(SlideId),
    #[error("slide {0:?} has no shape {1:?}")]
    NoShape(SlideId, ShapeId),
    #[error("there is no layout {0:?}")]
    NoLayout(LayoutId),
    #[error("there is no master {0:?}")]
    NoMaster(MasterId),
    #[error("{0:?} has no text there")]
    NoText(TextLoc),
    #[error("{0:?} has no paragraph {1}")]
    NoParagraph(TextLoc, usize),
    #[error("offset {offset} is not on a character boundary of paragraph {para} or past its end")]
    BadOffset { para: usize, offset: usize },
    #[error(transparent)]
    Text(#[from] DocError),
    #[error("text contains {0:?}, which a slide cannot hold")]
    BadChar(char),
    #[error("text holds a picture; slide text holds only fields")]
    PictureInText,
    #[error("a text body needs at least one paragraph")]
    EmptyBody,
    #[error("id {0} is already used")]
    IdInUse(u64),
    #[error("index {0} is out of range")]
    BadIndex(usize),
    #[error("section {0:?} cannot take a slide at that place")]
    BadSection(Option<usize>),
    #[error("there is no media {0:?}")]
    NoMedia(String),
    #[error("media {0:?} is still used by a picture")]
    MediaInUse(String),
    #[error("list level {0} is above 8")]
    BadLevel(u8),
    #[error("table is malformed: {0}")]
    BadTable(&'static str),
    #[error("shape {0:?} cannot be edited this way")]
    NotEditable(ShapeId),
    #[error("paragraph {0} has no following paragraph to join")]
    NothingToJoin(usize),
    #[error("size {0} x {1} is out of range")]
    BadSize(Emu, Emu),
    #[error("the fill is not complete")]
    BadFill,
    #[error("the link is empty or holds characters a file cannot")]
    BadLink,
    #[error("{0} shapes are too few")]
    TooFew(usize),
    #[error("groups are nested too deep")]
    TooDeep,
}

// ---------------------------------------------------------------------------
// Geometry, fill and outline

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SlideSize {
    pub width: Emu,
    pub height: Emu,
}

impl SlideSize {
    /// 13.333 by 7.5 inches.
    pub const WIDESCREEN: SlideSize = SlideSize {
        width: 12_192_000,
        height: 6_858_000,
    };
    /// 10 by 7.5 inches.
    pub const STANDARD: SlideSize = SlideSize {
        width: 9_144_000,
        height: 6_858_000,
    };

    /// PowerPoint's limits: 1 to 56 inches each way.
    pub fn is_valid(&self) -> bool {
        let r = 914_400..=51_206_400;
        r.contains(&self.width) && r.contains(&self.height)
    }
}

impl Default for SlideSize {
    fn default() -> Self {
        SlideSize::WIDESCREEN
    }
}

/// Position and size of a shape's box before rotation, and its rotation
/// about the box's centre.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Transform {
    pub x: Emu,
    pub y: Emu,
    pub width: Emu,
    pub height: Emu,
    /// Clockwise, in 60,000ths of a degree.
    pub rotation: i32,
    pub flip_h: bool,
    pub flip_v: bool,
}

impl Transform {
    pub fn new(x: Emu, y: Emu, width: Emu, height: Emu) -> Self {
        Transform {
            x,
            y,
            width,
            height,
            ..Transform::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Fill {
    None,
    Solid(Color),
    /// A gradient, picture, pattern or group fill, kept as its markup.
    Other(Arc<str>),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Outline {
    pub width: Option<Emu>,
    pub fill: Option<Fill>,
    /// A preset dash name such as `solid`, `dash` or `sysDot`.
    pub dash: Option<String>,
    pub ends: LineEnds,
    /// How much a line of one colour covers, 0 to [`OPAQUE`]; `None` is all.
    pub alpha: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Geometry {
    Rect,
    RoundRect,
    Ellipse,
    Line,
    /// Another preset, by its name in the file.
    Preset(String),
    /// A freeform drawn in the file; it keeps its markup.
    Custom,
}

impl Geometry {
    pub fn preset_name(&self) -> &str {
        match self {
            Geometry::Rect | Geometry::Custom => "rect",
            Geometry::RoundRect => "roundRect",
            Geometry::Ellipse => "ellipse",
            Geometry::Line => "line",
            Geometry::Preset(p) => p,
        }
    }

    pub fn from_preset(name: &str) -> Geometry {
        match name {
            "rect" => Geometry::Rect,
            "roundRect" => Geometry::RoundRect,
            "ellipse" => Geometry::Ellipse,
            "line" | "straightConnector1" => Geometry::Line,
            other => Geometry::Preset(other.to_string()),
        }
    }
}

/// A theme-style reference (`p:style`): what a shape takes from the theme
/// when its own fill, outline or font colour is not set.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct ShapeStyle {
    /// Index into the theme's fill styles; 0 is no fill.
    pub fill_ref: u32,
    pub fill_color: Option<Color>,
    /// Index into the theme's line styles; 0 is no line.
    pub line_ref: u32,
    pub line_color: Option<Color>,
    /// Index into the theme's effects; 0 is none.
    pub effect_ref: u32,
    pub effect_color: Option<Color>,
    /// `Some(true)` for the heading font, `Some(false)` for the body font.
    pub font_major: Option<bool>,
    pub font_color: Option<Color>,
}

// ---------------------------------------------------------------------------
// Text

/// Paragraph spacing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Spacing {
    /// 1000ths of a percent of a line: 100000 is single.
    Percent(i32),
    /// Hundredths of a point.
    Points(i32),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Bullet {
    /// Explicitly no bullet.
    None,
    Char(String),
    /// A numbering scheme such as `arabicPeriod`, and its first number.
    AutoNumber {
        scheme: String,
        start: u32,
    },
    /// A picture bullet, kept as its markup.
    Other(Arc<str>),
}

/// The font bullets and numbers are in.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum BulletFont {
    /// That of the text.
    OfText,
    Named(FontRef),
}

/// The colour of bullets and numbers.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum BulletColor {
    /// That of the text.
    OfText,
    Of(Color),
}

/// Paragraph formatting of slide text. See the module notes.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct SlideParaFormat {
    pub align: Option<Align>,
    /// Outline level, 0 to 8.
    pub level: Option<u8>,
    /// Left margin of the text.
    pub margin_left: Option<Emu>,
    /// First-line indent, from the margin; negative for a hanging bullet.
    pub indent: Option<Emu>,
    pub space_before: Option<Spacing>,
    pub space_after: Option<Spacing>,
    pub line_spacing: Option<Spacing>,
    pub bullet: Option<Bullet>,
    pub bullet_font: Option<BulletFont>,
    pub bullet_color: Option<BulletColor>,
    /// The markup this formatting was read from.
    pub origin: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SlideParaProp {
    Align(Option<Align>),
    Level(Option<u8>),
    MarginLeft(Option<Emu>),
    Indent(Option<Emu>),
    SpaceBefore(Option<Spacing>),
    SpaceAfter(Option<Spacing>),
    LineSpacing(Option<Spacing>),
    Bullet(Option<Bullet>),
}

impl SlideParaFormat {
    pub fn apply(&mut self, prop: &SlideParaProp) {
        use SlideParaProp as P;
        match prop.clone() {
            P::Align(v) => self.align = v,
            P::Level(v) => self.level = v,
            P::MarginLeft(v) => self.margin_left = v,
            P::Indent(v) => self.indent = v,
            P::SpaceBefore(v) => self.space_before = v,
            P::SpaceAfter(v) => self.space_after = v,
            P::LineSpacing(v) => self.line_spacing = v,
            P::Bullet(v) => {
                // A font of signs is for the bullet that was there.
                let sign = matches!(v, Some(Bullet::Char(_) | Bullet::AutoNumber { .. }));
                self.bullet_font = sign.then_some(BulletFont::OfText);
                self.bullet = v;
            }
        }
    }

    /// `self` with every property `over` sets taken from `over`; the origin
    /// stays `self`'s.
    pub fn overlay(&self, over: &SlideParaFormat) -> SlideParaFormat {
        fn pick<T: Clone>(a: &Option<T>, b: &Option<T>) -> Option<T> {
            b.clone().or_else(|| a.clone())
        }
        SlideParaFormat {
            align: pick(&self.align, &over.align),
            level: pick(&self.level, &over.level),
            margin_left: pick(&self.margin_left, &over.margin_left),
            indent: pick(&self.indent, &over.indent),
            space_before: pick(&self.space_before, &over.space_before),
            space_after: pick(&self.space_after, &over.space_after),
            line_spacing: pick(&self.line_spacing, &over.line_spacing),
            bullet: pick(&self.bullet, &over.bullet),
            bullet_font: pick(&self.bullet_font, &over.bullet_font),
            bullet_color: pick(&self.bullet_color, &over.bullet_color),
            origin: self.origin.clone(),
        }
    }
}

/// One paragraph of slide text.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct SlidePara {
    pub text: RichText,
    pub format: SlideParaFormat,
    /// Formatting of the paragraph mark, which sizes an empty paragraph.
    pub end: CharFormat,
}

impl SlidePara {
    pub fn new(text: &str) -> Self {
        SlidePara {
            text: RichText::plain(text, CharFormat::default()),
            ..SlidePara::default()
        }
    }
}

/// Default formatting for one outline level.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct LevelStyle {
    pub para: SlideParaFormat,
    pub chars: CharFormat,
}

/// Formatting by outline level (`a:lstStyle`, the master's text styles).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct ListStyle {
    pub levels: Box<[Option<LevelStyle>; 9]>,
}

impl ListStyle {
    pub fn level(&self, level: u8) -> Option<&LevelStyle> {
        self.levels.get(usize::from(level))?.as_ref()
    }

    pub fn is_empty(&self) -> bool {
        self.levels.iter().all(Option::is_none)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextAnchor {
    Top,
    Middle,
    Bottom,
    Justified,
    Distributed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Autofit {
    /// Text may overflow.
    None,
    /// Text shrinks: font scale and line spacing reduction in 1000ths of a
    /// percent, as last computed.
    Shrink {
        font_scale: Option<u32>,
        line_reduction: Option<u32>,
    },
    /// The shape grows to fit its text.
    Resize,
}

/// Text box properties (`a:bodyPr`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct BodyProps {
    pub anchor: Option<TextAnchor>,
    pub inset_left: Option<Emu>,
    pub inset_top: Option<Emu>,
    pub inset_right: Option<Emu>,
    pub inset_bottom: Option<Emu>,
    /// Whether lines wrap at the shape's width.
    pub wrap: Option<bool>,
    pub autofit: Option<Autofit>,
    /// Text rotation in 60,000ths of a degree.
    pub rotation: Option<i32>,
    /// Vertical text, such as `vert` or `eaVert`.
    pub vertical: Option<String>,
    pub warp: Option<Warp>,
    /// Columns side by side that the text runs through.
    pub columns: Option<u32>,
    pub column_gap: Option<Emu>,
}

impl BodyProps {
    pub fn overlay(&self, over: &BodyProps) -> BodyProps {
        fn pick<T: Clone>(a: &Option<T>, b: &Option<T>) -> Option<T> {
            b.clone().or_else(|| a.clone())
        }
        BodyProps {
            anchor: pick(&self.anchor, &over.anchor),
            inset_left: pick(&self.inset_left, &over.inset_left),
            inset_top: pick(&self.inset_top, &over.inset_top),
            inset_right: pick(&self.inset_right, &over.inset_right),
            inset_bottom: pick(&self.inset_bottom, &over.inset_bottom),
            wrap: pick(&self.wrap, &over.wrap),
            autofit: pick(&self.autofit, &over.autofit),
            rotation: pick(&self.rotation, &over.rotation),
            vertical: pick(&self.vertical, &over.vertical),
            warp: pick(&self.warp, &over.warp),
            columns: pick(&self.columns, &over.columns),
            column_gap: pick(&self.column_gap, &over.column_gap),
        }
    }
}

/// The text of a shape or table cell. It always has a paragraph.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TextBody {
    pub props: BodyProps,
    pub list_style: ListStyle,
    pub paragraphs: Vec<SlidePara>,
}

impl Default for TextBody {
    fn default() -> Self {
        TextBody {
            props: BodyProps::default(),
            list_style: ListStyle::default(),
            paragraphs: vec![SlidePara::default()],
        }
    }
}

impl TextBody {
    /// One paragraph per line of `text`, unformatted.
    pub fn plain(text: &str) -> Self {
        TextBody {
            paragraphs: text.split('\n').map(SlidePara::new).collect(),
            ..TextBody::default()
        }
    }

    /// The paragraphs' text joined with newlines.
    pub fn to_plain(&self) -> String {
        let texts: Vec<&str> = self
            .paragraphs
            .iter()
            .map(|p| p.text.text.as_str())
            .collect();
        texts.join("\n")
    }

    /// Checks every paragraph.
    pub fn check(&self) -> Result<(), SlideError> {
        if self.paragraphs.is_empty() {
            return Err(SlideError::EmptyBody);
        }
        for p in &self.paragraphs {
            check_para(p)?;
        }
        for l in self.list_style.levels.iter().flatten() {
            check_level(l.para.level)?;
        }
        Ok(())
    }
}

/// Whether slide text may hold `c`: as in Word, but no page breaks.
pub fn slide_char(c: char) -> bool {
    allowed_char(c) && (c == crate::doc::LINE_BREAK || !crate::doc::is_break(c))
}

pub(crate) fn check_para(p: &SlidePara) -> Result<(), SlideError> {
    p.text.check()?;
    if let Some(c) = p.text.text.chars().find(|c| !slide_char(*c)) {
        return Err(SlideError::BadChar(c));
    }
    if p.text.objects.iter().any(|o| matches!(o, Inline::Image(_))) {
        return Err(SlideError::PictureInText);
    }
    check_level(p.format.level)
}

pub(crate) fn check_level(level: Option<u8>) -> Result<(), SlideError> {
    match level {
        Some(l) if l > 8 => Err(SlideError::BadLevel(l)),
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// Shapes

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PlaceholderKind {
    Title,
    CenteredTitle,
    Subtitle,
    Body,
    /// Content of any kind; the default when a file gives no type.
    Object,
    Chart,
    Table,
    ClipArt,
    Diagram,
    Media,
    Picture,
    Date,
    Footer,
    SlideNumber,
    Header,
    SlideImage,
    Other(String),
}

impl PlaceholderKind {
    pub fn from_name(name: &str) -> Self {
        use PlaceholderKind::*;
        match name {
            "title" => Title,
            "ctrTitle" => CenteredTitle,
            "subTitle" => Subtitle,
            "body" => Body,
            "obj" => Object,
            "chart" => Chart,
            "tbl" => Table,
            "clipArt" => ClipArt,
            "dgm" => Diagram,
            "media" => Media,
            "pic" => Picture,
            "dt" => Date,
            "ftr" => Footer,
            "sldNum" => SlideNumber,
            "hdr" => Header,
            "sldImg" => SlideImage,
            other => Other(other.to_string()),
        }
    }

    pub fn name(&self) -> &str {
        use PlaceholderKind::*;
        match self {
            Title => "title",
            CenteredTitle => "ctrTitle",
            Subtitle => "subTitle",
            Body => "body",
            Object => "obj",
            Chart => "chart",
            Table => "tbl",
            ClipArt => "clipArt",
            Diagram => "dgm",
            Media => "media",
            Picture => "pic",
            Date => "dt",
            Footer => "ftr",
            SlideNumber => "sldNum",
            Header => "hdr",
            SlideImage => "sldImg",
            Other(s) => s,
        }
    }

    /// The kind a master uses for this one: titles are titles, content of
    /// any kind is body text.
    pub fn master_kind(&self) -> PlaceholderKind {
        use PlaceholderKind::*;
        match self {
            Title | CenteredTitle => Title,
            Subtitle | Body | Object | Chart | Table | ClipArt | Diagram | Media | Picture => Body,
            other => other.clone(),
        }
    }

    /// Which of the master's text styles applies.
    pub fn text_class(&self) -> TextClass {
        match self.master_kind() {
            PlaceholderKind::Title => TextClass::Title,
            PlaceholderKind::Body => TextClass::Body,
            _ => TextClass::Other,
        }
    }

    /// Date, footer and slide number, which new slides do not copy.
    pub fn is_footer(&self) -> bool {
        use PlaceholderKind::*;
        matches!(self, Date | Footer | SlideNumber | Header)
    }
}

/// The master text style a shape's text starts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextClass {
    Title,
    Body,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Placeholder {
    pub kind: PlaceholderKind,
    /// Matches the layout's placeholder with the same index.
    pub index: u32,
}

/// Cropping of a picture, in 1000ths of a percent of each side; negative
/// values add space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Crop {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Picture {
    /// Key into [`Presentation::media`].
    pub media: String,
    pub crop: Crop,
    /// A video or a sound, whose first picture this is.
    pub clip: Option<Arc<Clip>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SlideCell {
    pub text: TextBody,
    /// Columns this cell covers, at least 1.
    pub grid_span: u32,
    /// Rows this cell covers, at least 1.
    pub row_span: u32,
    /// Covered by the cell to the left.
    pub h_merge: bool,
    /// Covered by the cell above.
    pub v_merge: bool,
    pub fill: Option<Fill>,
    pub lines: CellLines,
    /// The markup of the cell's properties that this was read from. Its
    /// margins, anchor and direction are in the text's.
    pub origin: Option<Arc<str>>,
}

/// The lines around a table cell that it has itself; the others are the
/// table style's.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct CellLines {
    pub left: Option<Outline>,
    pub right: Option<Outline>,
    pub top: Option<Outline>,
    pub bottom: Option<Outline>,
}

impl SlideCell {
    pub fn new(text: &str) -> Self {
        SlideCell {
            text: TextBody::plain(text),
            grid_span: 1,
            row_span: 1,
            h_merge: false,
            v_merge: false,
            fill: None,
            lines: CellLines::default(),
            origin: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SlideRow {
    pub height: Emu,
    pub cells: Vec<SlideCell>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct SlideTable {
    pub columns: Vec<Emu>,
    pub rows: Vec<SlideRow>,
    /// The table style's id (a GUID).
    pub style: Option<String>,
    /// Header row, banded rows and other style options as named in the file
    /// (`firstRow`, `bandRow`, ...), when on.
    pub options: Vec<String>,
}

impl SlideTable {
    /// Every row as wide as the grid, spans at least 1.
    pub fn check(&self) -> Result<(), SlideError> {
        if self.columns.is_empty() || self.rows.is_empty() {
            return Err(SlideError::BadTable("a table needs a row and a column"));
        }
        for r in &self.rows {
            if r.cells.len() != self.columns.len() {
                return Err(SlideError::BadTable("a row has the wrong number of cells"));
            }
            for c in &r.cells {
                if c.grid_span == 0 || c.row_span == 0 {
                    return Err(SlideError::BadTable("a span is zero"));
                }
                c.text.check()?;
            }
        }
        Ok(())
    }

    pub fn cell(&self, row: usize, col: usize) -> Option<&SlideCell> {
        self.rows.get(row)?.cells.get(col)
    }
}

/// An ordinary shape (`p:sp` or a connector): rectangles, ellipses, lines,
/// text boxes and placeholders.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AutoShape {
    pub geometry: Geometry,
    pub text: Option<TextBody>,
    pub text_box: bool,
    /// A connector line (`p:cxnSp`).
    pub connector: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ShapeKind {
    Auto(AutoShape),
    Picture(Picture),
    Table(SlideTable),
    /// A chart, diagram, video, group or anything else the model does not
    /// know: it keeps its place and can be moved, resized or deleted, but
    /// not edited.
    Opaque(Opaque),
}

/// A chart as the file has it: the bytes of its XML part.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ChartPart(pub Arc<[u8]>);

impl std::fmt::Debug for ChartPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ChartPart({} bytes)", self.0.len())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Shape {
    pub id: ShapeId,
    pub name: String,
    /// Alternative text.
    pub description: String,
    /// Kept in the file and not drawn.
    pub hidden: bool,
    /// `None` inherits the position of the layout's placeholder.
    pub transform: Option<Transform>,
    pub placeholder: Option<Placeholder>,
    pub fill: Option<Fill>,
    /// What `fill` holds when it is a gradient or a picture.
    pub fill_detail: Option<FillDetail>,
    /// What the geometry needs besides the name of its preset.
    pub form: Form,
    pub outline: Option<Outline>,
    pub shadow: Option<ShadowSetting>,
    pub style: Option<ShapeStyle>,
    /// What a click on the shape does in the slide show.
    pub link: Option<ShapeLink>,
    pub kind: ShapeKind,
    /// The shapes of a group, whose kind is opaque.
    pub group: Option<Box<Group>>,
    /// The chart shown, for a shape whose kind is an opaque chart.
    pub chart: Option<ChartPart>,
    /// The workbook the chart's numbers are in, as an .xlsx file.
    pub chart_data: Option<ChartPart>,
    /// The markup this shape was read from, in the source format.
    pub origin: Option<Arc<str>>,
}

impl Shape {
    /// A shape with nothing set.
    pub fn new(id: ShapeId, name: &str, kind: ShapeKind) -> Self {
        Shape {
            id,
            name: name.into(),
            description: String::new(),
            hidden: false,
            transform: None,
            placeholder: None,
            fill: None,
            fill_detail: None,
            form: Form::default(),
            outline: None,
            shadow: None,
            style: None,
            link: None,
            kind,
            group: None,
            chart: None,
            chart_data: None,
            origin: None,
        }
    }

    /// A text box at `t` holding `text`, one paragraph per line.
    pub fn text_box(id: ShapeId, t: Transform, text: &str) -> Self {
        let mut s = Shape::new(
            id,
            "TextBox",
            ShapeKind::Auto(AutoShape {
                geometry: Geometry::Rect,
                text: Some(TextBody {
                    props: BodyProps {
                        wrap: Some(true),
                        autofit: Some(Autofit::Resize),
                        ..BodyProps::default()
                    },
                    ..TextBody::plain(text)
                }),
                text_box: true,
                connector: false,
            }),
        );
        s.transform = Some(t);
        s
    }

    /// A preset shape at `t` with no text.
    pub fn geometry(id: ShapeId, t: Transform, geometry: Geometry) -> Self {
        let connector = geometry == Geometry::Line;
        let mut s = Shape::new(
            id,
            if connector { "Line" } else { "Shape" },
            ShapeKind::Auto(AutoShape {
                geometry,
                text: None,
                text_box: false,
                connector,
            }),
        );
        s.transform = Some(t);
        s
    }

    /// The text of the shape itself, if it has any.
    pub fn text(&self) -> Option<&TextBody> {
        match &self.kind {
            ShapeKind::Auto(a) => a.text.as_ref(),
            _ => None,
        }
    }

    pub fn table(&self) -> Option<&SlideTable> {
        match &self.kind {
            ShapeKind::Table(t) => Some(t),
            _ => None,
        }
    }

    pub fn is_opaque(&self) -> bool {
        matches!(self.kind, ShapeKind::Opaque(_))
    }

    /// Checks the shape on its own.
    pub fn check(&self) -> Result<(), SlideError> {
        if self.depth() > MAX_GROUP_DEPTH {
            return Err(SlideError::TooDeep);
        }
        if let Some(d) = &self.fill_detail {
            d.check()?;
        }
        if let Some(l) = &self.link {
            l.check()?;
        }
        for s in self.group.iter().flat_map(|g| &g.shapes) {
            s.check()?;
        }
        match &self.kind {
            ShapeKind::Auto(a) => {
                if let Some(t) = &a.text {
                    t.check()?;
                }
            }
            ShapeKind::Table(t) => t.check()?,
            ShapeKind::Picture(_) | ShapeKind::Opaque(_) => {}
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Slides, layouts, masters

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Background {
    /// Not set here: from the layout, then the master.
    Inherit,
    Solid(Color),
    /// A gradient, picture or theme reference, kept as its markup.
    Other(Arc<str>),
}

/// How the text and background colour names map to theme colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ColorMap {
    pub background1: ThemeColor,
    pub text1: ThemeColor,
    pub background2: ThemeColor,
    pub text2: ThemeColor,
}

impl Default for ColorMap {
    fn default() -> Self {
        ColorMap {
            background1: ThemeColor::Light1,
            text1: ThemeColor::Dark1,
            background2: ThemeColor::Light2,
            text2: ThemeColor::Dark2,
        }
    }
}

impl ColorMap {
    /// The theme slot a colour name stands for.
    pub fn map(&self, c: ThemeColor) -> ThemeColor {
        match c {
            ThemeColor::Background1 => self.background1,
            ThemeColor::Text1 => self.text1,
            ThemeColor::Background2 => self.background2,
            ThemeColor::Text2 => self.text2,
            other => other,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Slide {
    pub layout: LayoutId,
    pub background: Background,
    /// What `background` holds when it is a gradient or a picture.
    pub background_detail: Option<FillDetail>,
    /// In drawing order: the first is at the back.
    pub shapes: Vec<Shape>,
    pub hidden: bool,
    /// Speaker notes as plain text, one paragraph per line; `None` when the
    /// slide has no notes page.
    pub notes: Option<String>,
    /// `None` when the file sets none: no effect, on a click.
    pub transition: Option<Transition>,
    /// Effects in the order they play.
    pub animations: Vec<Animation>,
    /// Review comments, the oldest first.
    pub comments: Vec<Comment>,
    pub color_map: Option<ColorMap>,
    /// The part this slide was read from, or the slide it copies.
    pub source: Option<Arc<str>>,
}

impl Slide {
    pub fn new(layout: LayoutId) -> Self {
        Slide {
            layout,
            background: Background::Inherit,
            background_detail: None,
            shapes: Vec::new(),
            hidden: false,
            notes: None,
            transition: None,
            animations: Vec::new(),
            comments: Vec::new(),
            color_map: None,
            source: None,
        }
    }

    pub fn shape(&self, id: ShapeId) -> Option<&Shape> {
        self.shapes.iter().find(|s| s.id == id)
    }

    pub fn shape_index(&self, id: ShapeId) -> Option<usize> {
        self.shapes.iter().position(|s| s.id == id)
    }

    /// The title placeholder's text, for the slide list and the outline.
    pub fn title(&self) -> Option<String> {
        self.shapes
            .iter()
            .find(|s| {
                s.placeholder
                    .as_ref()
                    .is_some_and(|p| p.kind.master_kind() == PlaceholderKind::Title)
            })
            .and_then(Shape::text)
            .map(TextBody::to_plain)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Layout {
    pub name: String,
    /// The layout type as named in the file, such as `title` or `twoObj`.
    pub kind: Option<String>,
    pub master: MasterId,
    pub background: Background,
    pub shapes: Vec<Shape>,
    /// Whether the master's own pictures and shapes show on its slides.
    pub show_master_shapes: bool,
    pub color_map: Option<ColorMap>,
    pub source: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Master {
    pub name: String,
    pub background: Background,
    pub background_detail: Option<FillDetail>,
    pub shapes: Vec<Shape>,
    pub title_style: ListStyle,
    pub body_style: ListStyle,
    pub other_style: ListStyle,
    pub color_map: ColorMap,
    pub theme: Theme,
    /// Its layouts, in the order the file lists them.
    pub layouts: Vec<LayoutId>,
    pub source: Option<Arc<str>>,
}

impl Master {
    pub fn new(theme: Theme) -> Self {
        Master {
            name: String::new(),
            background: Background::Inherit,
            background_detail: None,
            shapes: Vec::new(),
            title_style: ListStyle::default(),
            body_style: ListStyle::default(),
            other_style: ListStyle::default(),
            color_map: ColorMap::default(),
            theme,
            layouts: Vec::new(),
            source: None,
        }
    }

    fn text_style(&self, class: TextClass) -> &ListStyle {
        match class {
            TextClass::Title => &self.title_style,
            TextClass::Body => &self.body_style,
            TextClass::Other => &self.other_style,
        }
    }
}

/// A named run of consecutive slides.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Section {
    pub name: String,
    /// The section's id in the file (a GUID).
    pub id: String,
    len: usize,
}

impl Section {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

// ---------------------------------------------------------------------------
// The presentation

#[derive(Clone, Debug, Default)]
pub struct Presentation {
    pub size: SlideSize,
    pub(crate) order: Vec<SlideId>,
    pub(crate) slides: HashMap<SlideId, Slide>,
    /// Empty, or covering every slide in order.
    pub(crate) sections: Vec<Section>,
    pub masters: BTreeMap<MasterId, Master>,
    pub layouts: BTreeMap<LayoutId, Layout>,
    /// The gradients and pictures of layout backgrounds.
    pub layout_backgrounds: BTreeMap<LayoutId, FillDetail>,
    /// The presentation's default text style.
    pub default_text: ListStyle,
    /// Picture bytes by key.
    pub media: BTreeMap<String, Media>,
    /// The table styles the file brings with it, by their ids.
    pub table_styles: BTreeMap<String, Arc<TableStyle>>,
    /// Title slides show no date, footer and number.
    pub no_title_footers: bool,
    /// How the slides are shown.
    pub show: ShowSettings,
    /// The changes of [`Presentation::size`] since the file was read, which
    /// its layouts and masters have to follow.
    pub rescales: Vec<crate::slide_ops::Rescale>,
    pub(crate) next_id: u64,
    pub(crate) pages_revision: u64,
}

/// Equal content; which ids are free next does not count.
impl PartialEq for Presentation {
    fn eq(&self, other: &Self) -> bool {
        self.size == other.size
            && self.order == other.order
            && self.slides == other.slides
            && self.sections == other.sections
            && self.masters == other.masters
            && self.layouts == other.layouts
            && self.layout_backgrounds == other.layout_backgrounds
            && self.default_text == other.default_text
            && self.media == other.media
            && self.no_title_footers == other.no_title_footers
            && self.show == other.show
    }
}

impl Presentation {
    pub fn new(size: SlideSize) -> Self {
        Presentation {
            size,
            ..Presentation::default()
        }
    }

    fn next(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Makes sure ids up to `id` are never handed out.
    pub(crate) fn reserve(&mut self, id: u64) {
        self.next_id = self.next_id.max(id);
    }

    /// Lets every id handed out from now on be above `id`.
    pub fn keep_ids_below(&mut self, id: u64) {
        self.reserve(id);
    }

    pub(crate) fn reserve_shape(&mut self, shape: &Shape) {
        shape.visit(&mut |s| self.next_id = self.next_id.max(s.id.0));
    }

    /// An id no slide, shape, layout or master has used.
    pub fn new_slide_id(&mut self) -> SlideId {
        SlideId(self.next())
    }

    pub fn new_shape_id(&mut self) -> ShapeId {
        ShapeId(self.next())
    }

    pub fn add_master(&mut self, master: Master) -> MasterId {
        let id = MasterId(self.next());
        self.masters.insert(id, master);
        id
    }

    /// Adds a layout and lists it in its master.
    pub fn add_layout(&mut self, layout: Layout) -> Result<LayoutId, SlideError> {
        let master = layout.master;
        if !self.masters.contains_key(&master) {
            return Err(SlideError::NoMaster(master));
        }
        let id = LayoutId(self.next());
        self.layouts.insert(id, layout);
        self.masters
            .get_mut(&master)
            .expect("checked above")
            .layouts
            .push(id);
        Ok(id)
    }

    /// Adds a slide at the end, in the last section. Its shapes' ids must
    /// be unused.
    pub fn push_slide(&mut self, slide: Slide) -> Result<SlideId, SlideError> {
        let id = self.new_slide_id();
        self.push_slide_as(id, slide)?;
        Ok(id)
    }

    /// Like [`Presentation::push_slide`], with an id from
    /// [`Presentation::new_slide_id`] that links can already name.
    pub fn push_slide_as(&mut self, id: SlideId, slide: Slide) -> Result<(), SlideError> {
        let index = self.order.len();
        let section = self.sections.len().checked_sub(1);
        self.insert_slide(index, section, id, slide)
    }

    /// Divides the slides into named sections, given as (name, id, number
    /// of slides); the counts must add up to the number of slides.
    pub fn set_sections(&mut self, sections: Vec<(String, String, usize)>) -> bool {
        if !sections.is_empty() && sections.iter().map(|s| s.2).sum::<usize>() != self.order.len() {
            return false;
        }
        self.sections = sections
            .into_iter()
            .map(|(name, id, len)| Section { name, id, len })
            .collect();
        true
    }

    /// The sections in order with the index range of their slides.
    pub fn sections(&self) -> Vec<(&Section, std::ops::Range<usize>)> {
        let mut at = 0;
        self.sections
            .iter()
            .map(|s| {
                let r = at..at + s.len;
                at += s.len;
                (s, r)
            })
            .collect()
    }

    /// The section holding the slide at `index`.
    pub fn section_of(&self, index: usize) -> Option<usize> {
        let mut at = 0;
        for (i, s) in self.sections.iter().enumerate() {
            at += s.len;
            if index < at {
                return Some(i);
            }
        }
        None
    }

    /// The slides in order.
    pub fn slide_ids(&self) -> &[SlideId] {
        &self.order
    }

    pub fn slide(&self, id: SlideId) -> Option<&Slide> {
        self.slides.get(&id)
    }

    pub fn slide_index(&self, id: SlideId) -> Option<usize> {
        self.order.iter().position(|s| *s == id)
    }

    /// A shape, also one inside a group.
    pub fn shape(&self, slide: SlideId, shape: ShapeId) -> Option<&Shape> {
        self.slide(slide)?.find_shape(shape)
    }

    /// The text at a location.
    pub fn text(&self, loc: TextLoc) -> Option<&TextBody> {
        let shape = self.shape(loc.slide, loc.shape)?;
        match loc.cell {
            None => shape.text(),
            Some((r, c)) => Some(&shape.table()?.cell(r, c)?.text),
        }
    }

    pub fn paragraph(&self, loc: TextLoc, para: usize) -> Option<&SlidePara> {
        self.text(loc)?.paragraphs.get(para)
    }

    pub(crate) fn slide_mut(&mut self, id: SlideId) -> Result<&mut Slide, SlideError> {
        self.slides.get_mut(&id).ok_or(SlideError::NoSlide(id))
    }

    /// Checks a slide on its own: layout, media, unique shape ids.
    pub(crate) fn check_slide(&self, slide: &Slide) -> Result<(), SlideError> {
        if !self.layouts.contains_key(&slide.layout) {
            return Err(SlideError::NoLayout(slide.layout));
        }
        let mut seen = HashSet::new();
        for s in &slide.shapes {
            if !seen.insert(s.id) {
                return Err(SlideError::IdInUse(s.id.0));
            }
            self.check_shape(s)?;
        }
        if let Some(d) = &slide.background_detail {
            self.check_detail(d)?;
        }
        Ok(())
    }

    /// Checks a gradient or picture fill and that its media exists.
    pub(crate) fn check_detail(&self, detail: &FillDetail) -> Result<(), SlideError> {
        detail.check()?;
        match detail.media() {
            Some(m) if !self.media.contains_key(m) => Err(SlideError::NoMedia(m.into())),
            _ => Ok(()),
        }
    }

    pub(crate) fn check_shape(&self, shape: &Shape) -> Result<(), SlideError> {
        shape.check()?;
        match shape
            .media()
            .into_iter()
            .find(|m| !self.media.contains_key(*m))
        {
            Some(m) => Err(SlideError::NoMedia(m.into())),
            None => Ok(()),
        }
    }

    /// Inserts a slide; also the work of the insert operation.
    pub(crate) fn insert_slide(
        &mut self,
        index: usize,
        section: Option<usize>,
        id: SlideId,
        slide: Slide,
    ) -> Result<(), SlideError> {
        if self.slides.contains_key(&id) {
            return Err(SlideError::IdInUse(id.0));
        }
        if index > self.order.len() {
            return Err(SlideError::BadIndex(index));
        }
        self.check_section(index, section)?;
        self.check_slide(&slide)?;
        self.reserve(id.0);
        for s in &slide.shapes {
            self.reserve_shape(s);
        }
        self.order.insert(index, id);
        self.slides.insert(id, slide);
        if let Some(s) = section {
            self.sections[s].len += 1;
        }
        Ok(())
    }

    /// Whether a slide inserted at `index` may join `section`.
    fn check_section(&self, index: usize, section: Option<usize>) -> Result<(), SlideError> {
        let ok = match section {
            None => self.sections.is_empty(),
            Some(s) => self
                .sections()
                .get(s)
                .is_some_and(|(_, r)| r.contains(&index) || r.end == index),
        };
        if ok {
            Ok(())
        } else {
            Err(SlideError::BadSection(section))
        }
    }

    /// The section a slide inserted at `index` joins: that of the slide
    /// before it, or the first.
    pub fn section_for_insert(&self, index: usize) -> Option<usize> {
        if self.sections.is_empty() {
            return None;
        }
        match index.checked_sub(1) {
            Some(prev) => self.section_of(prev).or(Some(self.sections.len() - 1)),
            None => Some(0),
        }
    }

    /// Removes a slide; returns it with its index and section.
    pub(crate) fn remove_slide(
        &mut self,
        id: SlideId,
    ) -> Result<(usize, Option<usize>, Slide), SlideError> {
        let index = self.slide_index(id).ok_or(SlideError::NoSlide(id))?;
        let section = self.section_of(index);
        self.order.remove(index);
        let slide = self.slides.remove(&id).expect("listed slides exist");
        if let Some(s) = section {
            self.sections[s].len -= 1;
        }
        Ok((index, section, slide))
    }

    // -----------------------------------------------------------------------
    // Inheritance

    fn master_of(&self, layout: LayoutId) -> Option<&Master> {
        self.masters.get(&self.layouts.get(&layout)?.master)
    }

    /// The layout's placeholder a slide placeholder takes after: the one
    /// with the same index, else the one of the same kind.
    pub fn layout_placeholder(&self, layout: LayoutId, ph: &Placeholder) -> Option<&Shape> {
        let shapes = &self.layouts.get(&layout)?.shapes;
        let of_kind = |s: &&Shape| s.placeholder.as_ref().is_some_and(|p| p.kind == ph.kind);
        shapes
            .iter()
            .find(|s| {
                s.placeholder
                    .as_ref()
                    .is_some_and(|p| p.index == ph.index && (ph.index != 0 || p.kind == ph.kind))
            })
            .or_else(|| shapes.iter().find(of_kind))
            .or_else(|| {
                let kind = ph.kind.master_kind();
                shapes.iter().find(|s| {
                    s.placeholder
                        .as_ref()
                        .is_some_and(|p| p.kind.master_kind() == kind)
                })
            })
    }

    /// The master's placeholder of the same kind.
    pub fn master_placeholder<'a>(
        &self,
        master: &'a Master,
        ph: &Placeholder,
    ) -> Option<&'a Shape> {
        let kind = ph.kind.master_kind();
        master.shapes.iter().find(|s| {
            s.placeholder
                .as_ref()
                .is_some_and(|p| p.kind.master_kind() == kind)
        })
    }

    /// The shapes a slide's shape inherits from, nearest first: the layout's
    /// placeholder, then the master's.
    pub fn inherited(&self, slide: SlideId, shape: ShapeId) -> Vec<&Shape> {
        let Some(s) = self.slide(slide) else {
            return Vec::new();
        };
        let Some(ph) = s.find_shape(shape).and_then(|x| x.placeholder.as_ref()) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let layout = self.layout_placeholder(s.layout, ph);
        out.extend(layout);
        // The master placeholder follows the layout's own kind.
        let ph = layout.and_then(|l| l.placeholder.as_ref()).unwrap_or(ph);
        if let Some(m) = self.master_of(s.layout) {
            out.extend(self.master_placeholder(m, ph));
        }
        out
    }

    /// Where a shape is: its own transform, else its placeholder's on the
    /// layout, else on the master.
    pub fn shape_transform(&self, slide: SlideId, shape: ShapeId) -> Option<Transform> {
        let s = self.shape(slide, shape)?;
        s.transform.or_else(|| {
            self.inherited(slide, shape)
                .into_iter()
                .find_map(|x| x.transform)
        })
    }

    /// The theme and colour map that apply on a slide.
    pub fn colors(&self, slide: SlideId) -> Option<(&Theme, ColorMap)> {
        let s = self.slide(slide)?;
        let layout = self.layouts.get(&s.layout)?;
        let master = self.masters.get(&layout.master)?;
        let map = s.color_map.or(layout.color_map).unwrap_or(master.color_map);
        Some((&master.theme, map))
    }

    /// 0xRRGGBB of a colour on a slide.
    pub fn rgb(&self, slide: SlideId, c: &Color) -> u32 {
        match self.colors(slide) {
            Some((theme, map)) => resolve_rgb(theme, map, c),
            None => resolve_rgb(&Theme::default(), ColorMap::default(), c),
        }
    }

    /// The background that shows: the slide's, else the layout's, else the
    /// master's.
    pub fn background(&self, slide: SlideId) -> Background {
        let Some(s) = self.slide(slide) else {
            return Background::Inherit;
        };
        let layout = self.layouts.get(&s.layout);
        let master = layout.and_then(|l| self.masters.get(&l.master));
        [
            Some(&s.background),
            layout.map(|l| &l.background),
            master.map(|m| &m.background),
        ]
        .into_iter()
        .flatten()
        .find(|b| **b != Background::Inherit)
        .cloned()
        .unwrap_or(Background::Inherit)
    }

    /// The fill that shows: the shape's, its placeholder's, then its theme
    /// style's (as a solid colour).
    pub fn shape_fill(&self, slide: SlideId, shape: ShapeId) -> Paint {
        let Some(s) = self.shape(slide, shape) else {
            return Paint::None;
        };
        let own = std::iter::once(s).chain(self.inherited(slide, shape));
        for x in own {
            if let Some(f) = &x.fill {
                return self.paint(slide, f);
            }
        }
        match &s.style {
            Some(st) if st.fill_ref > 0 => match &st.fill_color {
                Some(c) => Paint::Solid(
                    self.style_fill(slide, s)
                        .unwrap_or_else(|| self.rgb(slide, c)),
                ),
                None => Paint::Other,
            },
            _ => Paint::None,
        }
    }

    /// The outline that shows, and its width.
    pub fn shape_outline(&self, slide: SlideId, shape: ShapeId) -> (Paint, Emu) {
        let Some(s) = self.shape(slide, shape) else {
            return (Paint::None, 0);
        };
        let chain: Vec<&Shape> = std::iter::once(s)
            .chain(self.inherited(slide, shape))
            .collect();
        let width = chain
            .iter()
            .find_map(|x| x.outline.as_ref()?.width)
            .or_else(|| {
                let i = s.style.as_ref()?.line_ref.checked_sub(1)? as usize;
                self.colors(slide)?.0.effects.lines.get(i).copied()
            })
            .unwrap_or(9_525);
        let fill = chain.iter().find_map(|x| x.outline.as_ref()?.fill.as_ref());
        let paint = match fill {
            Some(f) => self.paint(slide, f),
            None => match &s.style {
                Some(st) if st.line_ref > 0 => match &st.line_color {
                    Some(c) => Paint::Solid(self.rgb(slide, c)),
                    None => Paint::Other,
                },
                _ => Paint::None,
            },
        };
        (paint, width)
    }

    fn paint(&self, slide: SlideId, f: &Fill) -> Paint {
        match f {
            Fill::None => Paint::None,
            Fill::Solid(c) => Paint::Solid(self.rgb(slide, c)),
            Fill::Other(_) => Paint::Other,
        }
    }

    /// The text box properties that apply, with PowerPoint's defaults for
    /// what nothing sets.
    pub fn body_props(&self, slide: SlideId, shape: ShapeId) -> BodyProps {
        let defaults = BodyProps {
            anchor: Some(TextAnchor::Top),
            inset_left: Some(91_440),
            inset_top: Some(45_720),
            inset_right: Some(91_440),
            inset_bottom: Some(45_720),
            wrap: Some(true),
            autofit: Some(Autofit::None),
            rotation: Some(0),
            vertical: Some("horz".into()),
            warp: None,
            columns: Some(1),
            column_gap: Some(0),
        };
        let mut chain: Vec<&Shape> = self.inherited(slide, shape);
        chain.reverse();
        chain.extend(self.shape(slide, shape));
        chain
            .iter()
            .filter_map(|s| s.text())
            .fold(defaults, |acc, t| acc.overlay(&t.props))
    }

    /// The level styles that apply to text at `loc`, lowest priority first.
    fn level_chain(&self, loc: TextLoc, level: u8) -> Vec<LevelStyle> {
        let mut out = Vec::new();
        let Some(slide) = self.slide(loc.slide) else {
            return out;
        };
        let Some(shape) = slide.find_shape(loc.shape) else {
            return out;
        };
        let master = self.master_of(slide.layout);
        let class = match (&shape.placeholder, loc.cell) {
            (Some(p), None) => p.kind.text_class(),
            _ => TextClass::Other,
        };
        if class == TextClass::Other || master.is_none() {
            out.extend(self.default_text.level(level).cloned());
        }
        if let Some(m) = master {
            out.extend(m.text_style(class).level(level).cloned());
        }
        if loc.cell.is_none() {
            let mut inherited = self.inherited(loc.slide, loc.shape);
            inherited.reverse();
            for s in inherited {
                if let Some(t) = s.text() {
                    out.extend(t.list_style.level(level).cloned());
                }
            }
            if let Some(st) = &shape.style {
                let mut chars = CharFormat::default();
                if let Some(major) = st.font_major {
                    chars.font = Some(FontRef::Theme(if major {
                        ThemeFont::MajorAscii
                    } else {
                        ThemeFont::MinorAscii
                    }));
                }
                chars.color = st.font_color.clone();
                out.push(LevelStyle {
                    para: SlideParaFormat::default(),
                    chars,
                });
            }
        }
        if let Some(t) = self.text(loc) {
            out.extend(t.list_style.level(level).cloned());
        }
        out
    }

    /// Paragraph formatting after the presentation, master, layout and
    /// shape styles for its level; `direct` wins.
    pub fn resolve_para(&self, loc: TextLoc, direct: &SlideParaFormat) -> SlideParaFormat {
        let level = direct.level.unwrap_or(0).min(8);
        let mut f = SlideParaFormat::default();
        for l in self.level_chain(loc, level) {
            f = f.overlay(&l.para);
        }
        let mut f = f.overlay(direct);
        f.origin = None;
        f
    }

    /// Character formatting after the same chain, at a paragraph's level.
    pub fn resolve_char(&self, loc: TextLoc, level: u8, direct: &CharFormat) -> CharFormat {
        let mut f = CharFormat::default();
        for l in self.level_chain(loc, level.min(8)) {
            f = f.overlay(&l.chars);
        }
        let mut f = f.overlay(direct);
        f.link = direct.link.clone();
        f.origin = None;
        f
    }

    /// The formatting of the character at `at` (of the last character at
    /// the end; of the paragraph mark in an empty paragraph).
    pub fn char_format(&self, at: TextPos) -> Result<EffectiveChar, SlideError> {
        let p = self.check_text_pos(at)?;
        let direct = if p.text.is_empty() {
            &p.end
        } else {
            p.text.format_at(at.offset).unwrap_or(&p.end)
        };
        let level = p.format.level.unwrap_or(0);
        let f = self.resolve_char(at.loc, level, direct);
        Ok(self.effective_char(at.loc.slide, &f))
    }

    /// Fills in what nothing set with PowerPoint's built-in values and looks
    /// up theme fonts and colours.
    pub fn effective_char(&self, slide: SlideId, f: &CharFormat) -> EffectiveChar {
        let theme = self
            .colors(slide)
            .map(|(t, _)| t.clone())
            .unwrap_or_default();
        let font = |r: &Option<FontRef>, fallback: ThemeFont| match r {
            Some(FontRef::Name(n)) => n.clone(),
            Some(FontRef::Theme(t)) => theme.font(*t).to_string(),
            None => theme.font(fallback).to_string(),
        };
        let latin = font(&f.font, ThemeFont::MinorAscii);
        let size = f.size.unwrap_or(36);
        EffectiveChar {
            bold: f.bold.unwrap_or(false),
            bold_cs: f.bold_cs.or(f.bold).unwrap_or(false),
            italic: f.italic.unwrap_or(false),
            italic_cs: f.italic_cs.or(f.italic).unwrap_or(false),
            underline: f.underline.clone().unwrap_or(Underline::None),
            strike: f.strike.unwrap_or(false),
            double_strike: f.double_strike.unwrap_or(false),
            font_east_asia: font(&f.font_east_asia, ThemeFont::MinorEastAsia),
            font_cs: font(&f.font_cs, ThemeFont::MinorBidi),
            font: latin,
            size,
            size_cs: f.size_cs.unwrap_or(size),
            color: Some(match &f.color {
                None | Some(Color::Auto) => self.rgb(
                    slide,
                    &Color::Theme {
                        color: ThemeColor::Text1,
                        tint: None,
                        shade: None,
                    },
                ),
                Some(c) => self.rgb(slide, c),
            }),
            highlight: f.highlight.and_then(Highlight::rgb),
            vertical: f.vertical.unwrap_or(VerticalAlign::Baseline),
            raise: 0,
            kern: f.kern.unwrap_or(1),
            ligatures: f.ligatures.unwrap_or(true),
            spacing: f.spacing.unwrap_or(0),
            complex: false,
            look: f.look.clone(),
            link: f.link.clone(),
        }
    }

    /// The paragraph formatting that shows.
    pub fn para_format(&self, loc: TextLoc, para: usize) -> Result<EffectivePara, SlideError> {
        let p = self
            .paragraph(loc, para)
            .ok_or(SlideError::NoParagraph(loc, para))?;
        let f = self.resolve_para(loc, &p.format);
        Ok(EffectivePara {
            align: f.align.unwrap_or(Align::Left),
            level: f.level.unwrap_or(0),
            margin_left: f.margin_left.unwrap_or(0),
            indent: f.indent.unwrap_or(0),
            space_before: f.space_before.unwrap_or(Spacing::Points(0)),
            space_after: f.space_after.unwrap_or(Spacing::Points(0)),
            line_spacing: f.line_spacing.unwrap_or(Spacing::Percent(100_000)),
            bullet: match f.bullet {
                None | Some(Bullet::None) => None,
                Some(b) => Some(b),
            },
        })
    }

    /// Checks a text position and returns its paragraph.
    pub fn check_text_pos(&self, at: TextPos) -> Result<&SlidePara, SlideError> {
        let body = self.text(at.loc).ok_or(SlideError::NoText(at.loc))?;
        let p = body
            .paragraphs
            .get(at.para)
            .ok_or(SlideError::NoParagraph(at.loc, at.para))?;
        if p.text.text.is_char_boundary(at.offset) {
            Ok(p)
        } else {
            Err(SlideError::BadOffset {
                para: at.para,
                offset: at.offset,
            })
        }
    }
}

/// 0xRRGGBB of a colour under a theme and colour map. Tint and shade
/// change the luminance in HSL; PowerPoint rounds the result.
pub fn resolve_rgb(theme: &Theme, map: ColorMap, c: &Color) -> u32 {
    match *c {
        Color::Theme { color, tint, shade } => {
            let base = theme.colors[map.map(color).slot()];
            if tint.is_none() && shade.is_none() {
                return base;
            }
            let (h, s, mut l) = crate::doc::to_hsl(base);
            if let Some(v) = shade {
                l *= f64::from(v) / 255.0;
            }
            if let Some(v) = tint {
                let t = f64::from(v) / 255.0;
                l = l * t + (1.0 - t);
            }
            crate::doc::from_hsl_with(h, s, l.clamp(0.0, 1.0), true)
        }
        Color::Mixed { color, white, left } => theme.color_rgb(&Color::Mixed {
            color: map.map(color),
            white,
            left,
        }),
        ref other => theme.color_rgb(other),
    }
}

/// A fill or outline as it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paint {
    None,
    /// 0xRRGGBB
    Solid(u32),
    /// A gradient, picture or pattern the model keeps as markup.
    Other,
}

/// Paragraph formatting as it shows.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectivePara {
    pub align: Align,
    pub level: u8,
    pub margin_left: Emu,
    pub indent: Emu,
    pub space_before: Spacing,
    pub space_after: Spacing,
    pub line_spacing: Spacing,
    /// `None` when there is no bullet.
    pub bullet: Option<Bullet>,
}

#[cfg(test)]
pub(crate) mod tests;
