//! What the two tabs of a selected table do.

use std::rc::Rc;

use crate::colors::Paint;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SlideTableCommand {
    /// A style by its id; `None` is no style.
    Style(Option<&'static str>),
    /// Turns a part of the style on or off, by its place in
    /// [`SLIDE_TABLE_PARTS`].
    Part(usize),
    Fill(Paint),
    Borders(SlideCellLines),
    /// How the next borders are drawn.
    PenColor(Paint),
    /// Points.
    PenWidth(f32),
    PenDash(&'static str),
    /// Fill and lines as the style has them.
    ClearCells,
    Merge,
    AskSplit,
    /// Points.
    RowHeight(f64),
    ColumnWidth(f64),
    EvenRows,
    EvenColumns,
    /// Points left and right, then above and below.
    Margins(f64, f64),
    Select(SlideTablePick),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideCellLines {
    None,
    All,
    Outside,
    Inside,
    Top,
    Bottom,
    Left,
    Right,
    InsideAcross,
    InsideDown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideTablePick {
    Table,
    Rows,
    Columns,
}

/// The parts of a style with their names in files.
pub const SLIDE_TABLE_PARTS: [(&str, &str); 6] = [
    ("firstRow", "Header Row"),
    ("lastRow", "Total Row"),
    ("bandRow", "Banded Rows"),
    ("firstCol", "First Column"),
    ("lastCol", "Last Column"),
    ("bandCol", "Banded Columns"),
];

/// A small table in one of the styles: 5 rows of 4 cells. Colors are
/// 0xRRGGBB.
#[derive(Clone, Debug, PartialEq)]
pub struct SlideTableLook {
    pub id: &'static str,
    pub name: String,
    pub back: Option<u32>,
    pub fills: [[Option<u32>; 4]; 5],
    pub words: [[u32; 4]; 5],
    /// Lines above each row and below the last.
    pub across: [[Option<u32>; 4]; 6],
    /// Lines before each column and after the last.
    pub down: [[Option<u32>; 5]; 5],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlideTableState {
    pub looks: Rc<Vec<SlideTableLook>>,
    pub style: Option<String>,
    pub parts: [bool; 6],
    /// 0xRRGGBB
    pub fill: Option<u32>,
    /// Points.
    pub row_height: f64,
    pub column_width: f64,
    pub can_merge: bool,
    pub can_split: bool,
    pub pen_color: u32,
    pub pen_width: f32,
    pub pen_dash: &'static str,
}
