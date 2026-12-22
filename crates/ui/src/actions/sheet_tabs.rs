//! Commands for whole sheets, which the tabs at the bottom have as well.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetTabCommand {
    Insert,
    Delete,
    Rename,
    Duplicate,
    /// Opens the dialog that moves or copies the sheet.
    Place,
    Hide,
    /// Opens the list of hidden sheets.
    Unhide,
    /// 0xRRGGBB, or `None` for no color.
    Color(Option<u32>),
}

/// What can be done with the sheet shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SheetTabState {
    /// Other sheets show, so this one can go.
    pub others: bool,
    /// There are hidden sheets.
    pub hidden: bool,
    pub color: Option<u32>,
    /// The colors to choose from, by name.
    pub colors: &'static [(u32, &'static str)],
}
