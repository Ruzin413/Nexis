//! Formats and sorting on the Home tab that only Word has.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HomeCommand {
    /// The formats that all programs have, as ones that can be shown on the
    /// page before they are chosen.
    Font(&'static str),
    /// Half points.
    Size(u16),
    Color(Option<u32>),
    Highlight(Option<u32>),
    /// Percent of a line.
    LineSpacing(u16),
    /// Before and after, in points.
    ParaSpacing(u16, u16),
    Underline(Option<TextUnderline>),
    Case(TextCase),
    /// Above the line, or else below it.
    Raise(bool),
    /// Takes all formats away.
    Clear,
    /// Shows spaces, tabs and the ends of paragraphs.
    Symbols,
    Sort {
        numbers: bool,
        falling: bool,
    },
    /// What was copied, as plain text.
    PasteText,
    SelectAll,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextUnderline {
    Single,
    Double,
    Thick,
    Dotted,
    Dashed,
    Wave,
    /// Not under the spaces between words.
    Words,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextCase {
    Sentence,
    Lower,
    Upper,
    Words,
    Swap,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HomeState {
    /// Above the line or below it.
    pub raised: Option<bool>,
    pub highlight: Option<u32>,
    pub symbols: bool,
    /// Several paragraphs are selected that can change places.
    pub can_sort: bool,
}
