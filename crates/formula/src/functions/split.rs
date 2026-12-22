//! TEXTSPLIT, TEXTBEFORE and TEXTAFTER.

use super::{FnResult, val};
use crate::array::Array;
use crate::ast::Expr;
use crate::coerce::{fold_char, to_text, utf16_len};
use crate::eval::{Eval, Operand};
use crate::value::{ErrorKind, Value};

/// Text to search in, with the characters folded when case is ignored.
struct Text {
    chars: Vec<char>,
    compared: Vec<char>,
}

impl Text {
    fn new(s: &str, ignore_case: bool) -> Self {
        let chars: Vec<char> = s.chars().collect();
        let compared = if ignore_case {
            chars.iter().map(|c| fold_char(*c)).collect()
        } else {
            chars.clone()
        };
        Text { chars, compared }
    }

    fn slice(&self, from: usize, to: usize) -> String {
        self.chars[from..to].iter().collect()
    }

    /// The length of the longest delimiter found at a position.
    fn delimiter_at(&self, at: usize, end: usize, delimiters: &[Text]) -> Option<usize> {
        delimiters
            .iter()
            .map(|d| &d.compared)
            .filter(|d| self.compared[at..end].starts_with(d))
            .map(Vec::len)
            .max()
    }

    /// The parts of `from..to` between delimiters.
    fn split(&self, (from, to): (usize, usize), delimiters: &[Text]) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let (mut start, mut at) = (from, from);
        while at < to {
            match self.delimiter_at(at, to, delimiters) {
                Some(len) => {
                    out.push((start, at));
                    at += len;
                    start = at;
                }
                None => at += 1,
            }
        }
        out.push((start, to));
        out
    }
}

fn ignores_case(ev: &Eval, e: Option<&Expr>) -> Result<bool, ErrorKind> {
    match ev.opt_number(e, 0.0)?.trunc() {
        0.0 => Ok(false),
        1.0 => Ok(true),
        _ => Err(ErrorKind::Value),
    }
}

/// One or more delimiters; none when the argument is left empty.
fn delimiters(ev: &Eval, e: Option<&Expr>, ignore_case: bool) -> Result<Vec<Text>, ErrorKind> {
    let mut out = Vec::new();
    if let Some(e) = e.filter(|e| **e != Expr::Missing) {
        ev.for_each(std::slice::from_ref(e), &mut |v, _| {
            out.push(Text::new(&to_text(&v)?, ignore_case));
            if out.len() > 1000 {
                return Err(ErrorKind::Value);
            }
            Ok(())
        })?;
    }
    Ok(out)
}

pub fn textsplit(ev: &Eval, args: &[Expr]) -> FnResult {
    let ignore_case = ignores_case(ev, args.get(4))?;
    let text = Text::new(&ev.text(&args[0])?, ignore_case);
    let across = delimiters(ev, Some(&args[1]), ignore_case)?;
    let down = delimiters(ev, args.get(2), ignore_case)?;
    let ignore_empty = ev.opt_bool(args.get(3), false)?;
    if across.is_empty() && down.is_empty()
        || across.iter().chain(&down).any(|d| d.chars.is_empty())
    {
        return Err(ErrorKind::Value);
    }
    let pad = match args.get(5) {
        None | Some(Expr::Missing) => Value::Error(ErrorKind::NA),
        Some(e) => ev.value(e),
    };
    ev.charge(text.chars.len() as u64 * (across.len() + down.len()) as u64)?;
    let keep = |parts: &mut Vec<(usize, usize)>| {
        if ignore_empty {
            parts.retain(|(a, b)| a < b);
        }
    };
    let mut rows = text.split((0, text.chars.len()), &down);
    keep(&mut rows);
    let mut cells: Vec<Vec<(usize, usize)>> = Vec::with_capacity(rows.len());
    for row in rows {
        let mut parts = text.split(row, &across);
        keep(&mut parts);
        if !parts.is_empty() {
            cells.push(parts);
        }
    }
    let cols = cells.iter().map(Vec::len).max().unwrap_or(0);
    let size = (cells.len() as u32, cols as u32);
    Ok(Array::full(ev, size, &mut |r, c| {
        Ok(match cells[r as usize].get(c as usize) {
            Some((a, b)) => Value::Text(text.slice(*a, *b)),
            None => pad.clone(),
        })
    })?
    .operand())
}

/// Finds the delimiter TEXTBEFORE and TEXTAFTER cut at: where it starts and
/// ends. Occurrences do not overlap, counted from the end if `n` is negative.
fn occurrence(text: &Text, delimiters: &[Text], n: f64, match_end: bool) -> Option<(usize, usize)> {
    let len = text.chars.len();
    let mut left = n.abs();
    if n > 0.0 {
        let mut at = 0;
        while at < len {
            match text.delimiter_at(at, len, delimiters) {
                Some(d) => {
                    left -= 1.0;
                    if left == 0.0 {
                        return Some((at, at + d));
                    }
                    at += d;
                }
                None => at += 1,
            }
        }
        return (match_end && left == 1.0).then_some((len, len));
    }
    let mut end = len;
    while end > 0 {
        let found = delimiters
            .iter()
            .filter(|d| text.compared[..end].ends_with(&d.compared))
            .map(|d| d.compared.len())
            .max();
        match found {
            Some(d) => {
                left -= 1.0;
                if left == 0.0 {
                    return Some((end - d, end));
                }
                end -= d;
            }
            None => end -= 1,
        }
    }
    (match_end && left == 1.0).then_some((0, 0))
}

fn cut(ev: &Eval, args: &[Expr], before: bool) -> FnResult {
    let whole = ev.text(&args[0])?;
    let ignore_case = ignores_case(ev, args.get(3))?;
    let delimiters = delimiters(ev, Some(&args[1]), ignore_case)?;
    let n = match args.get(2) {
        None | Some(Expr::Missing) => 1.0,
        Some(e) => ev.number(e)?.trunc(),
    };
    let match_end = ev.opt_bool(args.get(4), false)?;
    if whole.is_empty() {
        return val("");
    }
    if n == 0.0 || n.abs() > utf16_len(&whole) as f64 {
        return Err(ErrorKind::Value);
    }
    // An empty delimiter is found at once, at the end searched from.
    if delimiters.is_empty() || delimiters.iter().any(|d| d.chars.is_empty()) {
        return val(if before == (n > 0.0) {
            String::new()
        } else {
            whole
        });
    }
    let text = Text::new(&whole, ignore_case);
    ev.charge(text.chars.len() as u64 * delimiters.len() as u64)?;
    match occurrence(&text, &delimiters, n, match_end) {
        Some((start, _)) if before => val(text.slice(0, start)),
        Some((_, end)) => val(text.slice(end, text.chars.len())),
        None => match args.get(5) {
            None | Some(Expr::Missing) => Err(ErrorKind::NA),
            Some(e) => Ok(match ev.eval(e) {
                Operand::Value(Value::Blank) => Operand::Value(Value::Text(String::new())),
                op => op,
            }),
        },
    }
}

pub fn textbefore(ev: &Eval, args: &[Expr]) -> FnResult {
    cut(ev, args, true)
}

pub fn textafter(ev: &Eval, args: &[Expr]) -> FnResult {
    cut(ev, args, false)
}
