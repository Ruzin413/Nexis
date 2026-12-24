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
mod control;
mod drawing;
mod drawing_special;
mod equation;
mod lists;
mod note_numbers;
mod properties;
mod protect;
mod refs;
mod refs_merge;
mod review;
pub mod script;
mod section;
mod sources;
mod tables;
mod theme;
mod theme_sets;
mod watermark;

pub use control::*;
pub use drawing::*;
pub use drawing_special::*;
pub use equation::*;
pub use lists::*;
pub use note_numbers::*;
pub use properties::*;
pub use protect::*;
pub use refs::{BOOKMARK, Bookmark, FIELD_END, Field, Heading, is_bookmark_name};
pub(crate) use refs::{BookmarkEdge, FieldArgs};
pub use refs_merge::*;
pub(crate) use review::Segment;
pub use review::*;
pub use section::*;
pub use sources::*;
pub use tables::*;
pub use theme::*;
pub use theme_sets::*;
pub use watermark::*;

/// Stands for an inline object in paragraph text.
pub const OBJECT: char = '\u{FFFC}';
/// A line break inside a paragraph.
pub const LINE_BREAK: char = '\n';
/// A page break inside a paragraph.
pub const PAGE_BREAK: char = '\u{C}';
/// A column break inside a paragraph.
pub const COLUMN_BREAK: char = '\u{E}';
/// A line break after which the text goes on below the objects beside it.
pub const WRAP_BREAK: char = '\u{F}';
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
    /// The text of a shape. Like a header it exists while it holds a block.
    Box(BoxId),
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
    #[error("the document is protected")]
    Protected,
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
    #[error("paragraph {0:?} is in no list")]
    NoList(BlockId),
    #[error("there is no object at {0:?}")]
    NoObject(Pos),
    #[error("there is no style {0:?}")]
    NoStyle(String),
    #[error("{0:?} is no name for a style, or another has it")]
    StyleName(String),
    #[error("style {0:?} is Word's own and cannot be renamed or deleted")]
    BuiltinStyle(String),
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
    !matches!(c, '\u{0}'..='\u{8}' | '\u{B}' | '\u{D}' | '\u{10}'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}')
}

