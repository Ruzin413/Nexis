//! What a cell is, in the words of its sheet: "Hall, Fixed cost" says more
//! than C7, to the user who accepts a change and to the model that made it.

use ed_model::sheet::{Cell, CellRef, CellValue, Sheet, Workbook};

/// How far headings are looked for.
const MOST_ROWS: u32 = 2_000;
const MOST_COLS: u32 = 30;
/// Longest name taken over, in characters.
const LONGEST: usize = 40;

fn text(cell: Option<&Cell>) -> Option<&str> {
    match &cell?.value {
        CellValue::Text(t) if !t.trim().is_empty() => Some(t.trim()),
        _ => None,
    }
}

fn is_filled(cell: &Cell) -> bool {
    cell.formula.is_some() || !matches!(cell.value, CellValue::Empty)
}

fn short(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let text = words.join(" ");
    let text = text.trim_end_matches([':', ' ']);
    match text.char_indices().nth(LONGEST) {
        Some((cut, _)) => format!("{}\u{2026}", &text[..cut]),
        None => text.to_owned(),
    }
}

/// The filled cells of a row around a column.
fn around(s: &Sheet, row: u32, col: u32) -> impl Iterator<Item = (u32, &Cell)> {
    let from = CellRef {
        row,
        col: col.saturating_sub(MOST_COLS),
    };
    let to = CellRef {
        row,
        col: col.saturating_add(MOST_COLS),
    };
    let cells = s.cells.range(from..=to);
    cells.filter(|c| is_filled(c.1)).map(|(at, c)| (at.col, c))
}

/// Whether a row has nothing but words, and several of them: a heading.
fn is_heading(s: &Sheet, row: u32, col: u32) -> bool {
    let mut count = 0;
    for (_, c) in around(s, row, col) {
        if c.formula.is_some() || text(Some(c)).is_none() {
            return false;
        }
        count += 1;
    }
    count > 1
}

/// The heading over a cell, with the row it is in.
fn heading(s: &Sheet, at: CellRef) -> Option<(u32, String)> {
    let table = s.tables.iter().find(|t| {
        let r = t.range;
        (r.top..=r.bottom).contains(&at.row) && (r.left..=r.right).contains(&at.col)
    });
    if let Some(t) = table {
        let top = CellRef {
            row: t.range.top,
            ..at
        };
        let name = text(s.cells.get(&top)).filter(|_| at.row > top.row)?;
        return Some((top.row, short(name)));
    }
    let mut found = None;
    let mut numbers = !is_heading(s, at.row, at.col);
    for row in (at.row.saturating_sub(MOST_ROWS)..at.row).rev() {
        if around(s, row, at.col).next().is_none() {
            break;
        }
        if !is_heading(s, row, at.col) {
            // Rows of a table between two headings: the one right above
            // them is theirs.
            if found.is_some() && numbers {
                break;
            }
            numbers = true;
            continue;
        }
        if let Some(name) = text(s.cells.get(&CellRef { row, ..at })) {
            found = Some((row, short(name)));
        }
        if numbers {
            break;
        }
    }
    found
}

/// The words a row begins with, or its first number.
fn row_name(s: &Sheet, at: CellRef) -> Option<String> {
    let from = CellRef {
        col: at.col.saturating_sub(MOST_COLS),
        ..at
    };
    let mut first: Option<(u32, &Cell)> = None;
    let mut last = None;
    for (cell, c) in s.cells.range(from..at) {
        if !is_filled(c) {
            continue;
        }
        // After some empty columns something else begins.
        if last.is_some_and(|l: u32| cell.col > l + 3) {
            first = None;
        }
        first = first.or(Some((cell.col, c)));
        last = Some(cell.col);
    }
    if last.is_none_or(|l| at.col > l + 3) {
        return None;
    }
    let (col, c) = first?;
    if let Some(words) = text(Some(c)) {
        return Some(short(words));
    }
    let CellValue::Number(n) = c.value else {
        return None;
    };
    let head = heading(s, CellRef { col, ..at })?.1;
    Some(format!("{head} {n}"))
}

/// What the row of a cell is called.
pub fn row_title(wb: &Workbook, sheet: usize, at: CellRef) -> Option<String> {
    row_name(wb.sheets.get(sheet)?, at)
}

/// What a cell is called by the first cell of its row and the heading of its
/// column: "Hall, Fixed cost", "Number of guests". `None` for headings and
/// for cells without any.
pub fn cell_title(wb: &Workbook, sheet: usize, at: CellRef) -> Option<String> {
    let s = wb.sheets.get(sheet)?;
    let head = heading(s, at).map(|h| h.1);
    let own_words = text(s.cells.get(&at)).is_some();
    if own_words && is_heading(s, at.row, at.col) && head.is_none() {
        return None;
    }
    match (row_name(s, at), head) {
        (Some(row), Some(col)) => Some(format!("{row}, {col}")),
        (row, col) => row.or(col),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(rows: &[&[&str]]) -> Workbook {
        let mut wb = Workbook::default();
        let mut s = Sheet::default();
        for (r, row) in rows.iter().enumerate() {
            for (c, value) in row.iter().enumerate() {
                let value = match value.parse::<f64>() {
                    Ok(n) => CellValue::Number(n),
                    Err(_) if value.is_empty() => continue,
                    Err(_) => CellValue::Text(value.to_string()),
                };
                let at = CellRef {
                    row: r as u32,
                    col: c as u32,
                };
                let cell = Cell {
                    value,
                    ..Cell::default()
                };
                s.cells.insert(at, cell);
            }
        }
        wb.sheets = vec![s];
        wb
    }

    fn name(wb: &Workbook, cell: &str) -> String {
        let at = crate::address::parse_cell(cell, wb, 0).unwrap().first;
        cell_title(wb, 0, at).unwrap_or_default()
    }

    /// The budget in which a price went into the number of guests.
    #[test]
    fn cells_of_a_budget_are_called_by_their_headings() {
        let wb = sheet(&[
            &["Wedding Budget"],
            &[],
            &["Number of guests", "200", "Yellow cells are editable"],
            &[],
            &["Category", "Per guest", "Fixed cost", "Amount"],
            &["Food", "45", "0", "9000"],
            &["Hall", "0", "2500", "2500"],
            &["Flowers"],
            &["Total", "", "", "11500"],
            &["Cost per guest", "", "", "75"],
            &[],
            &["Guests", "Food:"],
            &["150", "6750"],
        ]);
        assert_eq!(name(&wb, "B3"), "Number of guests");
        assert_eq!(name(&wb, "C7"), "Hall, Fixed cost");
        assert_eq!(name(&wb, "B8"), "Flowers, Per guest");
        assert_eq!(name(&wb, "A8"), "Category");
        assert_eq!(name(&wb, "D10"), "Cost per guest, Amount");
        assert_eq!(name(&wb, "B13"), "Guests 150, Food");
        assert_eq!(name(&wb, "C5"), "");
        assert_eq!(name(&wb, "H40"), "");
    }

    #[test]
    fn a_list_of_words_is_called_by_its_first_row() {
        let wb = sheet(&[
            &["नाम", "ठाउँ"],
            &["सीता", "काठमाडौँ"],
            &["राम", "पोखरा"],
            &["हरि", "धरान"],
        ]);
        assert_eq!(name(&wb, "B4"), "हरि, ठाउँ");
        let long = "a very long heading that goes on and on without an end";
        let wb = sheet(&[&["Name", long], &["x", "1"]]);
        assert_eq!(name(&wb, "B2").chars().count(), 3 + LONGEST + 1);
    }
}
