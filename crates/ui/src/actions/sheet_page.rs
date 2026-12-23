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
    /// Goes to the header, or the footer, of the page to type there.
    HeaderFooter,
    TypeHeader {
        footer: bool,
    },
    /// Opens the fields of all headers and footers.
    AllHeaders,
    /// Puts something into the header at the caret.
    HeaderField(HeaderField),
    /// One of [`HEADER_PRESETS`].
    HeaderPreset(usize),
    /// Lets the user choose a picture for the header.
    HeaderPicture,
    HeaderOption(HeaderSwitch, bool),
    CloseHeader,
    View(SheetPageView),
    /// Gives the workbook a theme, or a part of one.
    Design(SheetDesign),
    /// Shows it while the mouse is on its entry; `None` ends that.
    TryDesign(Option<SheetDesign>),
    /// Takes the theme of a file, or writes one.
    BrowseTheme,
    SaveTheme,
}

/// A theme by its place in the lists that documents have too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetDesign {
    Theme(usize),
    Colors(usize),
    Fonts(usize),
    Effects(usize),
}

/// The places of what the workbook has now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SheetDesignState {
    pub theme: Option<usize>,
    pub colors: Option<usize>,
    pub fonts: Option<usize>,
    pub effects: Option<usize>,
    /// Fill and line of the shapes that show effects.
    pub sample: [u32; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SheetPageView {
    #[default]
    Normal,
    PageBreaks,
    PageLayout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderField {
    Page,
    Pages,
    Date,
    Time,
    Folder,
    File,
    Sheet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderSwitch {
    FirstPage,
    EvenAndOdd,
    ScaleWithSheet,
    AlignWithMargins,
}

/// Whole headers offered, in the order the sheet has them.
pub const HEADER_PRESETS: [&str; 8] = [
    "Nothing",
    "Page 1",
    "Page 1 of 9",
    "Name of the sheet",
    "Name of the file",
    "Folder and file",
    "Sheet, and page at the right",
    "Date, file and page",
];

/// The header or footer that is typed on a page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SheetHeaderState {
    pub footer: bool,
    /// Which pages it is for, such as "First page"; empty for all.
    pub pages: &'static str,
    pub first_page: bool,
    pub even_and_odd: bool,
    pub scales: bool,
    pub aligned: bool,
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
    pub header: Option<SheetHeaderState>,
    pub design: SheetDesignState,
}