/// Whether `c` ends a line, column or page inside a paragraph.
pub fn is_break(c: char) -> bool {
    matches!(c, LINE_BREAK | PAGE_BREAK | COLUMN_BREAK | WRAP_BREAK)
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
    /// A theme colour mixed in light with white or black, as `a:tint` and
    /// `a:shade` do; `left` is what stays of it, in 1000ths of a percent.
    Mixed {
        color: ThemeColor,
        white: bool,
        left: i32,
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
    /// Half-points above the line; negative for below it.
    pub raise: Option<i32>,
    /// Half-points: text of this size and larger moves pairs of letters such
    /// as "To" closer together. 0 for none.
    pub kern: Option<u32>,
    /// Whether letters such as "fi" may join.
    pub ligatures: Option<bool>,
    /// Hundredths of a point added after every letter, or taken away.
    pub spacing: Option<i32>,
    /// The language for spelling, such as "en-US".
    pub language: Option<String>,
    /// The same for complex scripts, such as "ne-NP".
    pub language_cs: Option<String>,
    /// Spelling and grammar leave this text alone.
    pub no_proof: Option<bool>,
    /// All of this text is complex script: also its digits and signs are in
    /// `font_cs`. Without it only the letters of such scripts are.
    pub complex: Option<bool>,
    /// Fancy Text: a gradient, an outline or a shadow of the letters.
    pub look: Option<Arc<crate::slides::LetterLook>>,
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
    Raise(Option<i32>),
    Kern(Option<u32>),
    Ligatures(Option<bool>),
    Spacing(Option<i32>),
    Language(Option<String>),
    LanguageCs(Option<String>),
    NoProof(Option<bool>),
    Complex(Option<bool>),
    /// Comes after a color, which takes the place of a gradient.
    Look(Option<Arc<crate::slides::LetterLook>>),
    Link(Option<Link>),
    Inserted(Option<Arc<Revision>>),
    Deleted(Option<Arc<Revision>>),
    Change(Option<Arc<FormatChange>>),
}

impl CharProp {
    /// The same property with the value it has in `f`.
    pub(crate) fn of(&self, f: &CharFormat) -> CharProp {
        use CharProp as P;
        match self {
            P::Style(_) => P::Style(f.style.clone()),
            P::Bold(_) => P::Bold(f.bold),
            P::BoldCs(_) => P::BoldCs(f.bold_cs),
            P::Italic(_) => P::Italic(f.italic),
            P::ItalicCs(_) => P::ItalicCs(f.italic_cs),
            P::Underline(_) => P::Underline(f.underline.clone()),
            P::Strike(_) => P::Strike(f.strike),
            P::DoubleStrike(_) => P::DoubleStrike(f.double_strike),
            P::Font(_) => P::Font(f.font.clone()),
            P::FontEastAsia(_) => P::FontEastAsia(f.font_east_asia.clone()),
            P::FontCs(_) => P::FontCs(f.font_cs.clone()),
            P::Size(_) => P::Size(f.size),
            P::SizeCs(_) => P::SizeCs(f.size_cs),
            P::Color(_) => P::Color(f.color.clone()),
            P::Highlight(_) => P::Highlight(f.highlight),
            P::Vertical(_) => P::Vertical(f.vertical),
            P::Raise(_) => P::Raise(f.raise),
            P::Kern(_) => P::Kern(f.kern),
            P::Ligatures(_) => P::Ligatures(f.ligatures),
            P::Spacing(_) => P::Spacing(f.spacing),
            P::Language(_) => P::Language(f.language.clone()),
            P::LanguageCs(_) => P::LanguageCs(f.language_cs.clone()),
            P::NoProof(_) => P::NoProof(f.no_proof),
            P::Complex(_) => P::Complex(f.complex),
            P::Look(_) => P::Look(f.look.clone()),
            P::Link(_) => P::Link(f.link.clone()),
            P::Inserted(_) => P::Inserted(f.inserted.clone()),
            P::Deleted(_) => P::Deleted(f.deleted.clone()),
            P::Change(_) => P::Change(f.change.clone()),
        }
    }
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
            P::Color(v) => {
                self.color = v;
                if let Some(look) = self.look.as_mut().filter(|l| l.fill.is_some()) {
                    Arc::make_mut(look).fill = None;
                }
            }
            P::Highlight(v) => self.highlight = v,
            P::Vertical(v) => self.vertical = v,
            P::Raise(v) => self.raise = v,
            P::Kern(v) => self.kern = v,
            P::Ligatures(v) => self.ligatures = v,
            P::Spacing(v) => self.spacing = v,
            P::Language(v) => self.language = v,
            P::LanguageCs(v) => self.language_cs = v,
            P::NoProof(v) => self.no_proof = v,
            P::Complex(v) => self.complex = v,
            P::Look(v) => self.look = v.filter(|l| !l.is_plain()),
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
            raise: pick(&self.raise, &over.raise),
            kern: pick(&self.kern, &over.kern),
            ligatures: pick(&self.ligatures, &over.ligatures),
            spacing: pick(&self.spacing, &over.spacing),
            language: pick(&self.language, &over.language),
            language_cs: pick(&self.language_cs, &over.language_cs),
            no_proof: pick(&self.no_proof, &over.no_proof),
            complex: pick(&self.complex, &over.complex),
            look: pick(&self.look, &over.look),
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
    /// On one page with the paragraph after it.
    pub keep_next: Option<bool>,
    /// All its lines on one page.
    pub keep_lines: Option<bool>,
    pub page_break_before: Option<bool>,
    /// No single first or last line alone on a page; on unless turned off
    /// ([`ParaFormat::avoids_widows`]).
    pub widow_control: Option<bool>,
    /// No space between this paragraph and a neighbour of the same style.
    pub contextual: Option<bool>,
    /// Its lines are left out of the line numbers.
    pub no_line_numbers: Option<bool>,
    /// Its words are not divided at the ends of lines.
    pub no_hyphens: Option<bool>,
    /// The paragraph is a large first letter: it stands beside the lines of
    /// the next paragraph and takes no room of its own.
    pub drop_cap: Option<DropCap>,
    /// Lines around the paragraph. Each side is inherited by itself.
    pub borders: Option<Arc<ParaBorders>>,
    /// The colour behind the paragraph; [`Color::Auto`] is none, though the
    /// style has one.
    pub shading: Option<Color>,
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

/// A large letter at the start of a paragraph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DropCap {
    /// Beside the text in the margin, not in the text.
    pub in_margin: bool,
    /// How many lines it is high, 1 to 10.
    pub lines: u8,
    /// Room between the letter and the text.
    pub gap: Twips,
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
    KeepNext(Option<bool>),
    KeepLines(Option<bool>),
    PageBreakBefore(Option<bool>),
    WidowControl(Option<bool>),
    Contextual(Option<bool>),
    NoLineNumbers(Option<bool>),
    NoHyphens(Option<bool>),
    DropCap(Option<DropCap>),
    Borders(Option<Arc<ParaBorders>>),
    Shading(Option<Color>),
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
            P::KeepNext(_) => P::KeepNext(f.keep_next),
            P::KeepLines(_) => P::KeepLines(f.keep_lines),
            P::PageBreakBefore(_) => P::PageBreakBefore(f.page_break_before),
            P::WidowControl(_) => P::WidowControl(f.widow_control),
            P::Contextual(_) => P::Contextual(f.contextual),
            P::NoLineNumbers(_) => P::NoLineNumbers(f.no_line_numbers),
            P::NoHyphens(_) => P::NoHyphens(f.no_hyphens),
            P::DropCap(_) => P::DropCap(f.drop_cap),
            P::Borders(_) => P::Borders(f.borders.clone()),
            P::Shading(_) => P::Shading(f.shading.clone()),
            P::Mark(_) => P::Mark(f.mark.clone()),
            P::Change(_) => P::Change(f.change.clone()),
            P::Comment(_) => P::Comment(f.comment.clone()),
            P::Section(_) => P::Section(None),
        }
    }
}

