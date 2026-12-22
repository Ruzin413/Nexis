//! A1 references, and the little formula rewriting a file layer needs:
//! moving a shared formula to a dependent cell, and following a renamed or
//! removed sheet in defined names.

use ed_model::sheet::CellRef;
use ed_model::sheet_ops::{MAX_COLS, MAX_ROWS};

/// Zero-based column for letters such as `AB`.
pub(crate) fn col_from_letters(letters: &str) -> Option<u32> {
    if letters.is_empty() || letters.len() > 3 {
        return None;
    }
    let mut n: u32 = 0;
    for b in letters.bytes() {
        if !b.is_ascii_alphabetic() {
            return None;
        }
        n = n * 26 + u32::from(b.to_ascii_uppercase() - b'A' + 1);
    }
    (n <= MAX_COLS).then(|| n - 1)
}

pub(crate) fn col_letters(col: u32) -> String {
    let mut n = col + 1;
    let mut out = Vec::new();
    while n > 0 {
        let d = (n - 1) % 26;
        out.push(b'A' + d as u8);
        n = (n - 1) / 26;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// Parses `B7`; `$` markers are not allowed here.
pub(crate) fn parse_cell(s: &str) -> Option<CellRef> {
    let split = s.find(|c: char| c.is_ascii_digit())?;
    let col = col_from_letters(&s[..split])?;
    let row = parse_row(&s[split..])?;
    Some(CellRef { row, col })
}

/// Zero-based row from a one-based number.
fn parse_row(s: &str) -> Option<u32> {
    if s.is_empty() || s.len() > 7 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u32 = s.parse().ok()?;
    (1..=MAX_ROWS).contains(&n).then(|| n - 1)
}

pub(crate) fn cell_name(at: CellRef) -> String {
    format!("{}{}", col_letters(at.col), at.row + 1)
}

/// A token of formula text, as far as rewriting needs to know.
enum Token<'a> {
    /// Copied unchanged: operators, numbers, strings, brackets, spaces.
    Other(&'a str),
    /// A run of name characters: a reference, name, function or sheet.
    Word(&'a str),
    /// `'Sheet name'` with its quotes.
    Quoted(&'a str),
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$' | '.' | '\\' | '?')
}

fn tokens(f: &str) -> Vec<Token<'_>> {
    let mut out = Vec::new();
    let mut i = 0;
    let b = f.as_bytes();
    while i < f.len() {
        let c = f[i..].chars().next().unwrap_or(' ');
        let start = i;
        match c {
            '"' | '\'' => {
                i += 1;
                while i < f.len() {
                    if b[i] == c as u8 {
                        if b.get(i + 1) == Some(&(c as u8)) {
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                if c == '"' {
                    out.push(Token::Other(&f[start..i]));
                } else {
                    out.push(Token::Quoted(&f[start..i]));
                }
            }
            '[' => {
                let mut depth = 0;
                while i < f.len() {
                    match b[i] {
                        // The next one is part of a column's name.
                        b'\'' => i += 1,
                        b'[' => depth += 1,
                        b']' => {
                            depth -= 1;
                            if depth == 0 {
                                i += 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
                out.push(Token::Other(&f[start..i.min(f.len())]));
            }
            c if is_word_char(c) => {
                while let Some(c) = f[i..].chars().next() {
                    if !is_word_char(c) {
                        break;
                    }
                    i += c.len_utf8();
                }
                out.push(Token::Word(&f[start..i]));
            }
            c => {
                i += c.len_utf8();
                out.push(Token::Other(&f[start..i]));
            }
        }
    }
    out
}

/// `$A$1`-style parts of a reference word.
struct Part {
    col_abs: bool,
    col: Option<u32>,
    row_abs: bool,
    row: Option<u32>,
}

/// Parses `A1`, `$A1`, `A$1`, a column `A` or a row `1`, each with `$`.
fn parse_part(w: &str) -> Option<Part> {
    let (col_abs, rest) = match w.strip_prefix('$') {
        Some(r) => (true, r),
        None => (false, w),
    };
    let letters_end = rest
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(rest.len());
    let letters = &rest[..letters_end];
    let rest = &rest[letters_end..];
    let (row_abs, digits) = match rest.strip_prefix('$') {
        Some(r) => (true, r),
        None => (false, rest),
    };
    let col = if letters.is_empty() {
        None
    } else {
        Some(col_from_letters(letters)?)
    };
    let row = if digits.is_empty() {
        None
    } else {
        Some(parse_row(digits)?)
    };
    match (col, row) {
        (None, None) => None,
        // `$` before digits only belongs to a row like `$1`.
        (None, Some(_)) if row_abs => None,
        (None, Some(_)) => Some(Part {
            col_abs: false,
            col: None,
            row_abs: col_abs,
            row,
        }),
        (Some(_), None) if row_abs => None,
        _ => Some(Part {
            col_abs,
            col,
            row_abs,
            row,
        }),
    }
}

fn shift(v: u32, by: i64, abs: bool, limit: u32) -> Option<u32> {
    if abs {
        return Some(v);
    }
    let n = i64::from(v) + by;
    (0..i64::from(limit)).contains(&n).then_some(n as u32)
}

fn write_part(p: &Part, dr: i64, dc: i64) -> Option<String> {
    let mut out = String::new();
    if let Some(col) = p.col {
        if p.col_abs {
            out.push('$');
        }
        out.push_str(&col_letters(shift(col, dc, p.col_abs, MAX_COLS)?));
    }
    if let Some(row) = p.row {
        if p.row_abs {
            out.push('$');
        }
        out.push_str(&(shift(row, dr, p.row_abs, MAX_ROWS)? + 1).to_string());
    }
    Some(out)
}

/// Moves the relative references of a shared formula by `dr` rows and `dc`
/// columns, as Excel does for the cells that share it. A reference that
/// leaves the sheet becomes `#REF!`.
pub(crate) fn translate(formula: &str, dr: i64, dc: i64) -> String {
    let toks = tokens(formula);
    let mut out = String::with_capacity(formula.len());
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Token::Word(w) => {
                let next = |k: usize| match toks.get(k) {
                    Some(Token::Other(s)) => s.chars().next(),
                    _ => None,
                };
                let follows = next(i + 1);
                if follows == Some('(') || follows == Some('!') {
                    out.push_str(w);
                    i += 1;
                    continue;
                }
                // A word after `!` or a start of text is a reference candidate.
                let first_digit = w.starts_with(|c: char| c.is_ascii_digit());
                let range_end = match (follows, toks.get(i + 2)) {
                    (Some(':'), Some(Token::Word(w2))) => Some(*w2),
                    _ => None,
                };
                let a = parse_part(w);
                // A lone column (`A`) or row (`1`) only counts inside `A:B`.
                let whole = |p: &Part| p.col.is_some() && p.row.is_some();
                match (a, range_end.and_then(parse_part)) {
                    (Some(a), Some(b)) if !whole(&a) && !whole(&b) && same_kind(&a, &b) => {
                        match (write_part(&a, dr, dc), write_part(&b, dr, dc)) {
                            (Some(x), Some(y)) => out.push_str(&format!("{x}:{y}")),
                            _ => out.push_str("#REF!"),
                        }
                        i += 3;
                        continue;
                    }
                    (Some(a), _) if whole(&a) && !first_digit => {
                        out.push_str(&write_part(&a, dr, dc).unwrap_or_else(|| "#REF!".into()));
                    }
                    _ => out.push_str(w),
                }
                i += 1;
            }
            Token::Other(s) | Token::Quoted(s) => {
                out.push_str(s);
                i += 1;
            }
        }
    }
    out
}

fn same_kind(a: &Part, b: &Part) -> bool {
    a.col.is_some() == b.col.is_some() && a.row.is_some() == b.row.is_some()
}

/// A sheet name as it must appear before `!` in a formula.
pub(crate) fn quote_sheet(name: &str) -> String {
    let simple = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
        && parse_part(name).is_none_or(|p| p.col.is_none() || p.row.is_none())
        && !name.eq_ignore_ascii_case("TRUE")
        && !name.eq_ignore_ascii_case("FALSE");
    if simple {
        name.to_string()
    } else {
        format!("'{}'", name.replace('\'', "''"))
    }
}

/// Rewrites `Old!` and `'Old'!` sheet prefixes, all at once: `names` maps
/// a lowercased old name to the new name, or to `None` for a removed sheet,
/// whose references become `#REF!`.
pub(crate) fn rename_sheets(
    formula: &str,
    names: &std::collections::HashMap<String, Option<String>>,
) -> String {
    let toks = tokens(formula);
    let mut out = String::with_capacity(formula.len());
    for (i, t) in toks.iter().enumerate() {
        let bang = matches!(toks.get(i + 1), Some(Token::Other(s)) if s.starts_with('!'));
        let after_book = i > 0 && matches!(&toks[i - 1], Token::Other(s) if s.starts_with('['));
        let name = match t {
            Token::Word(w) => Some(w.to_string()),
            Token::Quoted(q) if q.len() >= 2 => Some(q[1..q.len() - 1].replace("''", "'")),
            _ => None,
        };
        let target = name
            .filter(|_| bang && !after_book)
            .and_then(|n| names.get(&n.to_lowercase()));
        match (target, t) {
            (Some(Some(new)), _) => out.push_str(&quote_sheet(new)),
            // The `!` that follows completes `#REF!`.
            (Some(None), _) => out.push_str("#REF"),
            (None, Token::Word(s) | Token::Quoted(s) | Token::Other(s)) => out.push_str(s),
        }
    }
    out
}
