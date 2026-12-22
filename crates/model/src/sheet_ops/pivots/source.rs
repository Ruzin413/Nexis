//! Reads the records of a pivot table from the sheet they are on.

use std::collections::HashMap;

use crate::sheet::{
    CacheColumn, CellRange, CellRef, CellValue, PivotCache, Workbook, free_name, same_name,
};
use crate::sheet_ops::tables::Refusal;
use crate::sheet_ops::{MAX_COLS, MAX_ROWS};

/// More values than this do not fit into the memory of a small computer.
const MAX_VALUES: u64 = 50_000_000;

/// Reads the names of the columns and the records.
pub(super) fn read(wb: &Workbook, source: &str) -> Result<(Vec<String>, PivotCache), Refusal> {
    let (sheet, mut range, names) =
        find(wb, source, 0).ok_or("The data of the pivot table cannot be found.")?;
    let sheet = &wb.sheets[sheet];
    let last = sheet.cells.last_key_value().map_or(0, |(at, _)| at.row);
    range.bottom = range.bottom.min(last.max(range.top));
    let width = (range.right - range.left + 1) as usize;
    let names = match names {
        Some(names) => names,
        None => {
            let names = (range.left..=range.right).map(|col| {
                let at = CellRef {
                    row: range.top,
                    col,
                };
                sheet.cells.get(&at).map(|c| plain_text(&c.value))
            });
            let mut out: Vec<String> = Vec::with_capacity(width);
            for name in names {
                let name = name.filter(|n| !n.is_empty()).ok_or(
                    "Every column of the data needs a name in the first row of the range.",
                )?;
                let name = free_name(&name, |n| out.iter().any(|o| same_name(o, n)));
                out.push(name);
            }
            range.top += 1;
            out
        }
    };
    let records = (range.bottom + 1).saturating_sub(range.top) as usize;
    if records == 0 {
        return Err("The data needs at least one row below the names of the columns.");
    }
    if records as u64 * width as u64 > MAX_VALUES {
        return Err("There is too much data for a pivot table.");
    }

    let mut columns: Vec<Column> = (0..width).map(|_| Column::new(records)).collect();
    let from = CellRef {
        row: range.top,
        col: 0,
    };
    let to = CellRef {
        row: range.bottom,
        col: MAX_COLS,
    };
    for (at, cell) in sheet.cells.range(from..=to) {
        if at.col < range.left || at.col > range.right || cell.value == CellValue::Empty {
            continue;
        }
        let column = &mut columns[(at.col - range.left) as usize];
        if column.format.is_empty()
            && let Some(style) = wb.styles.get(cell.style.0 as usize)
            && !style.number_format.eq_ignore_ascii_case("general")
        {
            column.format.clone_from(&style.number_format);
        }
        column.put((at.row - range.top) as usize, &cell.value);
    }
    // Array formulas fill cells that the sheet does not list.
    for (at, cell) in sheet.cells.range(..=to) {
        let Some(spill) = cell.spill.as_ref().filter(|s| s.is_wide()) else {
            continue;
        };
        for row in at.row.max(range.top)..=(at.row + spill.rows - 1).min(range.bottom) {
            for col in at.col.max(range.left)..=(at.col + spill.cols - 1).min(range.right) {
                if (row, col) == (at.row, at.col) {
                    continue;
                }
                if let Some(v) = spill.get(row - at.row, col - at.col) {
                    columns[(col - range.left) as usize].put((row - range.top) as usize, v);
                }
            }
        }
    }
    let cache = PivotCache {
        records,
        columns: columns.into_iter().map(Column::finish).collect(),
    };
    Ok((names, cache))
}

const NONE: u32 = u32::MAX;

struct Column<'a> {
    items: Vec<CellValue>,
    index: Vec<u32>,
    format: String,
    numbers: HashMap<u64, u32>,
    /// By the exact text, and by the text in lower case: `tea` and `Tea` are
    /// the same item.
    texts: HashMap<&'a str, u32>,
    lower: HashMap<String, u32>,
}

impl<'a> Column<'a> {
    fn new(records: usize) -> Self {
        Column {
            items: Vec::new(),
            index: vec![NONE; records],
            format: String::new(),
            numbers: HashMap::new(),
            texts: HashMap::new(),
            lower: HashMap::new(),
        }
    }

    fn put(&mut self, record: usize, value: &'a CellValue) {
        let next = self.items.len() as u32;
        let i = match value {
            CellValue::Empty => return,
            CellValue::Number(n) => {
                // -0 is 0.
                *self.numbers.entry((n + 0.0).to_bits()).or_insert(next)
            }
            CellValue::Text(t) => match self.texts.get(t.as_str()) {
                Some(i) => *i,
                None => {
                    let i = *self.lower.entry(t.to_lowercase()).or_insert(next);
                    self.texts.insert(t, i);
                    i
                }
            },
            other => {
                let found = self.items.iter().position(|i| i == other);
                found.map_or(next, |i| i as u32)
            }
        };
        if i == next {
            self.items.push(value.clone());
        }
        self.index[record] = i;
    }