impl ParaFormat {
    /// Whether single lines are kept from standing alone, as they are by
    /// default. For the resolved format of a paragraph.
    pub fn avoids_widows(&self) -> bool {
        self.widow_control != Some(false)
    }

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
            P::KeepNext(v) => self.keep_next = v,
            P::KeepLines(v) => self.keep_lines = v,
            P::PageBreakBefore(v) => self.page_break_before = v,
            P::WidowControl(v) => self.widow_control = v,
            P::Contextual(v) => self.contextual = v,
            P::NoLineNumbers(v) => self.no_line_numbers = v,
            P::NoHyphens(v) => self.no_hyphens = v,
            P::DropCap(v) => self.drop_cap = v,
            P::Borders(v) => self.borders = v,
            P::Shading(v) => self.shading = v,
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
            keep_next: pick(&self.keep_next, &over.keep_next),
            keep_lines: pick(&self.keep_lines, &over.keep_lines),
            page_break_before: pick(&self.page_break_before, &over.page_break_before),
            widow_control: pick(&self.widow_control, &over.widow_control),
            contextual: pick(&self.contextual, &over.contextual),
            no_line_numbers: pick(&self.no_line_numbers, &over.no_line_numbers),
            no_hyphens: pick(&self.no_hyphens, &over.no_hyphens),
            drop_cap: pick(&self.drop_cap, &over.drop_cap),
            borders: match (&self.borders, &over.borders) {
                (Some(a), Some(b)) => Some(Arc::new(a.overlay(b))),
                (a, b) => pick(a, b),
            },
            shading: pick(&self.shading, &over.shading),
            mark: self.mark.clone(),
            change: self.change.clone(),
            comment: self.comment.clone(),
            origin: self.origin.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// Inline content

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
    Shape(Shape),
    /// A field of a form.
    Control(Control),
    /// Text behind the page; takes no room in the text.
    Watermark(Watermark),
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
            _ => None,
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
    /// Offered in the gallery of styles (Word's `qFormat`).
    pub in_gallery: bool,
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
            in_gallery: false,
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
    /// How the numbers of the section's pages are written.
    pub number_format: PageNumbers,
    pub borders: PageBorders,
    pub line_numbers: Option<LineNumbers>,
    /// The colour of the paper on the screen, 0xRRGGBB; Word prints it only
    /// when asked to. This holds for the whole document: only the value in
    /// [`Doc::page`] counts.
    pub background: Option<u32>,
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
            number_format: PageNumbers::default(),
            borders: PageBorders::default(),
            line_numbers: None,
            background: None,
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
            && self.borders.is_valid()
            && self.line_numbers.is_none_or(|n| n.is_valid())
            && self.background.is_none_or(|c| c <= 0xFF_FFFF)
    }
}

