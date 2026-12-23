//! The list of people of a mail merge in its file: an Excel workbook, or
//! text with commas, semicolons or tabs. Lists typed here are workbooks too.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ed_grid::format::{Kind, general_number, kind};
use ed_model::doc::Recipients;
use ed_model::sheet::{Cell, CellRef, CellValue, Sheet, Workbook};

use crate::files::disk;
use crate::files::sheet_file::read_xlsx;

/// The sheet of a list that was typed here.
pub(super) const TYPED: &str = "Address List";
/// What a new list asks for.
pub(super) const COLUMNS: [&str; 11] = [
    "Title",
    "First Name",
    "Last Name",
    "Company Name",
    "Address Line 1",
    "Address Line 2",
    "City",
    "State",
    "Postal Code",
    "Country",
    "E-mail Address",
];
/// More would only be a file that is no list.
const MOST_COLUMNS: usize = 255;
const MOST_ROWS: usize = 200_000;

pub(super) struct List {
    pub data: Recipients,
    /// The sheet read; nothing for a text file.
    pub table: String,
    /// It was typed here, and can be changed here.
    pub typed: bool,
}

/// Why there is no list yet.
#[derive(Debug)]
pub(super) enum NoList {
    /// Several sheets have something: one is to be chosen.
    Which(Vec<String>),
    Failed(String),
}

impl From<String> for NoList {
    fn from(why: String) -> Self {
        NoList::Failed(why)
    }
}

/// A file on another computer: Windows would give it the user's name and
/// password, so nothing is read from there unasked.
pub(super) fn is_far(path: &str) -> bool {
    path.starts_with("\\\\") || path.starts_with("//") || path.contains("://")
}

/// Where the list is now: a document that was moved along with its list has
/// it beside itself.
pub(super) fn find(path: &str, beside: Option<&Path>) -> Option<PathBuf> {
    let there = Path::new(path);
    if there.is_file() {
        return Some(there.to_path_buf());
    }
    let name = path.rsplit(['\\', '/']).next().filter(|n| !n.is_empty())?;
    let near = beside?.join(name);
    near.is_file().then_some(near)
}

/// Reads the people. `table` is the sheet; with "" the only one.
pub(super) fn read(path: &Path, table: &str) -> Result<List, NoList> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    match ext.to_ascii_lowercase().as_str() {
        "xlsx" | "xlsm" => {
            let bytes = disk::read(path).map_err(|e| e.to_string())?;
            of_workbook(&bytes, table)
        }
        "csv" | "txt" | "tsv" | "tab" => {
            let bytes = disk::read(path).map_err(|e| e.to_string())?;
            Ok(List {
                data: of_text(&decoded(&bytes))?,
                table: String::new(),
                typed: false,
            })
        }
        _ => Err(
            "Nexis reads lists from Excel workbooks (.xlsx) and from text files \
                  (.csv, .txt). Save the list as one of these first."
                .to_string()
                .into(),
        ),
    }
}