    fn finish(mut self) -> CacheColumn {
        if self.index.contains(&NONE) {
            let blank = self.items.len() as u32;
            self.items.push(CellValue::Empty);
            for i in self.index.iter_mut().filter(|i| **i == NONE) {
                *i = blank;
            }
        }
        CacheColumn {
            items: self.items,
            index: self.index,
            format: self.format,
        }
    }
}

pub(super) fn plain_text(value: &CellValue) -> String {
    match value {
        CellValue::Empty => String::new(),
        CellValue::Number(n) => n.to_string(),
        CellValue::Text(t) | CellValue::Error(t) => t.clone(),
        CellValue::Bool(b) => b.to_string().to_uppercase(),
    }
}

/// A sheet, a range on it, and names for its columns when they are not in
/// its first row.
type Found = (usize, CellRange, Option<Vec<String>>);

/// Finds the data: a range, a table, or a name for one of them.
fn find(wb: &Workbook, source: &str, depth: u32) -> Option<Found> {
    if let Some((sheet, range)) = address(source) {
        let sheet = wb.sheets.iter().position(|s| same_name(&s.name, &sheet))?;
        return Some((sheet, range, None));
    }
    if let Some((sheet, t)) = wb.table(source) {
        let names = t.columns.iter().map(|c| c.name.clone()).collect();
        return Some((sheet, t.data(), Some(names)));
    }
    let name = source.rsplit_once('!').map_or(source, |(_, n)| n);
    let name = wb.names.iter().find(|n| same_name(&n.name, name))?;
    (depth < 8).then(|| find(wb, &name.formula, depth + 1))?
}

/// Reads `Data!$A$1:$D$9`, `'My data'!A:D` and the like.
fn address(text: &str) -> Option<(String, CellRange)> {
    let (sheet, cells) = text.rsplit_once('!')?;
    let sheet = match sheet.strip_prefix('\'') {
        Some(quoted) => quoted.strip_suffix('\'')?.replace("''", "'"),
        None => sheet.to_owned(),
    };
    let (a, b) = cells.split_once(':').unwrap_or((cells, cells));
    let (a, b) = (corner(a)?, corner(b)?);
    let col = |c: (Option<u32>, Option<u32>)| c.0;
    let row = |c: (Option<u32>, Option<u32>)| c.1;
    let left = col(a).unwrap_or(0);
    let right = col(b).unwrap_or(MAX_COLS - 1);
    let top = row(a).unwrap_or(0);
    let bottom = row(b).unwrap_or(MAX_ROWS - 1);
    let range = CellRange {
        top: top.min(bottom),
        left: left.min(right),
        bottom: bottom.max(top),
        right: right.max(left),
    };
    range.is_valid().then_some((sheet, range))
}

/// Column and row of `$A$1`, or only one of them for `$A` and `$1`.
fn corner(text: &str) -> Option<(Option<u32>, Option<u32>)> {
    let text = text.strip_prefix('$').unwrap_or(text);
    let letters = text.bytes().take_while(u8::is_ascii_alphabetic).count();
    let (col, row) = text.split_at(letters);
    let row = row.strip_prefix('$').unwrap_or(row);
    if letters > 3 || row.len() > 7 || !row.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let col = col.bytes().fold(0, |n, b| {
        n * 26 + u32::from(b.to_ascii_uppercase() - b'A') + 1
    });
    let row = match row {
        "" => None,
        row => Some(row.parse::<u32>().ok()?.checked_sub(1)?),
    };
    let col = col.checked_sub(1);
    (col.is_some() || row.is_some()).then_some((col, row))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        let range = |top, left, bottom, right| CellRange {
            top,
            left,
            bottom,
            right,
        };
        let read = |text| address(text).unwrap();
        assert_eq!(read("Data!$A$1:$D$9"), ("Data".into(), range(0, 0, 8, 3)));
        assert_eq!(read("'It''s'!B2"), ("It's".into(), range(1, 1, 1, 1)));
        let all = MAX_ROWS - 1;
        assert_eq!(read("बिक्री!$A:$C"), ("बिक्री".into(), range(0, 0, all, 2)));
        for bad in [
            "A1:B2",
            "Data!",
            "Data!A0",
            "Data!A1:",
            "Data!XFE1",
            "Data!A9999999",
            "'x!A1",
        ] {
            assert_eq!(address(bad), None, "{bad}");
        }
    }
}
