//! A1-style addresses with an optional sheet name: `B2`, `A1:C10`, `C:D`,
//! `3:5`, `Sheet1!A1`, `'My Sheet'!B2:B9`. `$` signs are accepted and ignored.

use ed_formula::{column_name, parse_column};
use ed_model::sheet::{CellRef, Workbook};
use ed_model::sheet_ops::{MAX_COLS, MAX_ROWS};

/// A rectangle of cells on one sheet, bounds inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub sheet: usize,
    pub first: CellRef,
    pub last: CellRef,
}

impl Range {
    pub fn rows(&self) -> u64 {
        u64::from(self.last.row - self.first.row) + 1
    }

    pub fn cols(&self) -> u64 {
        u64::from(self.last.col - self.first.col) + 1
    }

    pub fn cell_count(&self) -> u64 {
        self.rows() * self.cols()
    }

    pub fn contains(&self, at: CellRef) -> bool {
        (self.first.row..=self.last.row).contains(&at.row)
            && (self.first.col..=self.last.col).contains(&at.col)
    }
}

/// Finds a sheet by name, ignoring case as Excel does.
pub fn find_sheet(workbook: &Workbook, name: &str) -> Option<usize> {
    let lower = name.to_lowercase();
    workbook
        .sheets
        .iter()
        .position(|sheet| sheet.name.to_lowercase() == lower)
}

pub(crate) fn sheet_list(workbook: &Workbook) -> String {
    let names: Vec<String> = workbook
        .sheets
        .iter()
        .map(|sheet| quote_sheet(&sheet.name))
        .collect();
    names.join(", ")
}

/// Resolves a sheet name given on its own, or the default sheet when absent.
pub(crate) fn sheet_arg(
    workbook: &Workbook,
    name: Option<&str>,
    default: usize,
) -> Result<usize, String> {
    match name.map(str::trim) {
        None | Some("") => {
            if default < workbook.sheets.len() {
                Ok(default)
            } else {
                Err("The workbook has no sheets. Add one with add_sheet first.".to_owned())
            }
        }
        Some(name) => {
            let name = unquote(name);
            find_sheet(workbook, &name).ok_or_else(|| no_sheet(workbook, &name))
        }
    }
}

fn no_sheet(workbook: &Workbook, name: &str) -> String {
    format!(
        "There is no sheet named '{name}'. The sheets are: {}.",
        sheet_list(workbook)
    )
}

fn unquote(name: &str) -> String {
    if let Some(inner) = between(name, '\'') {
        return inner.replace("''", "'");
    }
    between(name, '"').unwrap_or(name).to_owned()
}

/// What stands between two of `mark` around all of `text`.
fn between(text: &str, mark: char) -> Option<&str> {
    text.strip_prefix(mark)?.strip_suffix(mark)
}

/// Splits `text` at the first ':' outside a quoted sheet name.
fn split_ends(text: &str) -> (&str, Option<&str>) {
    let mut quote = None;
    for (i, c) in text.char_indices() {
        match (c, quote) {
            ('\'' | '"', None) => quote = Some(c),
            (_, Some(q)) if c == q => quote = None,
            (':', None) => return (&text[..i], Some(&text[i + 1..])),
            _ => {}
        }
    }
    (text, None)
}

/// Parses a range or single cell. Addresses without a sheet name refer to
/// sheet `default`.
pub fn parse_range(text: &str, workbook: &Workbook, default: usize) -> Result<Range, String> {
    // As models write them: in quotes, or like a formula.
    let sent = text.trim().trim_matches('`').trim();
    let sent = sent.strip_prefix('=').unwrap_or(sent).trim();
    let whole = ['"', '\''].iter().find_map(|q| between(sent, *q));
    let text = whole
        .filter(|inner| !inner.contains(['"', '\'']))
        .unwrap_or(sent);
    let apart = |text| match str::rsplit_once(text, '!') {
        Some((sheet, address)) => (Some(sheet), address),
        None => (None, text),
    };
    let (start, end) = split_ends(text);
    let (sheet, start) = apart(start);
    let sheet = sheet_arg(workbook, sheet, default)?;
    // Sheet1!A1:Sheet1!B4
    let end = match end.map(apart) {
        Some((Some(other), _)) if sheet_arg(workbook, Some(other), default)? != sheet => {
            return Err(format!(
                "'{text}' names two sheets. A range is on one sheet: Sheet1!A1:B4."
            ));
        }
        other => other.map(|(_, address)| address),
    };
    let bad = || {
        format!(
            "'{text}' is not a valid address. Use A1 style, such as B2, A1:C10, C:D or 3:5, optionally with a sheet name: Sheet1!A1:B4 or 'My Sheet'!B2."
        )
    };
    let part = |text: &str| part(&text.replace('$', ""));
    let (first, last) = match (part(start), end.map(part)) {
        (Some(Part::Cell(a)), None) => (a, a),
        (Some(Part::Cell(a)), Some(Some(Part::Cell(b)))) => (a, b),
        (Some(Part::Col(a)), Some(Some(Part::Col(b)))) => (
            CellRef { row: 0, col: a },
            CellRef {
                row: MAX_ROWS - 1,
                col: b,
            },
        ),
        (Some(Part::Row(a)), Some(Some(Part::Row(b)))) => (
            CellRef { row: a, col: 0 },
            CellRef {
                row: b,
                col: MAX_COLS - 1,
            },
        ),
        _ => return Err(bad()),
    };
    Ok(Range {
        sheet,
        first: CellRef {
            row: first.row.min(last.row),
            col: first.col.min(last.col),
        },
        last: CellRef {
            row: first.row.max(last.row),
            col: first.col.max(last.col),
        },
    })
}

