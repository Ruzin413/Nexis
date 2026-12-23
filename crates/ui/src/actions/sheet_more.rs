//! Links, symbols, sparklines, protection and the checks of a workbook: what
//! the ribbon asks for, and what it shows of the active cell.

use gpui::SharedString;

use crate::colors::Paint;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SheetMoreCommand {
    /// Asks where the selected cells or objects lead.
    Link,
    RemoveLink,
    /// Types a symbol into the active cell.
    Symbol(SharedString),
    Spark(SparkCommand),
    Protect(ProtectCommand),
    /// Writes a comment, or a reply when the cell has one.
    WriteComment,
    DeleteComments,
    NextComment {
        back: bool,
    },
    Review(SheetReview),
}

/// The checks of a workbook, and what shows of its notes and comments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetReview {
    /// Opens the spelling beside the sheet, or goes to the next mistake.
    Spelling,
    Thesaurus,
    /// How many cells, formulas and tables there are.
    Statistics,
    Accessibility,
    /// The list of all comments beside the sheet.
    Comments,
    /// All notes of the sheet over the cells.
    AllNotes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SparkLook {
    Line,
    Column,
    WinLoss,
}

/// What of a sparkline has a color of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SparkPart {
    High,
    Low,
    Negative,
    First,
    Last,
    /// All points of a line.
    Points,
    /// The line or the columns.
    Series,
    Axis,
}

impl SparkPart {
    /// The ones that show only when asked for.
    pub const MARKS: [SparkPart; 6] = [
        SparkPart::High,
        SparkPart::Low,
        SparkPart::Negative,
        SparkPart::First,
        SparkPart::Last,
        SparkPart::Points,
    ];

    pub const ALL: [SparkPart; 8] = [
        SparkPart::High,
        SparkPart::Low,
        SparkPart::Negative,
        SparkPart::First,
        SparkPart::Last,
        SparkPart::Points,
        SparkPart::Series,
        SparkPart::Axis,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SparkCommand {
    /// Asks for the values and the cells of new ones.
    Insert(SparkLook),
    /// Asks which cells the selected ones show.
    Data,
    /// The ends of the axis, dates, empty and hidden cells.
    Axis,
    Look(SparkLook),
    Mark(SparkPart, bool),
    Color(SparkPart, Paint),
    /// Width of the line in eighths of a point.
    Weight(u16),
    Group(bool),
    Clear {
        groups: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtectCommand {
    Sheet,
    Book,
    EditRanges,
    /// Whether the selected cells are locked while the sheet is protected.
    LockCells,
    HideFormulas,
}

/// The sparklines of the active cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SheetSpark {
    pub look: SparkLook,
    /// By the places in [`SparkPart::MARKS`].
    pub marks: [bool; 6],
    /// 0xRRGGBB, by the places in [`SparkPart::ALL`].
    pub colors: [u32; 8],
    /// Eighths of a point.
    pub weight: u16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SheetMore {
    /// The active cell or the selected object has a link.
    pub link: bool,
    /// The active cell has a comment that can be answered.
    pub comment: bool,
    pub sheet_protected: bool,
    pub book_protected: bool,
    /// The panes beside the sheet.
    pub spelling: bool,
    pub accessibility: bool,
    pub comments: bool,
    pub all_notes: bool,
    pub locked: bool,
    pub formula_hidden: bool,
    pub spark: Option<SheetSpark>,
    /// The colors of the workbook's theme.
    pub theme: [u32; 12],
}
