//! Text functions. Positions and lengths count UTF-16 units, as Excel does;
//! a cut that would fall inside a surrogate pair leaves the pair out.

use super::{FnResult, num, val};
use crate::ast::Expr;
use crate::coerce::{check_text, fold_char, parse_number, to_text, utf16_len};
use crate::eval::Eval;
use crate::value::{ErrorKind, Value};

/// Byte offset `units` UTF-16 units into `s`. Inside a surrogate pair it
/// moves past the pair when `round_up`, before it otherwise.
fn byte_at(s: &str, units: usize, round_up: bool) -> usize {
    let mut u = 0;
    for (i, c) in s.char_indices() {
        if u >= units {
            return i;
        }
        let w = c.len_utf16();
        if u + w > units {
            return if round_up { i + c.len_utf8() } else { i };
        }
        u += w;
    }
    s.len()
}

/// A count argument: truncated, negative is `#VALUE!`.
fn count_arg(ev: &Eval, e: Option<&Expr>, default: f64) -> Result<usize, ErrorKind> {
    let n = ev.opt_number(e, default)?.trunc();
    if n < 0.0 {
        return Err(ErrorKind::Value);
    }
    Ok(n.min(1e9) as usize)
}

pub fn left(ev: &Eval, args: &[Expr]) -> FnResult {
    let t = ev.text(&args[0])?;
    let n = count_arg(ev, args.get(1), 1.0)?;
    val(&t[..byte_at(&t, n, false)])
}

pub fn right(ev: &Eval, args: &[Expr]) -> FnResult {
    let t = ev.text(&args[0])?;
    let n = count_arg(ev, args.get(1), 1.0)?;
    let start = utf16_len(&t).saturating_sub(n);
    val(&t[byte_at(&t, start, true)..])
}

pub fn mid(ev: &Eval, args: &[Expr]) -> FnResult {
    let t = ev.text(&args[0])?;
    let start = ev.number(&args[1])?.trunc();
    if start < 1.0 {
        return Err(ErrorKind::Value);
    }
    let start = start.min(1e9) as usize - 1;
    let n = count_arg(ev, Some(&args[2]), 0.0)?;
    let from = byte_at(&t, start, true);
    let to = byte_at(&t, start + n, false);
    val(if to > from { &t[from..to] } else { "" })
}

pub fn len(ev: &Eval, args: &[Expr]) -> FnResult {
    num(utf16_len(&ev.text(&args[0])?) as f64)
}

pub fn trim(ev: &Eval, args: &[Expr]) -> FnResult {
    let t = ev.text(&args[0])?;
    val(t
        .split(' ')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" "))
}

pub fn upper(ev: &Eval, args: &[Expr]) -> FnResult {
    val(check_text(ev.text(&args[0])?.to_uppercase())?)
}

pub fn lower(ev: &Eval, args: &[Expr]) -> FnResult {
    val(check_text(ev.text(&args[0])?.to_lowercase())?)
}

pub fn proper(ev: &Eval, args: &[Expr]) -> FnResult {
    let t = ev.text(&args[0])?;
    let mut out = String::with_capacity(t.len());
    let mut after_letter = false;
    for c in t.chars() {
        if c.is_alphabetic() {
            if after_letter {
                out.extend(c.to_lowercase());
            } else {
                out.extend(c.to_uppercase());
            }
            after_letter = true;
        } else {
            out.push(c);
            after_letter = false;
        }
    }
    val(check_text(out)?)
}

fn push_checked(out: &mut String, s: &str) -> Result<(), ErrorKind> {
    out.push_str(s);
    if out.len() > crate::coerce::MAX_TEXT_UNITS && utf16_len(out) > crate::coerce::MAX_TEXT_UNITS {
        return Err(ErrorKind::Value);
    }
    Ok(())
}

pub fn concat(ev: &Eval, args: &[Expr]) -> FnResult {
    let mut out = String::new();
    ev.for_each(args, &mut |v, _| push_checked(&mut out, &to_text(&v)?))?;
    val(out)
}

pub fn textjoin(ev: &Eval, args: &[Expr]) -> FnResult {
    let delimiter = ev.text(&args[0])?;
    let ignore_empty = ev.boolean(&args[1])?;
    let mut out = String::new();
    let mut first = true;
    ev.for_each(&args[2..], &mut |v, _| {
        let s = to_text(&v)?;
        if ignore_empty && s.is_empty() {
            return Ok(());
        }
        if !first {
            push_checked(&mut out, &delimiter)?;
        }
        first = false;
        push_checked(&mut out, &s)
    })?;
    val(out)
}