fn of_workbook(bytes: &[u8], table: &str) -> Result<List, NoList> {
    let (book, _) = read_xlsx(bytes)?;
    let sheets = &book.workbook().sheets;
    let full = |s: &Sheet| s.cells.values().any(|c| c.value != CellValue::Empty);
    // Excel's name of a sheet for other programs has a `$` behind it.
    let wanted = table.trim_matches(['\'', '`']);
    let wanted = wanted.split('$').next().unwrap_or("");
    let at = if wanted.is_empty() {
        let with: Vec<usize> = (0..sheets.len()).filter(|i| full(&sheets[*i])).collect();
        match with[..] {
            [] => return Err("The workbook is empty.".to_string().into()),
            [one] => one,
            _ => {
                let names = with.iter().map(|i| sheets[*i].name.clone());
                return Err(NoList::Which(names.collect()));
            }
        }
    } else {
        let same = |s: &Sheet| s.name.to_lowercase() == wanted.to_lowercase();
        sheets.iter().position(same).ok_or_else(|| {
            NoList::Failed(format!(
                "The workbook has no sheet \u{201C}{wanted}\u{201D} now."
            ))
        })?
    };
    let sheet = &sheets[at];
    let date1904 = book.workbook().date1904;
    let mut rows: BTreeMap<u32, Vec<(u32, String, Option<String>)>> = BTreeMap::new();
    for (place, cell) in &sheet.cells {
        if cell.value == CellValue::Empty {
            continue;
        }
        let shown = book.shown(at, *place);
        let number = |n: f64| general_number(n, 11).unwrap_or_else(|| n.to_string());
        let text = match (shown.text, shown.general, &cell.value) {
            (_, Some(n), _) => number(n),
            (Some(t), ..) => t.trim().to_string(),
            (_, _, CellValue::Number(n)) => number(*n),
            _ => String::new(),
        };
        let exact = match &cell.value {
            CellValue::Number(n) => match kind(&book.cell_style(at, *place).number_format) {
                Kind::Date { date: true, .. } => day(*n, date1904),
                _ => Some(n.to_string()),
            },
            _ => None,
        };
        let exact = exact.filter(|e| *e != text);
        if !text.is_empty() {
            rows.entry(place.row)
                .or_default()
                .push((place.col, text, exact));
        }
    }
    let mut rows = rows.into_values();
    let head = rows.next().ok_or("The sheet is empty.".to_string())?;
    let first = head.iter().map(|c| c.0).min().unwrap_or(0);
    let last = head.iter().map(|c| c.0).max().unwrap_or(0);
    let wide = (last - first) as usize + 1;
    if wide > MOST_COLUMNS {
        return Err("The list has too many columns.".to_string().into());
    }
    let mut names = vec![String::new(); wide];
    for (col, text, _) in head {
        names[(col - first) as usize] = text;
    }
    let mut people = Vec::new();
    let mut exacts = Vec::new();
    for row in rows.take(MOST_ROWS) {
        let mut cells = vec![String::new(); wide];
        let mut any = false;
        for (col, text, exact) in row {
            let Some(c) = col.checked_sub(first).map(|c| c as usize) else {
                continue;
            };
            let Some(cell) = cells.get_mut(c) else {
                continue;
            };
            *cell = text;
            any = true;
            exacts.extend(exact.map(|e| (people.len(), c, e)));
        }
        if any {
            people.push(cells);
        }
    }
    let typed = sheets.len() == 1
        && sheet.name == TYPED
        && sheet.cells.values().all(|c| {
            c.formula.is_none() && matches!(c.value, CellValue::Text(_) | CellValue::Empty)
        });
    let mut data = Recipients::new(names, people);
    for (row, column, value) in exacts {
        data.set_exact(row, column, value);
    }
    Ok(List {
        data,
        table: sheet.name.clone(),
        typed,
    })
}

/// A day as `2026-12-22`, with the time if it has one.
fn day(serial: f64, date1904: bool) -> Option<String> {
    // Excel has a 29 February 1900 that never was; before that day nobody
    // is in a list.
    let days = serial.floor() as i64 + if date1904 { 1462 } else { 0 };
    if !(61..=2_958_465).contains(&days) {
        return None;
    }
    // Days since 1 March of the year 0, after Howard Hinnant.
    let z = days - 25_569 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let mut out = format!("{y:04}-{m:02}-{d:02}");
    let seconds = (serial.fract() * 86_400.0).round() as i64;
    if seconds > 0 && seconds < 86_400 {
        let (h, min) = (seconds / 3600, seconds / 60 % 60);
        out.push_str(&format!("T{h:02}:{min:02}:{:02}", seconds % 60));
    }
    Some(out)
}

/// UTF-8 or UTF-16 by its mark, UTF-8 when it is that, else the letters of
/// Western Windows.
fn decoded(bytes: &[u8]) -> String {
    let wide = |bytes: &[u8], join: fn([u8; 2]) -> u16| {
        let units = bytes.chunks_exact(2).map(|b| join([b[0], b[1]]));
        char::decode_utf16(units)
            .map(|c| c.unwrap_or('\u{FFFD}'))
            .collect()
    };
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes),
        _ => match std::str::from_utf8(bytes) {
            Ok(text) => text.to_string(),
            Err(_) => bytes.iter().map(|b| western(*b)).collect(),
        },
    }
}

fn western(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž',
        '\u{8F}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}',
        'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9F => HIGH[usize::from(b - 0x80)],
        _ => char::from(b),
    }
}

/// The records of a text. A field in quotes may have separators and line
/// ends in it.
fn records(text: &str, separator: char) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                '"' => quoted = false,
                c => field.push(c),
            }
        } else if c == '"' && field.trim().is_empty() {
            field.clear();
            quoted = true;
        } else if c == separator {
            row.push(std::mem::take(&mut field));
        } else if c == '\n' || c == '\r' {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(std::mem::take(&mut field));
            out.push(std::mem::take(&mut row));
        } else {
            field.push(c);
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        out.push(row);
    }
    out.retain(|r| r.iter().any(|f| !f.trim().is_empty()));
    out
}

/// What stands most often between the names of the columns.
fn separator(text: &str) -> char {
    let mut quoted = false;
    let mut found = [0usize; 4];
    const ALL: [char; 4] = [',', ';', '\t', '|'];
    for c in text.trim_start().chars() {
        match c {
            '"' => quoted = !quoted,
            '\n' | '\r' if !quoted => break,
            c if !quoted => {
                if let Some(i) = ALL.iter().position(|s| *s == c) {
                    found[i] += 1;
                }
            }
            _ => {}
        }
    }
    let most = (0..ALL.len()).max_by_key(|i| (found[*i], ALL.len() - i));
    ALL[most.unwrap_or(0)]
}

