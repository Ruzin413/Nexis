//! Cell values, error values and cell addresses.

use std::fmt;

/// Rows in a sheet, as in Excel.
pub const MAX_ROWS: u32 = 1_048_576;
/// Columns in a sheet (A to XFD), as in Excel.
pub const MAX_COLS: u32 = 16_384;

/// An Excel error value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ErrorKind {
    Null,
    Div0,
    Value,
    Ref,
    Name,
    Num,
    NA,
    Spill,
    Calc,
    GettingData,
}

impl ErrorKind {
    pub const ALL: [ErrorKind; 10] = [
        ErrorKind::Null,
        ErrorKind::Div0,
        ErrorKind::Value,
        ErrorKind::Ref,
        ErrorKind::Name,
        ErrorKind::Num,
        ErrorKind::NA,
        ErrorKind::Spill,
        ErrorKind::Calc,
        ErrorKind::GettingData,
    ];

    /// The literal as Excel writes it, such as `#DIV/0!`.
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorKind::Null => "#NULL!",
            ErrorKind::Div0 => "#DIV/0!",
            ErrorKind::Value => "#VALUE!",
            ErrorKind::Ref => "#REF!",
            ErrorKind::Name => "#NAME?",
            ErrorKind::Num => "#NUM!",
            ErrorKind::NA => "#N/A",
            ErrorKind::Spill => "#SPILL!",
            ErrorKind::Calc => "#CALC!",
            ErrorKind::GettingData => "#GETTING_DATA",
        }
    }

    /// Reads an error literal, ignoring ASCII case.
    pub fn from_literal(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|e| e.as_str().eq_ignore_ascii_case(text))
    }
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The value of a cell or of a formula.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Value {
    #[default]
    Blank,
    Number(f64),
    Text(String),
    Bool(bool),
    Error(ErrorKind),
}

impl From<f64> for Value {
    fn from(n: f64) -> Self {
        Value::Number(n)
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::Text(s.to_string())
    }
}

impl From<String> for Value {
    fn from(s: String) -> Self {
        Value::Text(s)
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Bool(b)
    }
}

impl From<ErrorKind> for Value {
    fn from(e: ErrorKind) -> Self {
        Value::Error(e)
    }
}

/// A cell: sheet by index, zero-based row and column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CellAddr {
    pub sheet: u32,
    pub row: u32,
    pub col: u32,
}

impl CellAddr {
    pub fn new(sheet: u32, row: u32, col: u32) -> Self {
        CellAddr { sheet, row, col }
    }
}

/// A rectangle of cells on one sheet, bounds inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Area {
    pub sheet: u32,
    pub first_row: u32,
    pub first_col: u32,
    pub last_row: u32,
    pub last_col: u32,
}

impl Area {
    pub fn cell(addr: CellAddr) -> Self {
        Area {
            sheet: addr.sheet,
            first_row: addr.row,
            first_col: addr.col,
            last_row: addr.row,
            last_col: addr.col,
        }
    }

    pub fn rows(&self) -> u32 {
        self.last_row - self.first_row + 1
    }

    pub fn cols(&self) -> u32 {
        self.last_col - self.first_col + 1
    }

    pub fn contains(&self, addr: CellAddr) -> bool {
        addr.sheet == self.sheet
            && (self.first_row..=self.last_row).contains(&addr.row)
            && (self.first_col..=self.last_col).contains(&addr.col)
    }

    /// True if the areas share a cell.
    pub fn intersects(&self, other: &Area) -> bool {
        self.sheet == other.sheet
            && self.first_row <= other.last_row
            && other.first_row <= self.last_row
            && self.first_col <= other.last_col
            && other.first_col <= self.last_col
    }

    /// How many cells the area has.
    pub fn count(&self) -> u64 {
        u64::from(self.rows()) * u64::from(self.cols())
    }

    /// The smallest area holding both, on the sheet of the first.
    pub(crate) fn hull(&self, other: &Area) -> Area {
        Area {
            sheet: self.sheet,
            first_row: self.first_row.min(other.first_row),
            first_col: self.first_col.min(other.first_col),
            last_row: self.last_row.max(other.last_row),
            last_col: self.last_col.max(other.last_col),
        }
    }

    /// The cell at an offset from the top-left corner.
    pub fn at(&self, row_offset: u32, col_offset: u32) -> CellAddr {
        CellAddr {
            sheet: self.sheet,
            row: self.first_row + row_offset,
            col: self.first_col + col_offset,
        }
    }
}

/// Column letters for a zero-based column: 0 is `A`, 26 is `AA`.
pub fn column_name(col: u32) -> String {
    let mut n = u64::from(col) + 1;
    let mut letters = Vec::new();
    while n > 0 {
        let r = ((n - 1) % 26) as u8;
        letters.push(char::from(b'A' + r));
        n = (n - 1) / 26;
    }
    letters.iter().rev().collect()
}

/// Zero-based column for letters such as `xfd`; `None` past XFD.
pub fn parse_column(letters: &str) -> Option<u32> {
    if letters.is_empty() || letters.len() > 3 || !letters.bytes().all(|b| b.is_ascii_alphabetic())
    {
        return None;
    }
    let n = letters.bytes().fold(0u32, |n, b| {
        n * 26 + u32::from(b.to_ascii_uppercase() - b'A' + 1)
    });
    (n <= MAX_COLS).then(|| n - 1)
}