pub fn substitute(ev: &Eval, args: &[Expr]) -> FnResult {
    let t = ev.text(&args[0])?;
    let old = ev.text(&args[1])?;
    let new = ev.text(&args[2])?;
    if old.is_empty() {
        return val(t);
    }
    let result = match args.get(3) {
        None => t.replace(&old, &new),
        Some(e) => {
            let n = ev.number(e)?.trunc();
            if n < 1.0 {
                return Err(ErrorKind::Value);
            }
            match t.match_indices(&old).nth((n.min(1e9) as usize) - 1) {
                Some((at, _)) => format!("{}{}{}", &t[..at], new, &t[at + old.len()..]),
                None => t,
            }
        }
    };
    val(check_text(result)?)
}

/// The start position argument of FIND and SEARCH as a UTF-16 offset.
fn start_arg(ev: &Eval, e: Option<&Expr>, within: &str) -> Result<usize, ErrorKind> {
    let start = ev.opt_number(e, 1.0)?.trunc();
    if start < 1.0 || start > utf16_len(within) as f64 + 1.0 {
        return Err(ErrorKind::Value);
    }
    Ok(start as usize - 1)
}

pub fn find(ev: &Eval, args: &[Expr]) -> FnResult {
    let needle = ev.text(&args[0])?;
    let within = ev.text(&args[1])?;
    let start = start_arg(ev, args.get(2), &within)?;
    let from = byte_at(&within, start, true);
    match within[from..].find(&needle) {
        Some(at) => num((utf16_len(&within[..from + at]) + 1) as f64),
        None => Err(ErrorKind::Value),
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Pat {
    Char(char),
    One,
    Many,
}

/// Compiles `?`, `*` and `~` escapes, folding case.
pub(crate) fn wildcard_pattern(p: &str) -> Vec<Pat> {
    let mut out = Vec::new();
    let mut chars = p.chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '~' => match chars.next() {
                Some(n) => Pat::Char(fold_char(n)),
                None => Pat::Char('~'),
            },
            '?' => Pat::One,
            '*' => Pat::Many,
            c => Pat::Char(fold_char(c)),
        });
    }
    out
}

/// Whole-text match of a compiled pattern against case-folded characters.
pub(crate) fn wildcard_match(pattern: &[Pat], text: &[char]) -> bool {
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        match pattern.get(p) {
            Some(Pat::Many) => {
                star = Some((p, t));
                p += 1;
            }
            Some(Pat::One) => {
                p += 1;
                t += 1;
            }
            Some(Pat::Char(c)) if *c == text[t] => {
                p += 1;
                t += 1;
            }
            _ => match star {
                Some((sp, st)) => {
                    p = sp + 1;
                    t = st + 1;
                    star = Some((sp, st + 1));
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|x| *x == Pat::Many)
}

pub(crate) fn folded(s: &str) -> Vec<char> {
    s.chars().map(fold_char).collect()
}

pub fn search(ev: &Eval, args: &[Expr]) -> FnResult {
    let needle = ev.text(&args[0])?;
    let within = ev.text(&args[1])?;
    let start = start_arg(ev, args.get(2), &within)?;
    let mut pattern = wildcard_pattern(&needle);
    pattern.push(Pat::Many);
    let text: Vec<char> = folded(&within);
    let mut units = 0;
    for (i, c) in within.chars().enumerate() {
        if units >= start && wildcard_match(&pattern, &text[i..]) {
            return num((units + 1) as f64);
        }
        units += c.len_utf16();
    }
    if units >= start && pattern.iter().all(|p| *p == Pat::Many) {
        return num((start + 1) as f64);
    }
    Err(ErrorKind::Value)
}

pub fn value(ev: &Eval, args: &[Expr]) -> FnResult {
    match ev.value(&args[0]) {
        Value::Number(n) => num(n),
        Value::Blank => num(0.0),
        Value::Text(t) => num(parse_number(&t, ev.date1904()).ok_or(ErrorKind::Value)?),
        Value::Bool(_) => Err(ErrorKind::Value),
        Value::Error(k) => Err(k),
    }
}