fn of_text(text: &str) -> Result<Recipients, String> {
    let mut rows = records(text, separator(text)).into_iter();
    let head = rows.next().ok_or("The file is empty.")?;
    if head.len() > MOST_COLUMNS {
        return Err("The list has too many columns.".into());
    }
    let wide = head.len();
    let trim = |mut r: Vec<String>| {
        r.truncate(wide);
        r.iter().map(|f| f.trim().to_string()).collect()
    };
    let people = rows.take(MOST_ROWS).map(trim).collect();
    Ok(Recipients::new(head, people))
}

/// The workbook of a list that is typed here.
pub(super) fn written(columns: &[String], rows: &[Vec<String>]) -> Result<Vec<u8>, String> {
    let mut sheet = Sheet {
        name: TYPED.into(),
        ..Sheet::default()
    };
    let head = std::iter::once(columns);
    for (row, cells) in head.chain(rows.iter().map(Vec::as_slice)).enumerate() {
        for (col, text) in cells.iter().enumerate() {
            let (row, col) = (row as u32, col as u32);
            let letters = text.chars().count().min(40) as f64 + 2.0;
            let width = sheet.col_widths.entry(col).or_insert(10.0);
            *width = width.max(letters);
            if !text.is_empty() {
                let cell = Cell {
                    value: CellValue::Text(text.clone()),
                    ..Cell::default()
                };
                sheet.cells.insert(CellRef { row, col }, cell);
            }
        }
    }
    let mut book: Workbook = ed_grid::Book::new().workbook().clone();
    book.sheets = vec![sheet];
    ed_xlsx::save_new(&book).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_files_are_read_whatever_is_between_the_fields() {
        let names = |t: &str| of_text(t).unwrap().columns().to_vec();
        assert_eq!(names("Name;City\r\nAsha;Pokhara, Lake"), ["Name", "City"]);
        assert_eq!(names("Name\tCity\nAsha\tPokhara"), ["Name", "City"]);
        let d =
            of_text("Name,Words\n\"Rai, \"\"Hari\"\"\",\"one\ntwo\"\n\n सीता ,x,extra\n").unwrap();
        assert_eq!(d.len(), 2);
        assert_eq!(d.row(0), ["Rai, \"Hari\"", "one\ntwo"]);
        assert_eq!(d.row(1), ["सीता", "x"]);
        assert!(of_text("").is_err());
        assert_eq!(of_text("Name").unwrap().len(), 0);
    }

    #[test]
    fn letters_are_decoded_as_the_file_has_them() {
        assert_eq!(decoded(b"\xEF\xBB\xBFName"), "Name");
        assert_eq!(decoded("नाम".as_bytes()), "नाम");
        let utf16: Vec<u8> = "\u{FEFF}नाम"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(decoded(&utf16), "नाम");
        assert_eq!(decoded(b"Ren\xE9e \x80"), "Ren\u{E9}e \u{20AC}");
    }

    /// Days as Excel counts them, from its documentation: 39448 is
    /// 1 January 2008.
    #[test]
    fn days_are_those_of_excel() {
        assert_eq!(day(39_448.0, false).unwrap(), "2008-01-01");
        assert_eq!(day(61.0, false).unwrap(), "1900-03-01");
        assert_eq!(day(45_351.5, false).unwrap(), "2024-02-29T12:00:00");
        assert_eq!(day(37_986.0, true).unwrap(), "2008-01-01");
        assert_eq!(day(3.0, false), None);
    }

    #[test]
    fn a_typed_list_comes_back_from_its_file() {
        let own = |r: &[&str]| r.iter().map(|c| c.to_string()).collect::<Vec<_>>();
        let columns = own(&["Name", "Postal Code"]);
        let rows = [own(&["आशा", "00700"]), own(&["Hari", ""])];
        let bytes = written(&columns, &rows).unwrap();
        let list = of_workbook(&bytes, "").unwrap();
        assert!(list.typed);
        assert_eq!(list.table, TYPED);
        assert_eq!(list.data.columns(), columns);
        assert_eq!(list.data.row(0), rows[0]);
        assert_eq!(list.data.row(1), rows[1]);
        assert!(of_workbook(&bytes, "address list$").is_ok());
        assert!(matches!(
            of_workbook(&bytes, "Sheet9"),
            Err(NoList::Failed(_))
        ));
        // Nobody yet.
        let empty = written(&columns, &[]).unwrap();
        assert_eq!(of_workbook(&empty, "").unwrap().data.len(), 0);
    }

    #[test]
    fn other_computers_are_not_asked_unasked() {
        assert!(is_far("\\\\server\\list.xlsx"));
        assert!(is_far("https://example.com/list.csv"));
        assert!(!is_far("C:\\Users\\list.xlsx"));
    }
}