impl Default for PageSetup {
    fn default() -> Self {
        PageSetup::a4()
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

/// The blocks of a document by id. Copies of a document share those that
/// none of them changed: a request to the AI and what it proposes take
/// several copies, of documents with thousands of paragraphs.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Nodes(HashMap<BlockId, Arc<Node>>);

impl Nodes {
    pub fn get(&self, id: &BlockId) -> Option<&Node> {
        self.0.get(id).map(|n| &**n)
    }

    /// To change it: other copies keep theirs.
    pub fn get_mut(&mut self, id: &BlockId) -> Option<&mut Node> {
        self.0.get_mut(id).map(Arc::make_mut)
    }

    pub fn insert(&mut self, id: BlockId, node: Node) {
        self.0.insert(id, Arc::new(node));
    }

    pub fn remove(&mut self, id: &BlockId) -> Option<Node> {
        self.0.remove(id).map(Arc::unwrap_or_clone)
    }

    pub fn contains_key(&self, id: &BlockId) -> bool {
        self.0.contains_key(id)
    }

    pub fn values(&self) -> impl Iterator<Item = &Node> {
        self.0.values().map(|n| &**n)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    #[cfg(test)]
    pub fn is_shared(&self, other: &Nodes, id: &BlockId) -> bool {
        let both = self.0.get(id).zip(other.0.get(id));
        both.is_some_and(|(a, b)| Arc::ptr_eq(a, b))
    }
}

/// A formatted document. See the module notes.
#[derive(Clone, Debug, Default)]
pub struct Doc {
    pub(crate) nodes: Nodes,
    pub(crate) body: Vec<BlockId>,
    /// The table each cell belongs to.
    pub(crate) cells: HashMap<CellId, BlockId>,
    /// The blocks of each header and footer; never an empty list.
    pub(crate) headers: BTreeMap<HeaderPlace, Vec<BlockId>>,
    /// The blocks of each note and comment; never an empty list.
    pub(crate) notes: BTreeMap<NoteId, Vec<BlockId>>,
    pub(crate) comments: BTreeMap<CommentId, Vec<BlockId>>,
    /// The blocks of each text box; never an empty list.
    pub(crate) boxes: BTreeMap<BoxId, Vec<BlockId>>,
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
    pub hyphenation: Hyphenation,
    pub note_numbers: NoteSetup,
    /// What the text cites or could cite.
    pub sources: Vec<Source>,
    pub cite_style: CiteStyle,
    /// The list of people this is written to, and which of them.
    pub mail_merge: Option<Arc<MailMerge>>,
    /// The space after a paragraph and the space before the next one are
    /// added up; otherwise the larger one counts. Files by Word say this.
    pub adds_spacing: bool,
    /// The version of Word whose layout the file asks for, as it says: 15
    /// for 2013 and later, 14 for 2010. See [`Doc::word_version`].
    pub compat_mode: Option<u8>,
    /// What people may change. This is no operation: undo must not end it.
    pub protection: Option<Protection>,
    /// Whether changes are tracked, as the file says.
    pub tracking: bool,
    /// Title, author, comments and so on.
    pub properties: Properties,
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
            && self.boxes == other.boxes
            && self.breaks == other.breaks
            && self.stays == other.stays
            && self.defaults == other.defaults
            && self.styles == other.styles
            && self.numbering == other.numbering
            && self.page == other.page
            && self.theme == other.theme
            && self.hyphenation == other.hyphenation
            && self.note_numbers == other.note_numbers
            && self.sources == other.sources
            && self.cite_style == other.cite_style
            && self.mail_merge == other.mail_merge
            && self.adds_spacing == other.adds_spacing
            && self.compat_mode == other.compat_mode
            && self.protection == other.protection
            && self.tracking == other.tracking
            && self.properties == other.properties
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

    /// The version of Word whose layout the file asks for. A file that says
    /// nothing is one of Word 2007. Below 15, Word calls it a file in
    /// compatibility mode.
    pub fn word_version(&self) -> u8 {
        self.compat_mode.unwrap_or(12)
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

    /// Lets every id handed out from now on be above `id`.
    pub fn keep_ids_below(&mut self, id: u64) {
        self.next_id = self.next_id.max(id);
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
            Container::Body | Container::Note(_) | Container::Comment(_) | Container::Box(_) => {
                Ok(())
            }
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
                        && let Some(lost) = i.keys().find(|k| !self.media.contains_key(*k))
                    {
                        return Err(DocError::NoMedia(lost.into()));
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
            Container::Box(id) => self.boxes.get(&id).map(Vec::as_slice),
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
            Container::Box(id) => Some(self.boxes.entry(id).or_default()),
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
            Container::Box(id) => drop(self.boxes.remove(&id)),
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
            raise: f.raise.unwrap_or(0),
            // Word joins and kerns no letters unless it is asked to.
            kern: f.kern.unwrap_or(0),
            ligatures: f.ligatures.unwrap_or(false),
            spacing: f.spacing.unwrap_or(0),
            complex: f.complex.unwrap_or(false),
            look: f.look.clone(),
            link: f.link.clone(),
        }
    }

    pub fn theme_font(&self, t: ThemeFont) -> &str {
        self.theme.font(t)
    }

    /// 0xRRGGBB of a colour; automatic is black.
    pub fn color_rgb(&self, c: &Color) -> u32 {
        self.theme.color_rgb(c)
    }
}

fn check_level(level: Option<u8>) -> Result<(), DocError> {
    match level {
        Some(l) if l > 8 => Err(DocError::BadLevel(l)),
        _ => Ok(()),
    }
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
    /// Half-points above the line.
    pub raise: i32,
    /// See [`CharFormat::kern`].
    pub kern: u32,
    pub ligatures: bool,
    /// See [`CharFormat::spacing`].
    pub spacing: i32,
    /// See [`CharFormat::complex`].
    pub complex: bool,
    pub look: Option<Arc<crate::slides::LetterLook>>,
    pub link: Option<Link>,
}
