//! Commands of the Page Layout tab of a spreadsheet, and what it shows.

/// What the tab does. All but the views change how the sheet
/// goes on paper.
#[derive(Clone, Debug, PartialEq)]
pub enum PageCommand {
    /// Left, right, top, bottom, header and footer in inches.
    Margins([f64; 6]),
    /// Opens the fields for margins of one's own and for centring.
    OpenMargins,
    Landscape(bool),
    /// A paper by its number in Windows, such as 9 for A4.
    Paper(u16),
    /// Percent.
    Scale(u16),
    /// Shrinks the sheet to so many pages side by side; 0 is any number.
    FitWide(u16),
    FitTall(u16),
    /// The selected cells become the print area, or a part of it.
    SetPrintArea,
    AddPrintArea,
    ClearPrintArea,
    InsertBreak,
    RemoveBreak,
    ResetBreaks,
    /// The selected rows or columns are repeated on every page.
    TitleRows,
    TitleColumns,
    ClearTitles,
    /// Opens the fields with the rows and columns to repeat.
    OpenTitles,
    /// Lines and headings on paper.
    PrintGridlines(bool),
    PrintHeadings(bool),
    /// Lets the user choose a picture to show behind the cells.
    Background,
    RemoveBackground,
    /// Opens the fields for headers and footers.
    HeaderFooter,
    View(SheetPageView),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SheetPageView {
    #[default]
    Normal,
    PageBreaks,
    PageLayout,
}

/// What the Page Layout tab shows about the sheet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageState {
    pub margins: [f64; 6],
    pub landscape: bool,
    /// The number of the paper; 0 is one of its own size.
    pub paper: u16,
    pub paper_name: &'static str,
    /// Percent, the one that is used.
    pub scale: u16,
    /// Pages to shrink to; `None` when the scale is given.
    pub fit: Option<(u16, u16)>,
    pub gridlines: bool,
    pub headings: bool,
    pub background: bool,
    pub print_area: bool,
    pub titles: bool,
    /// Whether some break was set by hand, and whether one is at the cell.
    pub breaks: bool,
    pub break_here: bool,
    pub view: SheetPageView,
}
