//! Spreadsheet model. Rows and columns are zero-based.

use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CellRef {
    pub row: u32,
    pub col: u32,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub enum CellValue {
    #[default]
    Empty,
    Number(f64),
    Text(String),
    Bool(bool),
    /// Excel error text, such as `#DIV/0!`.
    Error(String),
}

/// Index into `Workbook::styles`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct StyleId(pub u32);

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Cell {
    pub value: CellValue,
    /// Without the leading `=`. `value` then holds the last result.
    pub formula: Option<String>,
    pub style: StyleId,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Style {
    /// Excel number format code, such as `0.00` or `yyyy-mm-dd`.
    pub number_format: String,
    pub bold: bool,
    pub italic: bool,
    /// 0xRRGGBB
    pub font_color: Option<u32>,
    pub fill_color: Option<u32>,
    /// `None` is the workbook's default font, the one of style 0.
    pub font_name: Option<String>,
    /// Points; `None` is the size of the workbook's default font.
    pub font_size: Option<f64>,
    pub underline: bool,
    pub strike: bool,
    pub h_align: HAlign,
    pub v_align: VAlign,
    /// Breaks text into lines that fit the cell.
    pub wrap: bool,
    pub borders: Borders,
}

/// The font of a workbook whose style 0 names none.
pub const DEFAULT_FONT_NAME: &str = "Calibri";
pub const DEFAULT_FONT_SIZE: f64 = 11.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum HAlign {
    /// Text left, numbers right, logical values and errors centred.
    #[default]
    General,
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum VAlign {
    Top,
    Center,
    #[default]
    Bottom,
}

/// The lines around a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Borders {
    pub left: Option<Border>,
    pub right: Option<Border>,
    pub top: Option<Border>,
    pub bottom: Option<Border>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Border {
    pub line: BorderLine,
    /// 0xRRGGBB; `None` is automatic, black.
    pub color: Option<u32>,
}

/// The line styles Excel offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum BorderLine {
    #[default]
    Thin,
    Medium,
    Thick,
    Double,
    Hair,
    Dotted,
    Dashed,
    MediumDashed,
    DashDot,
    MediumDashDot,
    DashDotDot,
    MediumDashDotDot,
    SlantDashDot,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Sheet {
    pub name: String,
    pub cells: BTreeMap<CellRef, Cell>,
    /// Only widths that differ from the default, in characters.
    pub col_widths: BTreeMap<u32, f64>,
    /// Formats of whole columns, for cells that are not in `cells`.
    pub col_styles: BTreeMap<u32, StyleId>,
    /// Formats of whole rows. They win over `col_styles`.
    pub row_styles: BTreeMap<u32, StyleId>,
}

impl Sheet {
    /// The style of a cell at `at` that is not in `cells`.
    pub fn band_style(&self, at: CellRef) -> StyleId {
        self.row_styles
            .get(&at.row)
            .or_else(|| self.col_styles.get(&at.col))
            .copied()
            .unwrap_or_default()
    }

    /// The style of the cell at `at`, whether it exists or not.
    pub fn style_at(&self, at: CellRef) -> StyleId {
        self.cells
            .get(&at)
            .map_or_else(|| self.band_style(at), |c| c.style)
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Workbook {
    pub sheets: Vec<Sheet>,
    /// Entry 0 is the default style.
    pub styles: Vec<Style>,
    /// Dates count from 1904 instead of 1900.
    pub date1904: bool,
}
