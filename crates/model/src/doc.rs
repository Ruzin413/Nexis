//! Formatted document model for the Word editor.
//!
//! Blocks (paragraphs, tables and opaque blocks) live in an arena keyed by
//! [`BlockId`]; the body and every table cell list their blocks in order.
//! Ids never change, so a position is a block id plus a byte offset, and an
//! edit to one paragraph touches only that paragraph.
//!
//! A paragraph's text is one UTF-8 string. Formatting runs ([`Span`]s) lie
//! beside it, and every inline object sits in the text as one
//! [`OBJECT`] character, the k-th such character standing for the k-th
//! object. Cutting, deleting or moving text therefore carries its objects
//! along, and the same is true of its formatting.
//!
//! Every formatting property is an `Option`: `None` is "not set here" and
//! inherits, while `Some(false)` turns a property off. Formatting read from
//! a file keeps the markup it came from in `origin`, so a writer can change
//! only what differs and keep what the model does not know.
//!
//! Edits go through [`crate::doc_ops::DocOp`].

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

mod builtin;
mod refs;
mod review;
mod section;
mod tables;

pub use refs::{BOOKMARK, Bookmark, FIELD_END, Field, Heading, is_bookmark_name};
pub(crate) use refs::{BookmarkEdge, FieldArgs};
pub(crate) use review::Segment;
pub use review::*;
pub use section::*;
pub use tables::*;

/// Stands for an inline object in paragraph text.
pub const OBJECT: char = '\u{FFFC}';
/// A line break inside a paragraph.
pub const LINE_BREAK: char = '\n';
/// A page break inside a paragraph.
pub const PAGE_BREAK: char = '\u{C}';
pub const TAB: char = '\t';

/// Twentieths of a point (1440 per inch).
pub type Twips = i32;
/// English Metric Units (914,400 per inch).
pub type Emu = i64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CellId(pub u64);

/// Where blocks live: the body, a table cell, a header or footer, a note or
/// a comment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Container {
    Body,
    Cell(CellId),
    /// A header or footer. It exists while it holds a block: inserting the
    /// first block creates it and removing the last one removes it.
    Header(HeaderPlace),
    /// A footnote or endnote. Like a header it exists while it holds a block.
    Note(NoteId),
    /// A comment or a reply. Like a header it exists while it holds a block.
    Comment(CommentId),
}

/// A section: the part of the body up to a section break.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Section {
    /// Ends with this paragraph, which holds the section break.
    EndedBy(BlockId),
    /// The section that runs to the end of the body.
    Last,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum HeaderKind {
    Header,
    Footer,
}

/// The pages of a section that a header or footer is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum HeaderPages {
    /// Every page that `First` and `Even` are not used for.
    Default,
    /// The section's first page, when [`PageSetup::first_page`] is on.
    First,
    /// Even pages, when [`PageSetup::even_and_odd`] is on.
    Even,
}

/// Names one header or footer of a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct HeaderPlace {
    pub section: Section,
    pub kind: HeaderKind,
    pub pages: HeaderPages,
}

impl HeaderPlace {
    pub fn new(section: Section, kind: HeaderKind, pages: HeaderPages) -> Self {
        HeaderPlace {
            section,
            kind,
            pages,
        }
    }
}

/// A place in a paragraph: a byte offset into its text, on a character
/// boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Pos {
    pub block: BlockId,
    pub offset: usize,
}

