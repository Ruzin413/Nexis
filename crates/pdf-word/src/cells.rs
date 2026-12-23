//! Tables as rows of text and numbers, for a spreadsheet.

use crate::flow::{Item, Placed, cell_paragraphs};
use crate::layout::Table;
use crate::text::{Text, Words};

/// A table of a PDF file.
#[derive(Clone, Debug, PartialEq)]
pub struct CellTable {
    /// The page it starts on, counted from 0.
    pub page: usize,
    /// Rows of equal length. What a joined cell covers beside its first
    /// place is empty.
    pub rows: Vec<Vec<CellValue>>,
    /// Joined cells: row, column, and how many rows and columns they cover.
    pub joined: Vec<[usize; 4]>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum CellValue {
    #[default]
    Empty,
    /// Paragraphs are divided by line breaks.
    Text(String),
    Number {
        /// The value; a hundredth of what is shown if it is a percentage.
        value: f64,
        /// How it was written, for the format of the cell.
        text: String,
    },
}

pub fn tables(placed: &[Placed], words: &Words) -> Vec<CellTable> {
    let tables = placed.iter().filter_map(|own| match &own.item {
        // One cell is text in a frame.
        Item::Table(table) if table.grid.cells.len() > 1 => {
            Some(cell_table(table, own.page, words))
        }
        _ => None,
    });
    tables.collect()
}

fn cell_table(table: &Table, page: usize, words: &Words) -> CellTable {
    let grid = &table.grid;
    let texts: Vec<String> = grid
        .cells
        .iter()
        .zip(&table.cells)
        .map(|(cell, lines)| {
            let area = grid.cell_area(cell);
            let sides = (area.x0 + table.margin, area.x1 - table.margin);
            let paras = cell_paragraphs(lines, area, table.margin);
            let texts = paras.iter().map(|para| {
                let text = Text::of(para, sides, words);
                let text: String = text.bits.iter().map(|bit| bit.text.as_str()).collect();
                text.replace('\t', " ").trim().to_string()
            });
            texts.collect::<Vec<_>>().join("\n")
        })
        .collect();
    // 1.234,56 in one cell says how the others are meant.
    let has_comma = texts.iter().any(|text| is_with_comma(text));
    let mut rows = vec![vec![CellValue::Empty; grid.xs.len() - 1]; grid.ys.len() - 1];
    let mut joined = Vec::new();
    for (cell, text) in grid.cells.iter().zip(texts) {
        let (row, column) = (cell.rows.start, cell.columns.start);
        if cell.rows.len() > 1 || cell.columns.len() > 1 {
            joined.push([row, column, cell.rows.len(), cell.columns.len()]);
        }
        rows[row][column] = match number(&text, has_comma) {
            Some(value) => CellValue::Number { value, text },
            None if text.is_empty() => CellValue::Empty,
            None => CellValue::Text(text),
        };
    }
    CellTable { page, rows, joined }
}

/// Whether a number has a comma before its fraction and dots between
/// thousands, so that it cannot be read otherwise.
fn is_with_comma(text: &str) -> bool {
    let Some((whole, fraction)) = text.trim().split_once(',') else {
        return false;
    };
    let mut groups = whole.trim_start_matches(['-', '−', '€', ' ']).split('.');
    let first = groups.next().unwrap_or("");
    let is_digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let rest: Vec<&str> = groups.collect();
    is_digits(first)
        && first.len() <= 3
        && !rest.is_empty()
        && rest
            .iter()
            .all(|group| group.len() == 3 && is_digits(group))
        && is_digits(fraction.trim_end_matches(['€', ' ']))
}

/// The number that a text is, however it is written: with thousands, a
/// currency, a percent sign, in brackets for less than nothing, or in
/// Devanagari digits.
fn number(text: &str, has_comma: bool) -> Option<f64> {
    const CURRENCIES: [&str; 12] = [
        "NPR", "INR", "USD", "EUR", "Rs.", "Rs", "रु.", "रू.", "रु", "रू", "US$", "GBP",
    ];
    let text = text.trim();
    let (text, is_bracketed) = match text.strip_prefix('(').and_then(|t| t.strip_suffix(')')) {
        Some(inner) => (inner.trim(), true),
        None => (text, false),
    };
    let sign = |c: char| matches!(c, '-' | '−' | '–' | '+');
    let bare = |mut text: &str| -> String {
        for name in CURRENCIES {
            text = text.strip_prefix(name).unwrap_or(text).trim();
            text = text.strip_suffix(name).unwrap_or(text).trim();
        }
        text.trim_matches(['$', '€', '£', '¥', '₹', ' ', '\u{A0}'])
            .to_string()
    };
    let text = bare(text);
    let is_negative = text.starts_with(['-', '−', '–']);
    let text = bare(text.strip_prefix(sign).unwrap_or(&text));
    let (text, is_percent) = match text.strip_suffix('%') {
        Some(rest) => (rest.trim_end().to_string(), true),
        None => (text, false),
    };
    let (group, point) = if has_comma { ('.', ',') } else { (',', '.') };
    let mut digits = String::new();
    let (mut whole, mut groups) = (0, Vec::new());
    let mut in_fraction = false;
    for c in text.chars() {
        let digit = c
            .to_digit(10)
            .or_else(|| (c as u32).checked_sub(0x966).filter(|d| *d < 10));
        if let Some(digit) = digit {
            digits.extend(char::from_digit(digit, 10));
            whole += usize::from(!in_fraction);
        } else if c == group && !in_fraction {
            groups.push(whole);
        } else if c == point && !in_fraction {
            in_fraction = true;
            digits.push('.');
        } else {
            return None;
        }
    }
    // Numbers of telephones and accounts keep their zeros.
    let is_code = whole > 1 && digits.starts_with('0') || whole > 15;
    // Groups of three, or of two before the last one as in India.
    let steps: Vec<usize> = groups.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let is_grouped = groups.is_empty()
        || (1..=3).contains(&groups[0])
            && whole - groups[groups.len() - 1] == 3
            && (steps.iter().all(|step| *step == 3)
                || steps.iter().all(|step| *step == 2) && groups[0] <= 2);
    if whole == 0 && !digits.starts_with('.') || digits == "." || is_code || !is_grouped {
        return None;
    }
    let value: f64 = digits.parse().ok()?;
    let value = if is_percent { value / 100.0 } else { value };
    Some(if is_negative || is_bracketed {
        -value
    } else {
        value
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_read_as_people_write_them() {
        for (text, value) in [
            ("1,200.50", 1200.5),
            ("12,34,567", 1_234_567.0),
            ("(1,410.25)", -1410.25),
            ("−5", -5.0),
            ("Rs. 1,20,000", 120_000.0),
            ("रु १,२३४.५०", 1234.5),
            ("12.5%", 0.125),
            ("$ -3", -3.0),
            ("0.5", 0.5),
            (".5", 0.5),
            ("0", 0.0),
        ] {
            assert_eq!(number(text, false), Some(value), "{text}");
        }
        assert_eq!(number("1.234,56", true), Some(1234.56));
        assert!(is_with_comma("1.234,56 €") && !is_with_comma("1,234"));
        for text in [
            "",
            "-",
            "007",
            "2024-05-01",
            "1,23",
            "12 kg",
            "9841234567890123456",
            "1.2.3",
        ] {
            assert_eq!(number(text, false), None, "{text}");
        }
    }
}
