//! Headers, footers, page numbers and blank pages.

use super::ParaAlign;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderCommand {
    /// Opens the footer of the page instead of its header, or back.
    Footer(bool),
    /// To the next header that differs, or to the one before.
    Next(bool),
    /// The section shows the header of the one before it.
    Link(bool),
    FirstPage(bool),
    EvenAndOdd(bool),
    /// Twips from the edge of the paper.
    Distance {
        footer: bool,
        distance: i32,
    },
    Number(NumberPlace),
    /// Place in [`NUMBER_FORMATS`].
    Format(usize),
    /// The first page of the section has this number; `None` goes on from
    /// the section before.
    NumberFrom(Option<u32>),
    /// Asks for that number.
    AskNumberFrom,
    RemoveNumbers,
    BlankPage,
}

/// Where a page number goes, and how it is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NumberPlace {
    pub footer: bool,
    pub align: ParaAlign,
    /// Place in [`NUMBER_LOOKS`].
    pub look: usize,
}

/// Page numbers with their names, in the editor's order.
pub const NUMBER_LOOKS: [&str; 5] = ["1", "- 1 -", "Page 1", "Page 1 of 9", "1 / 9"];

/// How page numbers are written, in the app's order.
pub const NUMBER_FORMATS: [&str; 7] = [
    "1, 2, 3",
    "i, ii, iii",
    "I, II, III",
    "a, b, c",
    "A, B, C",
    "१, २, ३",
    "01, 02, 03",
];

/// The numbers of the pages of a section.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Numbering {
    /// Place in [`NUMBER_FORMATS`]; `None` for another.
    pub format: Option<usize>,
    pub from: Option<u32>,
}

/// The pages that the open header or footer is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HeaderPages {
    #[default]
    All,
    First,
    Even,
    /// There is another for even pages.
    Odd,
}

/// The open header or footer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeaderState {
    pub footer: bool,
    pub pages: HeaderPages,
    /// From 1, in a document with several.
    pub section: Option<usize>,
    /// It is that of the section before; `None` in the first.
    pub linked: Option<bool>,
    pub first_page: bool,
    pub even_and_odd: bool,
    /// Header and footer, in twips.
    pub distance: [i32; 2],
    /// There is another before it, and after it.
    pub beside: [bool; 2],
}
