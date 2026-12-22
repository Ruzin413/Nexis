//! What typed text becomes when it is entered in a cell, as Excel reads it.

use std::fmt;

use ed_formula::{ErrorKind, number_to_text, parse, parse_number};
use ed_model::sheet::{Cell, CellValue};

use crate::format::{self, is_general};

/// Longest text a cell holds, in UTF-16 units, as in Excel.
pub const MAX_TEXT: usize = 32_767;

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// Empty text clears the cell's content.
    Clear,
    /// A constant, with the number format Excel picks for how it was typed.
    Value {
        value: CellValue,
        format: Option<&'static str>,
    },
    /// Formula text without the leading `=`, as the parser prints it.
    Formula(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum EntryError {
    /// The formula does not parse; `position` is a byte offset in the typed text.
    Formula {
        message: String,
        position: usize,
    },
    TooLong,
}

impl fmt::Display for EntryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EntryError::Formula { message, .. } => {
                write!(f, "There is a problem with this formula: {message}")
            }
            EntryError::TooLong => write!(f, "Text is longer than {MAX_TEXT} characters"),
        }
    }
}

impl std::error::Error for EntryError {}

/// Reads typed text: a formula after `=`, text after a leading `'`, then
/// TRUE or FALSE, an error literal, a number, percentage, currency, date or
/// time, and otherwise text.
pub fn parse_entry(text: &str, date1904: bool) -> Result<Entry, EntryError> {
    if text.is_empty() {
        return Ok(Entry::Clear);
    }
    if text.encode_utf16().count() > MAX_TEXT {
        return Err(EntryError::TooLong);
    }
    let value = |value| {
        Ok(Entry::Value {
            value,
            format: None,
        })
    };
    if let Some(rest) = text.strip_prefix('\'') {
        return value(CellValue::Text(rest.to_owned()));
    }
    if text.starts_with('=') && text.len() > 1 {
        return match parse(text) {
            Ok(expr) => Ok(Entry::Formula(expr.to_formula())),
            Err(e) => Err(EntryError::Formula {
                message: e.message,
                position: e.position,
            }),
        };
    }
    let trimmed = text.trim();
    if trimmed.eq_ignore_ascii_case("TRUE") {
        return value(CellValue::Bool(true));
    }
    if trimmed.eq_ignore_ascii_case("FALSE") {
        return value(CellValue::Bool(false));
    }
    if let Some(kind) = ErrorKind::from_literal(trimmed) {
        return value(CellValue::Error(kind.as_str().to_owned()));
    }
    if let Some(n) = parse_number(text, date1904) {
        return Ok(Entry::Value {
            value: CellValue::Number(keep15(n, trimmed)),
            format: infer_format(trimmed),
        });
    }
    value(CellValue::Text(text.to_owned()))
}

/// Excel keeps the first 15 significant digits of a typed number and drops
/// the rest.
fn keep15(n: f64, typed: &str) -> f64 {
    let digits = typed
        .trim_start_matches(|c: char| !c.is_ascii_digit() || c == '0')
        .bytes()
        .filter(u8::is_ascii_digit)
        .count();
    if digits <= 15 || n == 0.0 {
        return n;
    }
    let s = format!("{:.20e}", n.abs());
    let (mantissa, exp) = s.split_once('e').unwrap_or((&s, "0"));
    let kept: String = mantissa.chars().take(16).collect();
    let v: f64 = format!("{kept}e{exp}").parse().unwrap_or(n.abs());
    v.copysign(n)
}

/// Rounds to 15 significant digits, as Excel shows numbers.
pub(crate) fn round15(x: f64) -> f64 {
    format!("{x:.14e}").parse().unwrap_or(x)
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// The number format Excel gives a cell for how a number was typed, if any.
fn infer_format(t: &str) -> Option<&'static str> {
    let lower = t.to_ascii_lowercase();
    let decimals = t.contains('.');
    if t.contains('%') {
        return Some(if decimals { "0.00%" } else { "0%" });
    }
    let has_month = lower
        .split(|c: char| !c.is_ascii_alphabetic())
        .any(|w| w.len() >= 3 && MONTHS.iter().any(|m| w.starts_with(m)));
    let ampm = lower.ends_with('m') || lower.ends_with(" a") || lower.ends_with(" p");
    let colons = t.matches(':').count();
    let has_time = colons > 0 || ampm && !has_month;
    let digit_dash = t
        .char_indices()
        .skip(1)
        .any(|(i, c)| c == '-' && t[..i].ends_with(|p: char| p.is_ascii_digit()));
    let has_date = has_month || t.contains('/') || digit_dash;
    let time = match (ampm, colons) {
        (true, 2) => "h:mm:ss AM/PM",
        (true, _) => "h:mm AM/PM",
        (false, 2) => "h:mm:ss",
        (false, _) => "h:mm",
    };
    if has_date {
        let date_part = lower.split(' ').next().unwrap_or("");
        let parts = date_part
            .split(['/', '-'])
            .filter(|p| !p.is_empty())
            .count();
        if has_time && colons > 0 {
            return Some("m/d/yyyy h:mm");
        }
        if has_month {
            let words = lower
                .split([' ', '-', '/'])
                .filter(|p| !p.is_empty())
                .count();
            let starts_with_month = lower.starts_with(|c: char| c.is_ascii_alphabetic());
            return Some(match (words, starts_with_month) {
                (3, _) => "d-mmm-yy",
                (2, true) => "mmm-yy",
                _ => "d-mmm",
            });
        }
        return Some(if parts == 2 { "d-mmm" } else { "m/d/yyyy" });
    }
    if has_time {
        return Some(time);
    }
    if lower.contains('e') {
        return Some("0.00E+00");
    }
    if t.contains('$') {
        return Some(if decimals { "$#,##0.00" } else { "$#,##0" });
    }
    if t.contains(',') {
        return Some(if decimals { "#,##0.00" } else { "#,##0" });
    }
    None
}

/// The text the editor starts with for a cell: what typing it back gives
/// the same content.
pub fn edit_text(cell: Option<&Cell>, number_format: &str, date1904: bool) -> String {
    let Some(cell) = cell else {
        return String::new();
    };
    if let Some(f) = &cell.formula {
        return format!("={f}");
    }
    match &cell.value {
        CellValue::Empty => String::new(),
        CellValue::Number(n) => number_edit_text(*n, number_format, date1904),
        CellValue::Bool(true) => "TRUE".to_owned(),
        CellValue::Bool(false) => "FALSE".to_owned(),
        CellValue::Error(e) => e.clone(),
        CellValue::Text(t) => {
            let plain = matches!(
                parse_entry(t, date1904),
                Ok(Entry::Value { value: CellValue::Text(ref back), .. }) if back == t
            );
            if plain && !t.is_empty() {
                t.clone()
            } else {
                format!("'{t}")
            }
        }
    }
}

pub(crate) fn number_edit_text(n: f64, code: &str, date1904: bool) -> String {
    if !is_general(code) {
        match format::kind(code) {
            format::Kind::Date { time, date } if n >= 0.0 => {
                let edit = match (date, time || n.fract() != 0.0) {
                    (true, true) => "m/d/yyyy h:mm:ss AM/PM",
                    (true, false) => "m/d/yyyy",
                    (false, _) => "h:mm:ss AM/PM",
                };
                if let Some(s) = format::format_number(n, edit, date1904).text {
                    return s;
                }
            }
            format::Kind::Percent => return format!("{}%", number_to_text(round15(n * 100.0))),
            _ => {}
        }
    }
    number_to_text(n)
}