/// [`parse_range`] for reading, where the name of a sheet alone stands for
/// all of it.
pub(crate) fn parse_place(
    text: &str,
    workbook: &Workbook,
    default: usize,
) -> Result<Range, String> {
    parse_range(text, workbook, default).or_else(|error| {
        let name = unquote(text.trim().trim_end_matches('!'));
        let sheet = find_sheet(workbook, &name).ok_or(error)?;
        Ok(Range {
            sheet,
            first: CellRef { row: 0, col: 0 },
            last: CellRef {
                row: MAX_ROWS - 1,
                col: MAX_COLS - 1,
            },
        })
    })
}

/// Parses a single cell, such as the start of a block.
pub fn parse_cell(text: &str, workbook: &Workbook, default: usize) -> Result<Range, String> {
    let range = parse_range(text, workbook, default)?;
    if range.first != range.last {
        return Err(format!(
            "'{}' must be a single cell, such as B2.",
            text.trim()
        ));
    }
    Ok(range)
}

enum Part {
    Cell(CellRef),
    Col(u32),
    Row(u32),
}

fn part(text: &str) -> Option<Part> {
    let text = text.trim();
    let digits_at = text
        .find(|c: char| c.is_ascii_digit())
        .unwrap_or(text.len());
    let (letters, digits) = text.split_at(digits_at);
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let row = || {
        let row: u32 = digits.parse().ok()?;
        (1..=MAX_ROWS).contains(&row).then(|| row - 1)
    };
    match (letters.is_empty(), digits.is_empty()) {
        (false, false) => Some(Part::Cell(CellRef {
            row: row()?,
            col: parse_column(letters)?,
        })),
        (false, true) => parse_column(letters).map(Part::Col),
        (true, false) => row().map(Part::Row),
        (true, true) => None,
    }
}

/// A sheet name as written before `!`, quoted when needed.
pub fn quote_sheet(name: &str) -> String {
    let simple = name
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && part(name).is_none();
    if simple {
        name.to_owned()
    } else {
        format!("'{}'", name.replace('\'', "''"))
    }
}

pub fn cell_name(at: CellRef) -> String {
    format!("{}{}", column_name(at.col), u64::from(at.row) + 1)
}

/// `A1` or `A1:B2`, without the sheet.
pub fn area_name(first: CellRef, last: CellRef) -> String {
    if first == last {
        cell_name(first)
    } else {
        format!("{}:{}", cell_name(first), cell_name(last))
    }
}

/// `Sheet1!A1:B2`.
pub fn range_name(workbook: &Workbook, range: &Range) -> String {
    let sheet = workbook
        .sheets
        .get(range.sheet)
        .map_or_else(String::new, |s| format!("{}!", quote_sheet(&s.name)));
    format!("{sheet}{}", area_name(range.first, range.last))
}

#[cfg(test)]
mod tests {
    use ed_model::sheet::Sheet;

    use super::*;

    fn workbook() -> Workbook {
        let sheet = |name: &str| Sheet {
            name: name.to_owned(),
            ..Sheet::default()
        };
        Workbook {
            sheets: vec![sheet("Sheet1"), sheet("My Sheet"), sheet("बजेट")],
            ..Workbook::default()
        }
    }

    fn at(row: u32, col: u32) -> CellRef {
        CellRef { row, col }
    }

    #[test]
    fn parses_known_addresses() {
        let wb = workbook();
        let r = |s| parse_range(s, &wb, 0).unwrap();
        assert_eq!(
            r("B2"),
            Range {
                sheet: 0,
                first: at(1, 1),
                last: at(1, 1)
            }
        );
        assert_eq!(r("c10:a1").first, at(0, 0));
        assert_eq!(r("c10:a1").last, at(9, 2));
        assert_eq!(r("$A$1:$B$3").last, at(2, 1));
        assert_eq!(r("'My Sheet'!B2").sheet, 1);
        assert_eq!(r("my sheet!B2").sheet, 1);
        assert_eq!(r("बजेट!A1:B2").sheet, 2);
        assert_eq!(r("'बजेट'!XFD1048576").last, at(1_048_575, 16_383));
        let cols = r("C:D");
        assert_eq!((cols.first, cols.last), (at(0, 2), at(1_048_575, 3)));
        let rows = r("3:5");
        assert_eq!((rows.first, rows.last), (at(2, 0), at(4, 16_383)));
    }

    #[test]
    fn rejects_bad_addresses() {
        let wb = workbook();
        for bad in [
            "", "A0", "A1048577", "XFE1", "A1:B2:C3", "1A", "A1:C", "Nope!A1", "A-1", "B",
        ] {
            assert!(parse_range(bad, &wb, 0).is_err(), "{bad:?}");
        }
        let error = parse_range("Nope!A1", &wb, 0).unwrap_err();
        assert!(
            error.contains("Sheet1") && error.contains("'My Sheet'"),
            "{error}"
        );
        assert!(parse_cell("A1:B2", &wb, 0).is_err());
    }

    #[test]
    fn names_round_trip() {
        let wb = workbook();
        for text in ["Sheet1!A1:B4", "'My Sheet'!C3", "'बजेट'!A1"] {
            let range = parse_range(text, &wb, 0).unwrap();
            assert_eq!(range_name(&wb, &range), text);
        }
        assert_eq!(quote_sheet("AB12"), "'AB12'");
        assert_eq!(quote_sheet("It's"), "'It''s'");
        assert_eq!(unquote("'It''s'"), "It's");
    }
}
