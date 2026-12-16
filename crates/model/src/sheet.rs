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
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Sheet {
    pub name: String,
    pub cells: BTreeMap<CellRef, Cell>,
    /// Only widths that differ from the default, in characters.
    pub col_widths: BTreeMap<u32, f64>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Workbook {
    pub sheets: Vec<Sheet>,
    /// Entry 0 is the default style.
    pub styles: Vec<Style>,
    /// Dates count from 1904 instead of 1900.
    pub date1904: bool,
}
