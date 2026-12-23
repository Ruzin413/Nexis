//! Commands of the Data tab of a spreadsheet.

#[derive(Clone, Debug, PartialEq)]
pub enum DataCommand {
    AdvancedFilter,
    TextToColumns,
    FlashFill,
    RemoveDuplicates,
    GoalSeek,
    /// Asks for a file of separated texts and how to read it.
    ImportText,
    /// Puts the numbers of several areas together.
    Consolidate,
    /// Opens the sets of values kept for some cells.
    Scenarios,
    /// Asks for a table of values to work out results for.
    DataTable,
    /// Asks for values over time to continue on a new sheet.
    Forecast,
    /// Puts the selected rows or columns into a group.
    Group,
    Ungroup,
    ClearGroups,
    Subtotal,
    /// Opens the group at the cell.
    ShowDetail,
    HideDetail,
    Look(LookCommand),
}

/// How the selected cells look: what the Home tab has besides the font.
#[derive(Clone, Debug, PartialEq)]
pub enum LookCommand {
    /// One decimal more, or one less.
    Decimals(bool),
    Comma,
    /// An amount of money with this sign, in lakhs and crores if asked.
    Accounting {
        sign: &'static str,
        lakhs: bool,
    },
    Clear(ClearChoice),
    /// Degrees counterclockwise, or letters below each other.
    Turn(Option<i8>),
    /// By its name.
    CellStyle(String),
    /// Opens Format Cells at this page.
    FormatCells(FormatPage),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClearChoice {
    All,
    Formats,
    Contents,
    Notes,
    Links,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatPage {
    Number,
    Alignment,
    Font,
    Border,
    Fill,
    Protection,
}

/// A named style in the list Cell Styles.
#[derive(Clone, Debug, PartialEq)]
pub struct CellStyleShown {
    pub name: String,
    pub fill: Option<u32>,
    pub color: Option<u32>,
    pub bold: bool,
    /// Comes with the file.
    pub own: bool,
}

/// What the buttons for the look of cells show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LookState {
    /// The text of the active cell does not run straight.
    pub turned: bool,
    /// As in [`LookCommand::Turn`].
    pub turn: Option<i8>,
    /// The name of its style.
    pub style: String,
    pub styles: std::sync::Arc<Vec<CellStyleShown>>,
}
