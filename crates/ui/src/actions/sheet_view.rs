//! Commands of the View tab of a spreadsheet.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetViewCommand {
    Gridlines,
    Headings,
    FormulaBar,
    /// Percent.
    Zoom(u16),
    ZoomIn,
    ZoomOut,
    ZoomToSelection,
    Split,
}

/// What the ribbon shows as on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SheetViewState {
    pub gridlines: bool,
    pub headings: bool,
    pub formula_bar: bool,
    /// Percent.
    pub zoom: u16,
    pub split: bool,
}

impl Default for SheetViewState {
    fn default() -> Self {
        Self {
            gridlines: true,
            headings: true,
            formula_bar: true,
            zoom: 100,
            split: false,
        }
    }
}
