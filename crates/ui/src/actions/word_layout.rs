//! Page setup, columns, line numbers, hyphenation and the space around
//! paragraphs, on the Layout tab.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutCommand {
    /// Twips, upright; `whole` for the whole document instead of the
    /// caret's section.
    Paper {
        size: (i32, i32),
        whole: bool,
    },
    Landscape {
        on: bool,
        whole: bool,
    },
    /// Top, bottom, left and right in twips.
    Margins {
        sides: [i32; 4],
        whole: bool,
    },
    Columns {
        kind: ColumnKind,
        whole: bool,
    },
    Section(SectionBreak),
    ColumnBreak,
    /// The text goes on below the objects beside it.
    WrapBreak,
    /// `None`: no numbers.
    LineNumbers {
        count: Option<LineCount>,
        whole: bool,
    },
    /// The selected paragraphs have none.
    LeaveOutLineNumbers(bool),
    Hyphenate(bool),
    SoftHyphen,
    /// Twips; what is `None` stays.
    Space(ParaSpace),
    Dialog(LayoutDialog),
}

/// What the tab of the outline does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutlineCommand {
    /// A heading of this level, or text.
    Level(Option<u8>),
    /// One level deeper, or higher.
    Shift(bool),
    /// Below the next paragraph, or above the one before.
    Move(bool),
    /// Folds away what is under the heading, or shows it.
    Fold(bool),
    /// Shows the headings down to this level only, or everything.
    Show(Option<u8>),
}

/// How the text is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextView {
    /// Screens to read, without changing anything.
    Read,
    /// Sheets of paper, as printed.
    #[default]
    Print,
    /// As wide as the window, without pages.
    Web,
    /// The lines as printed, without paper.
    Draft,
    /// Headings with what is under them, as far in as their level.
    Outline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutDialog {
    /// Margins, paper, and where headers are, opened at one of its pages.
    Page(usize),
    Columns,
    LineNumbers,
    Hyphenation,
    Paragraph,
    /// Lines around paragraphs and the colour behind them.
    Borders,
}

/// Where a new section starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionBreak {
    NextPage,
    /// On the same page.
    Continuous,
    EvenPage,
    OddPage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnKind {
    One,
    Two,
    Three,
    /// Two, the left one narrow.
    Left,
    Right,
}

/// Where the numbers of lines begin again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineCount {
    EveryPage,
    EverySection,
    GoesOn,
}

/// Indents and spaces of the selected paragraphs, in twips.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ParaSpace {
    pub left: Option<i32>,
    pub right: Option<i32>,
    pub before: Option<i32>,
    pub after: Option<i32>,
}

/// What the Layout tab shows as chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayoutState {
    /// The document has more than one section.
    pub sections: bool,
    /// `None`: others than those of the list.
    pub columns: Option<ColumnKind>,
    pub lines: Option<LineCount>,
    /// They begin with another number than 1, or not every line has one.
    pub own_lines: bool,
    pub lines_left_out: bool,
    pub hyphens: bool,
    /// `None` where the selected paragraphs differ.
    pub space: ParaSpace,
}