impl Pos {
    pub fn new(block: BlockId, offset: usize) -> Self {
        Pos { block, offset }
    }
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum DocError {
    #[error("there is no block {0:?}")]
    NoBlock(BlockId),
    #[error("block {0:?} is not a paragraph")]
    NotParagraph(BlockId),
    #[error("block {0:?} is not a table")]
    NotTable(BlockId),
    #[error("there is no cell {0:?}")]
    NoCell(CellId),
    #[error("block {0:?} does not end a section")]
    NoSection(BlockId),
    #[error("offset {offset} is not on a character boundary of {block:?} or past its end")]
    BadOffset { block: BlockId, offset: usize },
    #[error("text contains {0:?}, which a document cannot hold")]
    BadChar(char),
    #[error("formatting runs do not match the text: {0}")]
    BadSpans(&'static str),
    #[error("the text has {chars} object characters but {objects} objects")]
    ObjectCount { chars: usize, objects: usize },
    #[error("block {0:?} is not in the expected container")]
    NotInContainer(BlockId),
    #[error("block {0:?} has no following paragraph to join")]
    NothingToJoin(BlockId),
    #[error("id {0} is already used")]
    IdInUse(u64),
    #[error("new blocks do not form a tree: {0}")]
    BadFragment(&'static str),
    #[error("the range of {count} blocks from {first:?} is not in one container")]
    BadRange { first: BlockId, count: usize },
    #[error("blocks cannot move into themselves")]
    MoveIntoSelf,
    #[error("row or column {0} is not in the table")]
    NoRowOrColumn(usize),
    #[error("the operation needs a table without merged cells and with full rows")]
    TableNotSimple,
    #[error("a row needs {expected} cells, not {found}")]
    WrongCellCount { expected: usize, found: usize },
    #[error("cell span {0} is not allowed")]
    BadSpan(u32),
    #[error("{0:?} is no bookmark, or no name for one")]
    BadBookmark(String),
    #[error("there is no style {0:?}")]
    NoStyle(String),
    #[error("style {0:?} is based on itself")]
    StyleCycle(String),
    #[error("style key {key:?} differs from its id {id:?}")]
    StyleKey { key: String, id: String },
    #[error("there is no numbering definition {0}")]
    NoNumbering(u32),
    #[error("abstract numbering {0} is still used")]
    NumberingInUse(u32),
    #[error("there is no media {0:?}")]
    NoMedia(String),
    #[error("media {0:?} is still used by an image")]
    MediaInUse(String),
    #[error("page size or margins are out of range")]
    BadPage,
    #[error("there is no comment {0:?}")]
    NoComment(CommentId),
    #[error("there is no note {0:?}")]
    NoNote(NoteId),
    #[error("comments and notes cannot be put into block {0:?}")]
    NoAnchorHere(BlockId),
    #[error("list level {0} is above 8")]
    BadLevel(u8),
}

/// Whether a document may hold `c` in paragraph text ([`OBJECT`] aside).
/// Characters that XML cannot carry are refused, so saving never has to
/// drop or invent anything; carriage returns are refused because a
/// paragraph break is a split, not a character.
pub fn allowed_char(c: char) -> bool {
    !matches!(c, '\u{0}'..='\u{8}' | '\u{B}' | '\u{D}'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}')
}

/// `text` with line endings made [`LINE_BREAK`]s and every character the
/// document cannot hold, [`OBJECT`] included, replaced by U+FFFD.
pub fn clean_text(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    text.chars()
        .map(|c| {
            if allowed_char(c) && c != OBJECT {
                c
            } else {
                '\u{FFFD}'
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Character formatting

/// A font, by name or through the document theme.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FontRef {
    Name(String),
    Theme(ThemeFont),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThemeFont {
    MajorAscii,
    MajorHAnsi,
    MajorEastAsia,
    MajorBidi,
    MinorAscii,
    MinorHAnsi,
    MinorEastAsia,
    MinorBidi,
}

/// The theme colour slots as Word names them; `Text1` and `Dark1` are the
/// same colour spelled two ways, kept apart so a file reads back as written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThemeColor {
    Dark1,
    Light1,
    Dark2,
    Light2,
    Accent1,
    Accent2,
    Accent3,
    Accent4,
    Accent5,
    Accent6,
    Hyperlink,
    FollowedHyperlink,
    Text1,
    Background1,
    Text2,
    Background2,
}

impl ThemeColor {
    /// Index into [`Theme::colors`].
    pub fn slot(self) -> usize {
        use ThemeColor::*;
        match self {
            Dark1 | Text1 => 0,
            Light1 | Background1 => 1,
            Dark2 | Text2 => 2,
            Light2 | Background2 => 3,
            Accent1 => 4,
            Accent2 => 5,
            Accent3 => 6,
            Accent4 => 7,
            Accent5 => 8,
            Accent6 => 9,
            Hyperlink => 10,
            FollowedHyperlink => 11,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Color {
    /// The automatic colour: black on light backgrounds.
    Auto,
    /// 0xRRGGBB
    Rgb(u32),
    /// A theme colour, lightened by `tint` or darkened by `shade` (0..=255,
    /// where 255 leaves it unchanged).
    Theme {
        color: ThemeColor,
        tint: Option<u8>,
        shade: Option<u8>,
    },
}

/// Word's highlight colours. `None` is an explicit "no highlight".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Highlight {
    None,
    Black,
    Blue,
    Cyan,
    Green,
    Magenta,
    Red,
    Yellow,
    White,
    DarkBlue,
    DarkCyan,
    DarkGreen,
    DarkMagenta,
    DarkRed,
    DarkYellow,
    DarkGray,
    LightGray,
}

impl Highlight {
    /// 0xRRGGBB, or `None` for no highlight.
    pub fn rgb(self) -> Option<u32> {
        use Highlight::*;
        Some(match self {
            None => return Option::None,
            Black => 0x000000,
            Blue => 0x0000FF,
            Cyan => 0x00FFFF,
            Green => 0x00FF00,
            Magenta => 0xFF00FF,
            Red => 0xFF0000,
            Yellow => 0xFFFF00,
            White => 0xFFFFFF,
            DarkBlue => 0x000080,
            DarkCyan => 0x008080,
            DarkGreen => 0x008000,
            DarkMagenta => 0x800080,
            DarkRed => 0x800000,
            DarkYellow => 0x808000,
            DarkGray => 0x808080,
            LightGray => 0xC0C0C0,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Underline {
    None,
    Single,
    Words,
    Double,
    Thick,
    Dotted,
    Dash,
    Wave,
    /// Any other Word underline style, by its name in the file.
    Other(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VerticalAlign {
    Baseline,
    Superscript,
    Subscript,
}

/// A hyperlink on text: to a URL, to a bookmark, or both.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Link {
    pub url: Option<String>,
    /// A bookmark name in this document.
    pub anchor: Option<String>,
    pub tooltip: Option<String>,
}

/// Character formatting. Every field is optional; see the module notes.
/// Complex-script fields (`*_cs`) apply to scripts such as Devanagari.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct CharFormat {
    /// A character style id.
    pub style: Option<String>,
    pub bold: Option<bool>,
    pub bold_cs: Option<bool>,
    pub italic: Option<bool>,
    pub italic_cs: Option<bool>,
    pub underline: Option<Underline>,
    pub strike: Option<bool>,
    pub double_strike: Option<bool>,
    /// Latin text.
    pub font: Option<FontRef>,
    pub font_east_asia: Option<FontRef>,
    /// Complex scripts, Devanagari among them.
    pub font_cs: Option<FontRef>,
    /// Half-points.
    pub size: Option<u32>,
    pub size_cs: Option<u32>,
    pub color: Option<Color>,
    pub highlight: Option<Highlight>,
    pub vertical: Option<VerticalAlign>,
    /// Not inherited from styles.
    pub link: Option<Link>,
    /// Tracked: who inserted this text. Not inherited, like the next two.
    pub inserted: Option<Arc<Revision>>,
    /// Tracked: who deleted this text. It stays until that is accepted.
    pub deleted: Option<Arc<Revision>>,
    /// Tracked: who changed this formatting, and what it was.
    pub change: Option<Arc<FormatChange>>,
    /// The markup this formatting was read from, in the source format.
    pub origin: Option<Arc<str>>,
}

/// One character property, for changing formatting. `None` clears it.
#[derive(Clone, Debug, PartialEq)]
pub enum CharProp {
    Style(Option<String>),
    Bold(Option<bool>),
    BoldCs(Option<bool>),
    Italic(Option<bool>),
    ItalicCs(Option<bool>),
    Underline(Option<Underline>),
    Strike(Option<bool>),
    DoubleStrike(Option<bool>),
    Font(Option<FontRef>),
    FontEastAsia(Option<FontRef>),
    FontCs(Option<FontRef>),
    Size(Option<u32>),
    SizeCs(Option<u32>),
    Color(Option<Color>),
    Highlight(Option<Highlight>),
    Vertical(Option<VerticalAlign>),
    Link(Option<Link>),
    Inserted(Option<Arc<Revision>>),
    Deleted(Option<Arc<Revision>>),
    Change(Option<Arc<FormatChange>>),
}

impl CharFormat {
    pub fn apply(&mut self, prop: &CharProp) {
        use CharProp as P;
        match prop.clone() {
            P::Style(v) => self.style = v,
            P::Bold(v) => self.bold = v,
            P::BoldCs(v) => self.bold_cs = v,
            P::Italic(v) => self.italic = v,
            P::ItalicCs(v) => self.italic_cs = v,
            P::Underline(v) => self.underline = v,
            P::Strike(v) => self.strike = v,
            P::DoubleStrike(v) => self.double_strike = v,
            P::Font(v) => self.font = v,
            P::FontEastAsia(v) => self.font_east_asia = v,
            P::FontCs(v) => self.font_cs = v,
            P::Size(v) => self.size = v,
            P::SizeCs(v) => self.size_cs = v,
            P::Color(v) => self.color = v,
            P::Highlight(v) => self.highlight = v,
            P::Vertical(v) => self.vertical = v,
            P::Link(v) => self.link = v,
            P::Inserted(v) => self.inserted = v,
            P::Deleted(v) => self.deleted = v,
            P::Change(v) => self.change = v,
        }
    }

    /// `self` with every property that `over` sets taken from `over`.
    /// The link, tracked changes and the origin are not inherited and stay
    /// `self`'s.
    pub fn overlay(&self, over: &CharFormat) -> CharFormat {
        fn pick<T: Clone>(a: &Option<T>, b: &Option<T>) -> Option<T> {
            b.clone().or_else(|| a.clone())
        }
        CharFormat {
            style: pick(&self.style, &over.style),
            bold: pick(&self.bold, &over.bold),
            bold_cs: pick(&self.bold_cs, &over.bold_cs),
            italic: pick(&self.italic, &over.italic),
            italic_cs: pick(&self.italic_cs, &over.italic_cs),
            underline: pick(&self.underline, &over.underline),
            strike: pick(&self.strike, &over.strike),
            double_strike: pick(&self.double_strike, &over.double_strike),
            font: pick(&self.font, &over.font),
            font_east_asia: pick(&self.font_east_asia, &over.font_east_asia),
            font_cs: pick(&self.font_cs, &over.font_cs),
            size: pick(&self.size, &over.size),
            size_cs: pick(&self.size_cs, &over.size_cs),
            color: pick(&self.color, &over.color),
            highlight: pick(&self.highlight, &over.highlight),
            vertical: pick(&self.vertical, &over.vertical),
            link: self.link.clone(),
            inserted: self.inserted.clone(),
            deleted: self.deleted.clone(),
            change: self.change.clone(),
            origin: self.origin.clone(),
        }
    }

    /// The same formatting without tracked changes: what text typed next to
    /// this gets.
    pub fn untracked(&self) -> CharFormat {
        CharFormat {
            inserted: None,
            deleted: None,
            change: None,
            ..self.clone()
        }
    }
}

// ---------------------------------------------------------------------------
// Paragraph formatting

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Align {
    Left,
    Center,
    Right,
    Justify,
    Distribute,
    /// Any other Word alignment, by its name in the file.
    Other(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineSpacing {
    /// In 240ths of a line: 240 is single, 480 double.
    Auto(u32),
    AtLeast(Twips),
    Exact(Twips),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct ParaFormat {
    /// A paragraph style id.
    pub style: Option<String>,
    pub align: Option<Align>,
    pub space_before: Option<Twips>,
    pub space_after: Option<Twips>,
    pub line_spacing: Option<LineSpacing>,
    pub indent_left: Option<Twips>,
    pub indent_right: Option<Twips>,
    /// First-line indent; negative for a hanging indent.
    pub indent_first: Option<Twips>,
    /// Numbering instance ([`Numbering::nums`]); `Some(0)` takes the
    /// paragraph out of a list its style puts it in.
    pub list: Option<u32>,
    /// List level, 0 to 8.
    pub list_level: Option<u8>,
    /// Tab stops from left to right. They add to those of the style, and a
    /// [`TabAlign::Clear`] stop takes one of the style's away.
    pub tabs: Option<Arc<[TabStop]>>,
    /// Level in the outline: 0 to 8 for headings, 9 for body text.
    pub outline: Option<u8>,
    /// Formatting of the paragraph mark itself, the tracked insertion or
    /// deletion of the mark included. Not inherited, like the next two.
    pub mark: Option<Arc<CharFormat>>,
    /// Tracked: who changed this formatting, and what it was.
    pub change: Option<Arc<ParaChange>>,
    /// On the first paragraph of a comment: whose it is.
    pub comment: Option<Arc<CommentInfo>>,
    /// The markup this formatting was read from, in the source format.
    pub origin: Option<Arc<str>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum TabAlign {
    #[default]
    Left,
    Center,
    Right,
    /// The decimal point is at the stop.
    Decimal,
    /// A vertical line, no stop.
    Bar,
    /// No stop here, though the style has one.
    Clear,
}

/// What fills the space a tab leaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum TabLeader {
    #[default]
    None,
    Dot,
    Hyphen,
    Underscore,
    Heavy,
    MiddleDot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct TabStop {
    /// From the left edge of the text area, not of the indent.
    pub pos: Twips,
    pub align: TabAlign,
    pub leader: TabLeader,
}

/// The stops of `under` changed by those of `over`, from left to right.
fn merge_tabs(under: &[TabStop], over: &[TabStop]) -> Arc<[TabStop]> {
    let kept = |t: &&TabStop| over.iter().all(|o| o.pos != t.pos);
    let mut out: Vec<TabStop> = under.iter().filter(kept).chain(over).copied().collect();
    out.retain(|t| t.align != TabAlign::Clear);
    out.sort_by_key(|t| t.pos);
    out.into()
}

#[derive(Clone, Debug, PartialEq)]
pub enum ParaProp {
    Style(Option<String>),
    Align(Option<Align>),
    SpaceBefore(Option<Twips>),
    SpaceAfter(Option<Twips>),
    LineSpacing(Option<LineSpacing>),
    IndentLeft(Option<Twips>),
    IndentRight(Option<Twips>),
    IndentFirst(Option<Twips>),
    List(Option<u32>),
    ListLevel(Option<u8>),
    Tabs(Option<Arc<[TabStop]>>),
    Outline(Option<u8>),
    Mark(Option<Arc<CharFormat>>),
    Change(Option<Arc<ParaChange>>),
    Comment(Option<Arc<CommentInfo>>),
    /// The section break this paragraph of the body ends with. It is not
    /// part of [`ParaFormat`], so copying a format never copies a break:
    /// only [`DocOp::FormatParagraph`](crate::doc_ops::DocOp) knows it.
    Section(Option<Arc<SectionBreak>>),
}

impl ParaProp {
    /// The same property with the value it has in `f`.
    pub(crate) fn of(&self, f: &ParaFormat) -> ParaProp {
        use ParaProp as P;
        match self {
            P::Style(_) => P::Style(f.style.clone()),
            P::Align(_) => P::Align(f.align.clone()),
            P::SpaceBefore(_) => P::SpaceBefore(f.space_before),
            P::SpaceAfter(_) => P::SpaceAfter(f.space_after),
            P::LineSpacing(_) => P::LineSpacing(f.line_spacing),
            P::IndentLeft(_) => P::IndentLeft(f.indent_left),
            P::IndentRight(_) => P::IndentRight(f.indent_right),
            P::IndentFirst(_) => P::IndentFirst(f.indent_first),
            P::List(_) => P::List(f.list),
            P::ListLevel(_) => P::ListLevel(f.list_level),
            P::Tabs(_) => P::Tabs(f.tabs.clone()),
            P::Outline(_) => P::Outline(f.outline),
            P::Mark(_) => P::Mark(f.mark.clone()),
            P::Change(_) => P::Change(f.change.clone()),
            P::Comment(_) => P::Comment(f.comment.clone()),
            P::Section(_) => P::Section(None),
        }
    }
}

impl ParaFormat {
    pub fn apply(&mut self, prop: &ParaProp) {
        use ParaProp as P;
        match prop.clone() {
            P::Style(v) => self.style = v,
            P::Align(v) => self.align = v,
            P::SpaceBefore(v) => self.space_before = v,
            P::SpaceAfter(v) => self.space_after = v,
            P::LineSpacing(v) => self.line_spacing = v,
            P::IndentLeft(v) => self.indent_left = v,
            P::IndentRight(v) => self.indent_right = v,
            P::IndentFirst(v) => self.indent_first = v,
            P::List(v) => self.list = v,
            P::ListLevel(v) => self.list_level = v,
            P::Tabs(v) => self.tabs = v,
            P::Outline(v) => self.outline = v,
            P::Mark(v) => self.mark = v,
            P::Change(v) => self.change = v,
            P::Comment(v) => self.comment = v,
            P::Section(_) => {}
        }
    }

    /// `self` with every property that `over` sets taken from `over`; the
    /// origin and what is not inherited stay `self`'s.
    pub fn overlay(&self, over: &ParaFormat) -> ParaFormat {
        fn pick<T: Clone>(a: &Option<T>, b: &Option<T>) -> Option<T> {
            b.clone().or_else(|| a.clone())
        }
        ParaFormat {
            style: pick(&self.style, &over.style),
            align: pick(&self.align, &over.align),
            space_before: pick(&self.space_before, &over.space_before),
            space_after: pick(&self.space_after, &over.space_after),
            line_spacing: pick(&self.line_spacing, &over.line_spacing),
            indent_left: pick(&self.indent_left, &over.indent_left),
            indent_right: pick(&self.indent_right, &over.indent_right),
            indent_first: pick(&self.indent_first, &over.indent_first),
            list: pick(&self.list, &over.list),
            list_level: pick(&self.list_level, &over.list_level),
            tabs: match (&self.tabs, &over.tabs) {
                (Some(a), Some(b)) => Some(merge_tabs(a, b)),
                (a, b) => pick(a, b),
            },
            outline: pick(&self.outline, &over.outline),
            mark: self.mark.clone(),
            change: self.change.clone(),
            comment: self.comment.clone(),
            origin: self.origin.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// Inline content

/// An inline picture. Its bytes are in [`Doc::media`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Image {
    /// Key into [`Doc::media`].
    pub media: String,
    pub width: Emu,
    pub height: Emu,
    /// Alternative text.
    pub description: String,
    /// The markup this image was read from.
    pub origin: Option<Arc<str>>,
}

/// Content the model does not understand, kept whole. It can be deleted or
/// moved but not edited.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Opaque {
    /// What it is, for display, such as "comment" or "field".
    pub kind: String,
    /// The text it shows, if any.
    pub text: String,
    /// The original markup, written back unchanged.
    pub raw: Arc<str>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Inline {
    Image(Image),
    Opaque(Opaque),
}

/// A field whose value depends on the page it is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageField {
    /// The number of the page (Word's PAGE).
    Page,
    /// The number of pages in the document (NUMPAGES).
    PageCount,
}

impl PageField {
    /// [`Opaque::kind`] of an object that is this field.
    pub fn kind(self) -> &'static str {
        match self {
            PageField::Page => "page number",
            PageField::PageCount => "page count",
        }
    }

    /// A new field, for putting into text. It has no markup yet: a writer
    /// makes it from the kind and the format of the run it is in.
    pub fn inline(self) -> Inline {
        self.with_markup(String::new(), "")
    }

    /// A field read from a file: the value it showed and its whole markup.
    pub fn with_markup(self, shown: String, raw: &str) -> Inline {
        Inline::Opaque(Opaque {
            kind: self.kind().to_string(),
            text: shown,
            raw: Arc::from(raw),
        })
    }
}

impl Opaque {
    /// The page field this object is, if it is one. Its `text` is only the
    /// value that was last saved.
    pub fn page_field(&self) -> Option<PageField> {
        [PageField::Page, PageField::PageCount]
            .into_iter()
            .find(|f| f.kind() == self.kind)
    }
}

impl Inline {
    /// See [`Opaque::page_field`].
    pub fn page_field(&self) -> Option<PageField> {
        match self {
            Inline::Opaque(o) => o.page_field(),
            Inline::Image(_) => None,
        }
    }
}

/// A formatting run: `len` bytes of text with one format.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    pub len: usize,
    pub format: CharFormat,
}

/// Text with formatting runs and inline objects.
///
/// Invariants, checked by [`RichText::check`] and kept by every operation:
/// the spans cover the text exactly, none is empty, neighbours differ, span
/// edges are character boundaries, and there is one object per [`OBJECT`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct RichText {
    pub text: String,
    pub spans: Vec<Span>,
    pub objects: Vec<Inline>,
}

impl RichText {
    /// `text` in one format. It must not contain [`OBJECT`].
    pub fn plain(text: &str, format: CharFormat) -> Self {
        let mut r = RichText::default();
        r.push_str(text, format);
        r
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Appends text in `format`, merging with the last span if it matches.
    pub fn push_str(&mut self, text: &str, format: CharFormat) {
        if text.is_empty() {
            return;
        }
        self.text.push_str(text);
        match self.spans.last_mut() {
            Some(last) if last.format == format => last.len += text.len(),
            _ => self.spans.push(Span {
                len: text.len(),
                format,
            }),
        }
    }

    /// Appends an object in `format`.
    pub fn push_object(&mut self, object: Inline, format: CharFormat) {
        let mut buf = [0u8; 4];
        self.push_str(OBJECT.encode_utf8(&mut buf), format);
        self.objects.push(object);
    }

    /// Checks the invariants.
    pub fn check(&self) -> Result<(), DocError> {
        if let Some(c) = self.text.chars().find(|&c| !allowed_char(c)) {
            return Err(DocError::BadChar(c));
        }
        let chars = self.text.chars().filter(|&c| c == OBJECT).count();
        if chars != self.objects.len() {
            return Err(DocError::ObjectCount {
                chars,
                objects: self.objects.len(),
            });
        }
        let mut at = 0usize;
        for (i, s) in self.spans.iter().enumerate() {
            if s.len == 0 {
                return Err(DocError::BadSpans("a run is empty"));
            }
            if i > 0 && self.spans[i - 1].format == s.format {
                return Err(DocError::BadSpans("neighbouring runs have the same format"));
            }
            at = at
                .checked_add(s.len)
                .ok_or(DocError::BadSpans("runs are too long"))?;
            if !self.text.is_char_boundary(at.min(self.text.len())) {
                return Err(DocError::BadSpans("a run ends inside a character"));
            }
        }
        if at != self.text.len() {
            return Err(DocError::BadSpans("runs do not cover the text"));
        }
        Ok(())
    }

    /// Merges neighbouring runs with the same format and drops empty ones.
    pub fn normalize(&mut self) {
        let mut out: Vec<Span> = Vec::with_capacity(self.spans.len());
        for s in self.spans.drain(..) {
            if s.len == 0 {
                continue;
            }
            match out.last_mut() {
                Some(last) if last.format == s.format => last.len += s.len,
                _ => out.push(s),
            }
        }
        self.spans = out;
    }

    /// Number of objects before byte `offset`.
    pub fn objects_before(&self, offset: usize) -> usize {
        self.text[..offset].chars().filter(|&c| c == OBJECT).count()
    }

    /// The object whose [`OBJECT`] character starts at `offset`.
    pub fn object_at(&self, offset: usize) -> Option<&Inline> {
        if self.text.get(offset..)?.starts_with(OBJECT) {
            self.objects.get(self.objects_before(offset))
        } else {
            None
        }
    }

    /// The format of the character starting at `offset`, or of the last
    /// character when `offset` is the end.
    pub fn format_at(&self, offset: usize) -> Option<&CharFormat> {
        let mut at = 0;
        for s in &self.spans {
            at += s.len;
            if offset < at {
                return Some(&s.format);
            }
        }
        self.spans.last().map(|s| &s.format)
    }

    /// Splits runs so that one starts at `offset`; returns its index.
    fn split_spans_at(&mut self, offset: usize) -> usize {
        let mut at = 0;
        for i in 0..self.spans.len() {
            if at == offset {
                return i;
            }
            let len = self.spans[i].len;
            if offset < at + len {
                let first = offset - at;
                let rest = Span {
                    len: len - first,
                    format: self.spans[i].format.clone(),
                };
                self.spans[i].len = first;
                self.spans.insert(i + 1, rest);
                return i + 1;
            }
            at += len;
        }
        self.spans.len()
    }

    /// A copy of `range`, which must lie on character boundaries.
    pub fn slice(&self, range: std::ops::Range<usize>) -> RichText {
        let mut spans = Vec::new();
        let mut at = 0;
        for s in &self.spans {
            let (a, b) = (at.max(range.start), (at + s.len).min(range.end));
            if a < b {
                spans.push(Span {
                    len: b - a,
                    format: s.format.clone(),
                });
            }
            at += s.len;
        }
        let first = self.objects_before(range.start);
        let count = self.text[range.clone()]
            .chars()
            .filter(|&c| c == OBJECT)
            .count();
        RichText {
            text: self.text[range].to_string(),
            spans,
            objects: self.objects[first..first + count].to_vec(),
        }
    }

    /// Removes `range` and returns it.
    pub(crate) fn remove(&mut self, range: std::ops::Range<usize>) -> RichText {
        let removed = self.slice(range.clone());
        let a = self.split_spans_at(range.start);
        let b = self.split_spans_at(range.end);
        self.spans.drain(a..b);
        let first = self.objects_before(range.start);
        self.objects.drain(first..first + removed.objects.len());
        self.text.replace_range(range, "");
        self.normalize();
        removed
    }

    /// Inserts `other` at `offset`.
    pub(crate) fn insert(&mut self, offset: usize, other: RichText) {
        let first = self.objects_before(offset);
        let i = self.split_spans_at(offset);
        self.spans.splice(i..i, other.spans);
        self.objects.splice(first..first, other.objects);
        self.text.insert_str(offset, &other.text);
        self.normalize();
    }

    /// Appends `other`.
    pub fn append(&mut self, other: RichText) {
        let end = self.len();
        self.insert(end, other);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Paragraph {
    pub text: RichText,
    pub format: ParaFormat,
}

impl Paragraph {
    pub fn new(text: &str, format: ParaFormat) -> Self {
        Paragraph {
            text: RichText::plain(text, CharFormat::default()),
            format,
        }
    }
}

// ---------------------------------------------------------------------------
// Tables

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VMerge {
    /// The first cell of a vertically merged group.
    Restart,
    /// Merged with the cell above.
    Continue,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Cell {
    pub id: CellId,
    pub blocks: Vec<BlockId>,
    /// Grid columns this cell covers, at least 1.
    pub span: u32,
    pub v_merge: Option<VMerge>,
    pub width: Option<Twips>,
    /// Tracked changes of the cell, its row and its table.
    pub tracked: Option<Arc<CellTrack>>,
    /// The markup this cell's properties were read from.
    pub origin: Option<Arc<str>>,
}

impl Cell {
    pub fn new(id: CellId) -> Self {
        Cell {
            id,
            blocks: Vec::new(),
            span: 1,
            v_merge: None,
            width: None,
            tracked: None,
            origin: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Row {
    pub cells: Vec<Cell>,
    /// The markup this row's properties were read from.
    pub origin: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Table {
    /// Column widths.
    pub grid: Vec<Twips>,
    pub rows: Vec<Row>,
    /// The markup this table's properties were read from.
    pub origin: Option<Arc<str>>,
}

impl Table {
    /// No merged cells and every row as wide as the grid.
    pub fn is_simple(&self) -> bool {
        self.rows.iter().all(|r| {
            r.cells.len() == self.grid.len()
                && r.cells.iter().all(|c| c.span == 1 && c.v_merge.is_none())
        })
    }

    pub fn cell(&self, id: CellId) -> Option<&Cell> {
        self.rows.iter().flat_map(|r| &r.cells).find(|c| c.id == id)
    }

    pub(crate) fn cell_mut(&mut self, id: CellId) -> Option<&mut Cell> {
        self.rows
            .iter_mut()
            .flat_map(|r| &mut r.cells)
            .find(|c| c.id == id)
    }

    /// Row and column of a cell.
    pub fn locate(&self, id: CellId) -> Option<(usize, usize)> {
        self.rows
            .iter()
            .enumerate()
            .find_map(|(r, row)| row.cells.iter().position(|c| c.id == id).map(|c| (r, c)))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Block {
    Paragraph(Paragraph),
    Table(Table),
    /// A block the model does not understand: it keeps its place and can be
    /// deleted or moved but not edited.
    Opaque(Opaque),
}

/// Blocks moving in or out of a document: the top-level ids in order, and
/// every block, nested ones included, with its id.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Fragment {
    pub top: Vec<BlockId>,
    pub blocks: Vec<(BlockId, Block)>,
}

// ---------------------------------------------------------------------------
// Styles, numbering, page, theme

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StyleKind {
    Paragraph,
    Character,
    Table,
    Numbering,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Style {
    pub id: String,
    pub name: String,
    pub kind: StyleKind,
    pub based_on: Option<String>,
    /// Style of the paragraph that follows when Enter is pressed.
    pub next: Option<String>,
    /// The default style of its kind.
    pub is_default: bool,
    pub para: ParaFormat,
    pub chars: CharFormat,
    /// The markup this style was read from.
    pub origin: Option<Arc<str>>,
}

impl Style {
    pub fn new(id: &str, name: &str, kind: StyleKind) -> Self {
        Style {
            id: id.into(),
            name: name.into(),
            kind,
            based_on: None,
            next: None,
            is_default: false,
            para: ParaFormat::default(),
            chars: CharFormat::default(),
            origin: None,
        }
    }
}

/// Formatting that applies before any style.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Defaults {
    pub para: ParaFormat,
    pub chars: CharFormat,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NumFormat {
    Decimal,
    /// 01, 02, ...
    DecimalZero,
    UpperRoman,
    LowerRoman,
    UpperLetter,
    LowerLetter,
    /// 1st, 2nd, ...
    Ordinal,
    /// Devanagari digits: १, २, ...
    Devanagari,
    Bullet,
    None,
    /// Any other Word format, by name; labelled as decimal.
    Other(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Level {
    pub start: u32,
    pub format: NumFormat,
    /// Label template: `%1` to `%9` stand for the counters of levels 1 to 9.
    pub text: String,
    /// Shows every counter in the label as a decimal number.
    pub legal: bool,
    /// After a paragraph at a level above this one restarts the counter;
    /// `None` restarts after any higher level, `Some(0)` never restarts.
    pub restart: Option<u8>,
    pub para: ParaFormat,
    pub chars: CharFormat,
    /// The markup this level was read from.
    pub origin: Option<Arc<str>>,
}

impl Level {
    pub fn new(format: NumFormat, text: &str) -> Self {
        Level {
            start: 1,
            format,
            text: text.into(),
            legal: false,
            restart: None,
            para: ParaFormat::default(),
            chars: CharFormat::default(),
            origin: None,
        }
    }
}

/// A list definition, shared by the list instances that use it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct AbstractNum {
    /// Up to nine levels.
    pub levels: Vec<Level>,
    pub origin: Option<Arc<str>>,
}

/// A list instance. Instances of one definition share their counters
/// unless they restart a level.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Num {
    pub abstract_id: u32,
    /// Level to start value: the instance restarts these levels where it is
    /// first used.
    pub start_overrides: BTreeMap<u8, u32>,
    pub origin: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Numbering {
    pub abstracts: BTreeMap<u32, AbstractNum>,
    pub nums: BTreeMap<u32, Num>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PageSetup {
    pub width: Twips,
    pub height: Twips,
    pub landscape: bool,
    pub top: Twips,
    pub right: Twips,
    pub bottom: Twips,
    pub left: Twips,
    pub header: Twips,
    pub footer: Twips,
    pub gutter: Twips,
    /// The section's first page has its own header and footer.
    pub first_page: bool,
    /// Even pages have their own headers and footers. This holds for the
    /// whole document: only the value in [`Doc::page`] counts.
    pub even_and_odd: bool,
    /// Where the section starts, after the one before it.
    pub start: SectionStart,
    pub columns: Columns,
    /// The number of the section's first page; `None` counts on.
    pub first_number: Option<u32>,
}

impl PageSetup {
    /// A4 portrait with one-inch margins.
    pub fn a4() -> Self {
        PageSetup {
            width: 11906,
            height: 16838,
            landscape: false,
            top: 1440,
            right: 1440,
            bottom: 1440,
            left: 1440,
            header: 708,
            footer: 708,
            gutter: 0,
            first_page: false,
            even_and_odd: false,
            start: SectionStart::NextPage,
            columns: Columns::equal(1, 708),
            first_number: None,
        }
    }

    pub fn is_valid(&self) -> bool {
        let page = 1..=31680;
        let margin = -31680..=31680;
        page.contains(&self.width)
            && page.contains(&self.height)
            && [self.top, self.bottom].iter().all(|m| margin.contains(m))
            && [self.left, self.right, self.header, self.footer, self.gutter]
                .iter()
                .all(|m| (0..=31680).contains(m))
            && self.columns.is_valid()
    }
}

impl Default for PageSetup {
    fn default() -> Self {
        PageSetup::a4()
    }
}

/// Fonts of one theme font group: Latin, East Asian, complex script, and
/// per-script choices such as `Deva`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct ThemeFonts {
    pub latin: String,
    pub east_asia: String,
    pub cs: String,
    pub scripts: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Theme {
    /// dk1, lt1, dk2, lt2, accent1-6, hlink, folHlink as 0xRRGGBB.
    pub colors: [u32; 12],
    pub major: ThemeFonts,
    pub minor: ThemeFonts,
}

impl Default for Theme {
    /// The Office 2013-2022 theme, with Carlito-compatible Calibri fonts.
    fn default() -> Self {
        let fonts = |latin: &str| ThemeFonts {
            latin: latin.into(),
            ..ThemeFonts::default()
        };
        Theme {
            colors: [
                0x000000, 0xFFFFFF, 0x44546A, 0xE7E6E6, 0x4472C4, 0xED7D31, 0xA5A5A5, 0xFFC000,
                0x5B9BD5, 0x70AD47, 0x0563C1, 0x954F72,
            ],
            major: fonts("Calibri Light"),
            minor: fonts("Calibri"),
        }
    }
}

impl Theme {
    /// The face a theme font stands for.
    pub fn font(&self, t: ThemeFont) -> &str {
        use ThemeFont::*;
        match t {
            MajorAscii | MajorHAnsi => &self.major.latin,
            MajorEastAsia => &self.major.east_asia,
            MajorBidi => &self.major.cs,
            MinorAscii | MinorHAnsi => &self.minor.latin,
            MinorEastAsia => &self.minor.east_asia,
            MinorBidi => &self.minor.cs,
        }
    }

    /// 0xRRGGBB of a colour; automatic is black. Tint and shade change the
    /// luminance in HSL, as Word and PowerPoint do.
    pub fn color_rgb(&self, c: &Color) -> u32 {
        match *c {
            Color::Auto => 0,
            Color::Rgb(v) => v,
            Color::Theme { color, tint, shade } => {
                let base = self.colors[color.slot()];
                if tint.is_none() && shade.is_none() {
                    return base;
                }
                let (h, s, mut l) = to_hsl(base);
                if let Some(v) = shade {
                    l *= f64::from(v) / 255.0;
                }
                if let Some(v) = tint {
                    let t = f64::from(v) / 255.0;
                    l = l * t + (1.0 - t);
                }
                from_hsl(h, s, l.clamp(0.0, 1.0))
            }
        }
    }
}

/// Bytes of a picture or other embedded file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Media {
    /// MIME type, such as `image/png`.
    pub content_type: String,
    pub bytes: Arc<[u8]>,
}

// ---------------------------------------------------------------------------
// The document

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Node {
    pub parent: Container,
    pub block: Block,
}

/// A formatted document. See the module notes.
#[derive(Clone, Debug, Default)]
pub struct Doc {
    pub(crate) nodes: HashMap<BlockId, Node>,
    pub(crate) body: Vec<BlockId>,
    /// The table each cell belongs to.
    pub(crate) cells: HashMap<CellId, BlockId>,
    /// The blocks of each header and footer; never an empty list.
    pub(crate) headers: BTreeMap<HeaderPlace, Vec<BlockId>>,
    /// The blocks of each note and comment; never an empty list.
    pub(crate) notes: BTreeMap<NoteId, Vec<BlockId>>,
    pub(crate) comments: BTreeMap<CommentId, Vec<BlockId>>,
    /// The sections that end before the last one, by the paragraph that
    /// ends them. An entry stays when its paragraph is deleted, so that undo
    /// brings the section back.
    breaks: BTreeMap<BlockId, SectionBreak>,
    /// Paragraphs that were joined to the end of a section. Splitting them
    /// off again leaves the section break where it is.
    stays: BTreeSet<BlockId>,
    next_id: u64,
    pub defaults: Defaults,
    /// By style id.
    pub styles: BTreeMap<String, Style>,
    pub numbering: Numbering,
    /// Page setup of the last section.
    pub page: PageSetup,
    /// The markup the last section's setup was read from. A section made by
    /// a new break starts with it.
    pub page_origin: Option<Arc<str>>,
    pub theme: Theme,
    /// Picture bytes by key.
    pub media: BTreeMap<String, Media>,
}

/// Equal content; which ids are free next does not count.
impl PartialEq for Doc {
    fn eq(&self, other: &Self) -> bool {
        self.nodes == other.nodes
            && self.body == other.body
            && self.cells == other.cells
            && self.headers == other.headers
            && self.notes == other.notes
            && self.comments == other.comments
            && self.breaks == other.breaks
            && self.stays == other.stays
            && self.defaults == other.defaults
            && self.styles == other.styles
            && self.numbering == other.numbering
            && self.page == other.page
            && self.theme == other.theme
            && self.media == other.media
    }
}

impl Doc {
    /// A document with one empty paragraph and no styles.
    pub fn new() -> Self {
        let mut doc = Doc::default();
        doc.append(Container::Body, Block::Paragraph(Paragraph::default()))
            .expect("an empty paragraph fits anywhere");
        doc
    }

    /// An id no block or cell has used.
    pub fn new_block_id(&mut self) -> BlockId {
        self.next_id += 1;
        BlockId(self.next_id)
    }

    /// An id for an operation planned without changing the document, one
    /// for each `key`, which is a block of it.
    pub(crate) fn unused_block_id(&self, key: BlockId) -> BlockId {
        BlockId(self.next_id + key.0)
    }

    pub fn new_cell_id(&mut self) -> CellId {
        self.next_id += 1;
        CellId(self.next_id)
    }

    /// Makes sure ids up to `id` are never handed out.
    pub(crate) fn reserve(&mut self, id: u64) {
        self.next_id = self.next_id.max(id);
    }

    /// Adds a block at the end of `parent` and returns its id. A table's
    /// cells must be empty and have unused ids; fill them afterwards with
    /// `append(Container::Cell(..), ..)`.
    pub fn append(&mut self, parent: Container, block: Block) -> Result<BlockId, DocError> {
        self.check_container(parent)?;
        self.check_block(&block)?;
        if let Block::Table(t) = &block {
            let mut seen = std::collections::HashSet::new();
            for c in t.rows.iter().flat_map(|r| &r.cells) {
                if !c.blocks.is_empty() {
                    return Err(DocError::BadFragment("an appended table must be empty"));
                }
                if self.cells.contains_key(&c.id) || !seen.insert(c.id) {
                    return Err(DocError::IdInUse(c.id.0));
                }
            }
        }
        let id = self.new_block_id();
        if let Block::Table(t) = &block {
            for c in t.rows.iter().flat_map(|r| &r.cells) {
                self.reserve(c.id.0);
                self.cells.insert(c.id, id);
            }
        }
        self.nodes.insert(id, Node { parent, block });
        self.children_mut(parent).expect("checked above").push(id);
        Ok(id)
    }

    /// Checks that blocks can go into `c`: the cell or section exists.
    pub(crate) fn check_container(&self, c: Container) -> Result<(), DocError> {
        match c {
            Container::Body | Container::Note(_) | Container::Comment(_) => Ok(()),
            Container::Cell(cell) => self.cell(cell).map(|_| ()).ok_or(DocError::NoCell(cell)),
            Container::Header(place) => match place.section {
                Section::EndedBy(b) if !self.breaks.contains_key(&b) => Err(DocError::NoSection(b)),
                _ => Ok(()),
            },
        }
    }

    /// Makes `block`, a paragraph, end a section with this page setup. For
    /// building a document, like [`Doc::append`].
    pub fn add_section_break(&mut self, block: BlockId, page: PageSetup) -> Result<(), DocError> {
        let origin = None;
        self.set_section_break(block, Some(SectionBreak { page, origin }))?;
        Ok(())
    }

    /// Checks one block on its own: paragraph invariants, cell spans,
    /// pictures that have media.
    pub(crate) fn check_block(&self, block: &Block) -> Result<(), DocError> {
        match block {
            Block::Paragraph(p) => {
                p.text.check()?;
                check_level(p.format.list_level)?;
                for o in &p.text.objects {
                    if let Inline::Image(i) = o
                        && !self.media.contains_key(&i.media)
                    {
                        return Err(DocError::NoMedia(i.media.clone()));
                    }
                }
                Ok(())
            }
            Block::Table(t) => {
                for c in t.rows.iter().flat_map(|r| &r.cells) {
                    if c.span == 0 || c.span > 63 {
                        return Err(DocError::BadSpan(c.span));
                    }
                }
                Ok(())
            }
            Block::Opaque(_) => Ok(()),
        }
    }

    /// The blocks of the body, in order.
    pub fn body(&self) -> &[BlockId] {
        &self.body
    }

    /// The blocks of a container, in order; `None` if there is no such cell,
    /// header, footer, note or comment.
    pub fn children(&self, c: Container) -> Option<&[BlockId]> {
        match c {
            Container::Body => Some(&self.body),
            Container::Cell(cell) => Some(&self.cell(cell)?.blocks),
            Container::Header(place) => self.headers.get(&place).map(Vec::as_slice),
            Container::Note(id) => self.notes.get(&id).map(Vec::as_slice),
            Container::Comment(id) => self.comments.get(&id).map(Vec::as_slice),
        }
    }

    /// A header, note or comment that does not exist yet starts empty here;
    /// the caller has to put a block into it or call `drop_empty_story`.
    pub(crate) fn children_mut(&mut self, c: Container) -> Option<&mut Vec<BlockId>> {
        match c {
            Container::Body => Some(&mut self.body),
            Container::Header(place) => Some(self.headers.entry(place).or_default()),
            Container::Note(id) => Some(self.notes.entry(id).or_default()),
            Container::Comment(id) => Some(self.comments.entry(id).or_default()),
            Container::Cell(cell) => {
                let table = *self.cells.get(&cell)?;
                match &mut self.nodes.get_mut(&table)?.block {
                    Block::Table(t) => Some(&mut t.cell_mut(cell)?.blocks),
                    _ => None,
                }
            }
        }
    }

    pub(crate) fn drop_empty_story(&mut self, c: Container) {
        if self.children(c).is_none_or(|b| !b.is_empty()) {
            return;
        }
        match c {
            Container::Header(place) => drop(self.headers.remove(&place)),
            Container::Note(id) => drop(self.notes.remove(&id)),
            Container::Comment(id) => drop(self.comments.remove(&id)),
            Container::Body | Container::Cell(_) => {}
        }
    }

    pub fn block(&self, id: BlockId) -> Option<&Block> {
        self.nodes.get(&id).map(|n| &n.block)
    }

    pub fn paragraph(&self, id: BlockId) -> Option<&Paragraph> {
        match self.block(id)? {
            Block::Paragraph(p) => Some(p),
            _ => None,
        }
    }

    pub fn table(&self, id: BlockId) -> Option<&Table> {
        match self.block(id)? {
            Block::Table(t) => Some(t),
            _ => None,
        }
    }

    /// The container a block is in.
    pub fn parent(&self, id: BlockId) -> Option<Container> {
        self.nodes.get(&id).map(|n| n.parent)
    }

    pub fn cell(&self, id: CellId) -> Option<&Cell> {
        self.table(*self.cells.get(&id)?)?.cell(id)
    }

    /// The table a cell belongs to.
    pub fn cell_table(&self, id: CellId) -> Option<BlockId> {
        self.cells.get(&id).copied()
    }

    /// Number of blocks, nested ones included.
    pub fn block_count(&self) -> usize {
        self.nodes.len()
    }

    /// Index of a block in its container.
    pub fn index_of(&self, id: BlockId) -> Option<usize> {
        let parent = self.parent(id)?;
        self.children(parent)?.iter().position(|b| *b == id)
    }

    /// Every block of the body in reading order, tables before their cells'
    /// blocks. Headers, footers, notes and comments are not in it; see
    /// [`Doc::blocks_within`].
    pub fn blocks_in_order(&self) -> Vec<BlockId> {
        self.blocks_within(Container::Body)
    }

    /// Every block in a container in reading order, nested ones included.
    pub fn blocks_within(&self, c: Container) -> Vec<BlockId> {
        self.blocks_from(self.children(c).unwrap_or_default())
    }

    /// `ids` and every block nested in them, in reading order.
    pub(crate) fn blocks_from(&self, ids: &[BlockId]) -> Vec<BlockId> {
        let mut out = Vec::new();
        let mut stack: Vec<BlockId> = ids.iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            out.push(id);
            if let Some(Block::Table(t)) = self.block(id) {
                for c in t.rows.iter().flat_map(|r| &r.cells).rev() {
                    stack.extend(c.blocks.iter().rev());
                }
            }
        }
        out
    }

    /// The body, header, footer, note or comment a block is in, through any
    /// tables.
    pub fn story(&self, id: BlockId) -> Option<Container> {
        let mut c = self.parent(id)?;
        while let Container::Cell(cell) = c {
            c = self.parent(self.cell_table(cell)?)?;
        }
        Some(c)
    }

    // -----------------------------------------------------------------------
    // Sections, headers and footers

    /// The sections of the body in order; there is always a last one.
    pub fn sections(&self) -> Vec<Section> {
        let mut out = Vec::new();
        if !self.breaks.is_empty() {
            let ends = self.body.iter().filter(|b| self.breaks.contains_key(*b));
            out.extend(ends.map(|b| Section::EndedBy(*b)));
        }
        out.push(Section::Last);
        out
    }

    /// The page setup of a section.
    pub fn section_page(&self, section: Section) -> Option<&PageSetup> {
        match section {
            Section::Last => Some(&self.page),
            Section::EndedBy(b) => self.breaks.get(&b).map(|b| &b.page),
        }
    }

    /// The headers and footers that sections of the body define themselves.
    pub fn headers(&self) -> Vec<HeaderPlace> {
        let sections = self.sections();
        self.headers
            .keys()
            .filter(|p| sections.contains(&p.section))
            .copied()
            .collect()
    }

    /// The header or footer a section uses for `pages`: its own, or that of
    /// the nearest section before it that has one.
    pub fn header_for(
        &self,
        section: Section,
        kind: HeaderKind,
        pages: HeaderPages,
    ) -> Option<HeaderPlace> {
        let sections = self.sections();
        let at = sections.iter().position(|s| *s == section)?;
        sections[..=at]
            .iter()
            .rev()
            .map(|s| HeaderPlace::new(*s, kind, pages))
            .find(|p| self.headers.contains_key(p))
    }

    /// The header or footer to show on a page: `number` is the page's
    /// number and `first` whether it is the first page of `section`.
    /// `None` leaves the space empty.
    pub fn header_on_page(
        &self,
        section: Section,
        kind: HeaderKind,
        first: bool,
        number: u32,
    ) -> Option<HeaderPlace> {
        let pages = if first && self.section_page(section)?.first_page {
            HeaderPages::First
        } else if self.page.even_and_odd && number.is_multiple_of(2) {
            HeaderPages::Even
        } else {
            HeaderPages::Default
        };
        self.header_for(section, kind, pages)
    }

    /// The paragraph that follows `id` in reading order, inside tables too.
    pub fn next_paragraph(&self, id: BlockId) -> Option<BlockId> {
        let order = self.blocks_within(self.story(id)?);
        let at = order.iter().position(|b| *b == id)?;
        order[at + 1..]
            .iter()
            .copied()
            .find(|b| self.paragraph(*b).is_some())
    }

    /// Checks that a position is on a character boundary of a paragraph.
    pub fn check_pos(&self, pos: Pos) -> Result<&Paragraph, DocError> {
        let p = match self.block(pos.block) {
            None => return Err(DocError::NoBlock(pos.block)),
            Some(Block::Paragraph(p)) => p,
            Some(_) => return Err(DocError::NotParagraph(pos.block)),
        };
        if p.text.text.is_char_boundary(pos.offset) {
            Ok(p)
        } else {
            Err(DocError::BadOffset {
                block: pos.block,
                offset: pos.offset,
            })
        }
    }

    // -----------------------------------------------------------------------
    // Effective formatting

    /// A style and those it is based on, the root first. A missing or
    /// circular link ends the chain.
    pub fn style_chain(&self, id: &str) -> Vec<&Style> {
        let mut chain: Vec<&Style> = Vec::new();
        let mut next = Some(id);
        while let Some(id) = next {
            let Some(s) = self.styles.get(id) else { break };
            if chain.iter().any(|c| c.id == s.id) || chain.len() > 64 {
                break;
            }
            chain.push(s);
            next = s.based_on.as_deref();
        }
        chain.reverse();
        chain
    }

    /// The default style of a kind.
    pub fn default_style(&self, kind: StyleKind) -> Option<&Style> {
        self.styles
            .values()
            .find(|s| s.kind == kind && s.is_default)
    }

    fn para_style_id<'a>(&'a self, direct: &'a ParaFormat) -> Option<&'a str> {
        direct
            .style
            .as_deref()
            .filter(|s| self.styles.contains_key(*s))
            .or_else(|| {
                self.default_style(StyleKind::Paragraph)
                    .map(|s| s.id.as_str())
            })
    }

    /// Paragraph formatting after defaults, styles and numbering; the
    /// direct formatting `direct` wins.
    pub fn resolve_para(&self, direct: &ParaFormat) -> ParaFormat {
        let mut f = self.defaults.para.clone();
        if let Some(id) = self.para_style_id(direct) {
            for s in self.style_chain(id) {
                f = f.overlay(&s.para);
            }
        }
        let list = direct.list.or(f.list);
        let level = direct.list_level.or(f.list_level).unwrap_or(0);
        if let Some(l) = list.and_then(|n| self.list_level(n, level)) {
            f = f.overlay(&l.para);
        }
        let mut f = f.overlay(direct);
        if let Some(t) = &f.tabs
            && t.iter().any(|t| t.align == TabAlign::Clear)
        {
            f.tabs = Some(merge_tabs(t, &[]));
        }
        f.style = self.para_style_id(direct).map(str::to_string);
        f.origin = None;
        f
    }

    /// Character formatting after defaults, the paragraph's style, the
    /// character style and `direct`.
    pub fn resolve_char(&self, para: &ParaFormat, direct: &CharFormat) -> CharFormat {
        let mut f = self.defaults.chars.clone();
        if let Some(id) = self.para_style_id(para) {
            for s in self.style_chain(id) {
                f = f.overlay(&s.chars);
            }
        }
        let char_style = direct.style.as_deref().or_else(|| {
            self.default_style(StyleKind::Character)
                .map(|s| s.id.as_str())
        });
        if let Some(id) = char_style {
            for s in self.style_chain(id) {
                f = f.overlay(&s.chars);
            }
        }
        let mut f = f.overlay(direct);
        f.link = direct.link.clone();
        f.origin = None;
        f
    }

    /// The effective formatting of a paragraph.
    pub fn para_format(&self, id: BlockId) -> Option<ParaFormat> {
        let p = self.paragraph(id)?;
        Some(self.resolve_para(&p.format))
    }

    /// The effective formatting of the character at `pos` (of the last
    /// character at the end of the paragraph).
    pub fn char_format(&self, pos: Pos) -> Result<EffectiveChar, DocError> {
        let p = self.check_pos(pos)?;
        let empty = CharFormat::default();
        let direct = p.text.format_at(pos.offset).unwrap_or(&empty);
        let f = self.resolve_char(&p.format, direct);
        Ok(self.effective_char(&f))
    }

    /// Fills in what nothing set, with Word's built-in values, and looks up
    /// theme fonts and colours.
    pub fn effective_char(&self, f: &CharFormat) -> EffectiveChar {
        let font = |r: &Option<FontRef>, fallback: &str| match r {
            Some(FontRef::Name(n)) => n.clone(),
            Some(FontRef::Theme(t)) => self.theme_font(*t).to_string(),
            None => fallback.to_string(),
        };
        let latin = font(&f.font, "Times New Roman");
        EffectiveChar {
            bold: f.bold.unwrap_or(false),
            bold_cs: f.bold_cs.unwrap_or(false),
            italic: f.italic.unwrap_or(false),
            italic_cs: f.italic_cs.unwrap_or(false),
            underline: f.underline.clone().unwrap_or(Underline::None),
            strike: f.strike.unwrap_or(false),
            double_strike: f.double_strike.unwrap_or(false),
            font_east_asia: font(&f.font_east_asia, &latin),
            font_cs: font(&f.font_cs, "Times New Roman"),
            font: latin,
            size: f.size.unwrap_or(20),
            size_cs: f.size_cs.unwrap_or(20),
            color: match &f.color {
                None | Some(Color::Auto) => None,
                Some(c) => Some(self.color_rgb(c)),
            },
            highlight: f.highlight.and_then(Highlight::rgb),
            vertical: f.vertical.unwrap_or(VerticalAlign::Baseline),
            link: f.link.clone(),
        }
    }

    pub fn theme_font(&self, t: ThemeFont) -> &str {
        use ThemeFont::*;
        let (group, which) = match t {
            MajorAscii | MajorHAnsi => (&self.theme.major, 0),
            MajorEastAsia => (&self.theme.major, 1),
            MajorBidi => (&self.theme.major, 2),
            MinorAscii | MinorHAnsi => (&self.theme.minor, 0),
            MinorEastAsia => (&self.theme.minor, 1),
            MinorBidi => (&self.theme.minor, 2),
        };
        match which {
            0 => &group.latin,
            1 => &group.east_asia,
            _ => &group.cs,
        }
    }

    /// 0xRRGGBB of a colour; automatic is black.
    pub fn color_rgb(&self, c: &Color) -> u32 {
        match *c {
            Color::Auto => 0,
            Color::Rgb(v) => v,
            Color::Theme { color, tint, shade } => {
                let base = self.theme.colors[color.slot()];
                if tint.is_none() && shade.is_none() {
                    return base;
                }
                // Word changes the luminance in HSL.
                let (h, s, mut l) = to_hsl(base);
                if let Some(v) = shade {
                    l *= f64::from(v) / 255.0;
                }
                if let Some(v) = tint {
                    let t = f64::from(v) / 255.0;
                    l = l * t + (1.0 - t);
                }
                from_hsl(h, s, l.clamp(0.0, 1.0))
            }
        }
    }

    // -----------------------------------------------------------------------
    // Lists

    /// A level of a list instance, with the instance's overrides.
    pub fn list_level(&self, num: u32, level: u8) -> Option<&Level> {
        let n = self.numbering.nums.get(&num)?;
        self.numbering
            .abstracts
            .get(&n.abstract_id)?
            .levels
            .get(usize::from(level))
    }

    /// The visible list label of every numbered paragraph, such as `2.` or
    /// `•`, computed in one pass in reading order. The body and every
    /// other story count on their own.
    pub fn list_labels(&self) -> HashMap<BlockId, String> {
        let mut out = HashMap::new();
        for story in self.stories() {
            self.label_story(story, &mut out);
        }
        out
    }

    fn label_story(&self, story: Container, out: &mut HashMap<BlockId, String>) {
        let mut counters: HashMap<u32, [Option<u32>; 9]> = HashMap::new();
        let mut seen_nums: std::collections::HashSet<u32> = Default::default();
        for id in self.blocks_within(story) {
            let Some(p) = self.paragraph(id) else {
                continue;
            };
            let f = self.resolve_para(&p.format);
            let (Some(num), level) = (f.list, f.list_level.unwrap_or(0)) else {
                continue;
            };
            let Some(n) = self.numbering.nums.get(&num) else {
                continue;
            };
            let Some(abs) = self.numbering.abstracts.get(&n.abstract_id) else {
                continue;
            };
            let level = usize::from(level.min(8));
            let Some(lvl) = abs.levels.get(level) else {
                continue;
            };
            let c = counters.entry(n.abstract_id).or_insert([None; 9]);
            if seen_nums.insert(num) {
                for (&l, &start) in &n.start_overrides {
                    if let Some(slot) = c.get_mut(usize::from(l)) {
                        // One below the start, so the next use shows it.
                        *slot = Some(start.wrapping_sub(1));
                    }
                }
            }
            c[level] = Some(match c[level] {
                Some(v) => v.wrapping_add(1),
                None => lvl.start,
            });
            for (deeper, slot) in c.iter_mut().enumerate().skip(level + 1) {
                let restart = abs.levels.get(deeper).and_then(|l| l.restart);
                // `restart` counts levels from 1: it restarts after a
                // paragraph at that level or a higher one.
                if restart.is_none_or(|r| r != 0 && level < usize::from(r)) {
                    *slot = None;
                }
            }
            let label = format_label(lvl, c, &abs.levels);
            out.insert(id, label);
        }
    }

    /// The visible list label of one paragraph, if it is in a list.
    pub fn list_label(&self, id: BlockId) -> Option<String> {
        self.list_labels().remove(&id)
    }
}

fn check_level(level: Option<u8>) -> Result<(), DocError> {
    match level {
        Some(l) if l > 8 => Err(DocError::BadLevel(l)),
        _ => Ok(()),
    }
}

/// Hue in degrees, saturation and lightness in 0..=1.
pub(crate) fn to_hsl(rgb: u32) -> (f64, f64, f64) {
    let c = |shift: u32| f64::from((rgb >> shift) & 0xFF) / 255.0;
    let (r, g, b) = (c(16), c(8), c(0));
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d == 0.0 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, s, l)
}

fn from_hsl(h: f64, s: f64, l: f64) -> u32 {
    from_hsl_with(h, s, l, false)
}

/// RGB from HSL; Word truncates each channel, PowerPoint rounds.
pub(crate) fn from_hsl_with(h: f64, s: f64, l: f64, round: bool) -> u32 {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let byte = |v: f64| {
        let v = (v + m) * 255.0;
        let v = if round { v.round() } else { (v + 1e-6).floor() };
        v.clamp(0.0, 255.0) as u32
    };
    (byte(r) << 16) | (byte(g) << 8) | byte(b)
}

/// Character formatting as it shows.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectiveChar {
    pub bold: bool,
    pub bold_cs: bool,
    pub italic: bool,
    pub italic_cs: bool,
    pub underline: Underline,
    pub strike: bool,
    pub double_strike: bool,
    pub font: String,
    pub font_east_asia: String,
    pub font_cs: String,
    /// Half-points.
    pub size: u32,
    pub size_cs: u32,
    /// 0xRRGGBB; `None` is automatic.
    pub color: Option<u32>,
    pub highlight: Option<u32>,
    pub vertical: VerticalAlign,
    pub link: Option<Link>,
}

fn format_label(lvl: &Level, counters: &[Option<u32>; 9], levels: &[Level]) -> String {
    if lvl.format == NumFormat::Bullet {
        return lvl.text.chars().map(bullet_char).collect();
    }
    let mut out = String::new();
    let mut chars = lvl.text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%'
            && let Some(d) = chars.peek().and_then(|d| d.to_digit(10))
            && (1..=9).contains(&d)
        {
            chars.next();
            let i = d as usize - 1;
            let Some(level) = levels.get(i) else { continue };
            let value = counters[i].unwrap_or(level.start);
            let format = if lvl.legal && level.format != NumFormat::None {
                &NumFormat::Decimal
            } else {
                &level.format
            };
            out.push_str(&format_number(value, format));
        } else {
            out.push(c);
        }
    }
    out
}

/// Symbol-font bullets as the Unicode characters they draw.
fn bullet_char(c: char) -> char {
    match c {
        '\u{F0B7}' => '•',
        '\u{F0A7}' => '▪',
        '\u{F0A8}' => '□',
        '\u{F0D8}' => '➢',
        '\u{F0FC}' => '✓',
        '\u{F076}' => '❖',
        '\u{F06E}' => '■',
        '\u{F06F}' => '□',
        c => c,
    }
}

/// A counter value in a numbering format.
pub fn format_number(n: u32, format: &NumFormat) -> String {
    match format {
        NumFormat::Decimal | NumFormat::Other(_) => n.to_string(),
        NumFormat::DecimalZero if n < 10 => format!("0{n}"),
        NumFormat::DecimalZero => n.to_string(),
        NumFormat::UpperRoman => roman(n),
        NumFormat::LowerRoman => roman(n).to_lowercase(),
        NumFormat::UpperLetter => letters(n),
        NumFormat::LowerLetter => letters(n).to_lowercase(),
        NumFormat::Ordinal => {
            let suffix = match (n % 10, n % 100) {
                (_, 11..=13) => "th",
                (1, _) => "st",
                (2, _) => "nd",
                (3, _) => "rd",
                _ => "th",
            };
            format!("{n}{suffix}")
        }
        NumFormat::Devanagari => n
            .to_string()
            .chars()
            .map(|d| char::from_u32(0x0966 + d.to_digit(10).unwrap_or(0)).unwrap_or(d))
            .collect(),
        NumFormat::Bullet | NumFormat::None => String::new(),
    }
}

/// Word's Roman numerals; zero and values above 3999 show as decimals.
fn roman(mut n: u32) -> String {
    if n == 0 || n > 3999 {
        return n.to_string();
    }
    const TABLE: [(u32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut out = String::new();
    for (v, s) in TABLE {
        while n >= v {
            out.push_str(s);
            n -= v;
        }
    }
    out
}

/// Word's letter numbering: A..Z, then AA..ZZ, AAA.. (the letter repeats).
fn letters(n: u32) -> String {
    if n == 0 {
        return String::new();
    }
    let letter = char::from(b'A' + ((n - 1) % 26) as u8);
    let times = ((n - 1) / 26 + 1).min(100) as usize;
    std::iter::repeat_n(letter, times).collect()
}
