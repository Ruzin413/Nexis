//! Text functions. Positions and lengths count UTF-16 units, as Excel does;
//! a cut that would fall inside a surrogate pair leaves the pair out.

use super::math::{Rounding, round_decimal};
use super::number_format::format_value;
use super::{FnResult, num, val};
use crate::ast::Expr;
use crate::coerce::{
    MAX_TEXT_UNITS, check_text, fold_char, join_text, parse_number, to_text, utf16_len,
};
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

/// Upper case, one character for one as in Excel: `ß` stays.
fn upper_char(c: char) -> char {
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(u), None) => u,
        _ => c,
    }
}

fn lower_char(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

pub fn upper(ev: &Eval, args: &[Expr]) -> FnResult {
    val(ev
        .text(&args[0])?
        .chars()
        .map(upper_char)
        .collect::<String>())
}

pub fn lower(ev: &Eval, args: &[Expr]) -> FnResult {
    val(ev
        .text(&args[0])?
        .chars()
        .map(lower_char)
        .collect::<String>())
}

pub fn proper(ev: &Eval, args: &[Expr]) -> FnResult {
    let t = ev.text(&args[0])?;
    let mut out = String::with_capacity(t.len());
    let mut after_letter = false;
    for c in t.chars() {
        if c.is_alphabetic() {
            out.push(if after_letter {
                lower_char(c)
            } else {
                upper_char(c)
            });
            after_letter = true;
        } else {
            out.push(c);
            after_letter = false;
        }
    }
    val(out)
}

/// Appends for CONCAT and TEXTJOIN, which give `#CALC!` for too long a text.
fn push_checked(out: &mut String, s: &str) -> Result<(), ErrorKind> {
    out.push_str(s);
    if out.len() > MAX_TEXT_UNITS && utf16_len(out) > MAX_TEXT_UNITS {
        return Err(ErrorKind::Calc);
    }
    Ok(())
}

pub fn concat(ev: &Eval, args: &[Expr]) -> FnResult {
    let mut out = String::new();
    ev.for_each(args, &mut |v, _| push_checked(&mut out, &to_text(&v)?))?;
    val(out)
}

pub fn concatenate(ev: &Eval, args: &[Expr]) -> FnResult {
    let mut out = String::new();
    for a in args {
        out = join_text(out, &ev.text(a)?);
    }
    val(out)
}

pub fn textjoin(ev: &Eval, args: &[Expr]) -> FnResult {
    let mut delimiters = Vec::new();
    ev.for_each(&args[..1], &mut |v, _| {
        delimiters.push(to_text(&v)?);
        Ok(())
    })?;
    let ignore_empty = ev.boolean(&args[1])?;
    let mut out = String::new();
    let mut joined = 0;
    ev.for_each(&args[2..], &mut |v, _| {
        let s = to_text(&v)?;
        if ignore_empty && s.is_empty() {
            return Ok(());
        }
        if joined > 0 && !delimiters.is_empty() {
            push_checked(&mut out, &delimiters[(joined - 1) % delimiters.len()])?;
        }
        joined += 1;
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
        None => {
            let mut out = String::new();
            for (i, part) in t.split(&old).enumerate() {
                if i > 0 {
                    push_checked(&mut out, &new).map_err(|_| ErrorKind::Value)?;
                }
                out.push_str(part);
            }
            out
        }
        Some(e) => {
            let n = ev.number(e)?.trunc();
            if n < 1.0 {
                return Err(ErrorKind::Value);
            }
            // Overlapping matches count: the second "aa" in "aaaa" is at 2.
            let found = t
                .char_indices()
                .filter(|(i, _)| t[*i..].starts_with(&old))
                .nth((n.min(1e9) as usize) - 1);
            match found {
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
    let first_star = pattern.iter().position(|p| *p == Pat::Many).unwrap_or(0);
    let (head, tail) = pattern.split_at(first_star);
    let mut units = 0;
    for (i, c) in within.chars().enumerate() {
        let rest = &text[i..];
        if units >= start && rest.len() >= head.len() && {
            let mut pairs = head.iter().zip(rest);
            pairs.all(|(p, c)| *p == Pat::One || *p == Pat::Char(*c))
        } {
            // If the part from the first star on is not in the rest, it is not
            // in any shorter rest either.
            if wildcard_match(tail, &rest[head.len()..]) {
                return num((units + 1) as f64);
            }
            return Err(ErrorKind::Value);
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

pub fn replace(ev: &Eval, args: &[Expr]) -> FnResult {
    let t = ev.text(&args[0])?;
    let start = ev.number(&args[1])?.trunc();
    let n = count_arg(ev, Some(&args[2]), 0.0)?;
    let new = ev.text(&args[3])?;
    if start < 1.0 {
        return Err(ErrorKind::Value);
    }
    let start = start.min(1e9) as usize - 1;
    let from = byte_at(&t, start, false);
    let to = byte_at(&t, start + n, true).max(from);
    val(check_text(format!("{}{}{}", &t[..from], new, &t[to..]))?)
}

pub fn text(ev: &Eval, args: &[Expr]) -> FnResult {
    let v = ev.value(&args[0]);
    if let Value::Error(k) = v {
        return Err(k);
    }
    val(format_value(&v, &ev.text(&args[1])?, ev.date1904())?)
}

pub fn exact(ev: &Eval, args: &[Expr]) -> FnResult {
    val(ev.text(&args[0])? == ev.text(&args[1])?)
}

pub fn rept(ev: &Eval, args: &[Expr]) -> FnResult {
    let t = ev.text(&args[0])?;
    let n = count_arg(ev, Some(&args[1]), 0.0)?;
    if t.is_empty() {
        return val("");
    }
    if n > MAX_TEXT_UNITS || n * utf16_len(&t) > MAX_TEXT_UNITS {
        return Err(ErrorKind::Value);
    }
    val(t.repeat(n))
}

/// Characters 128 to 159 of Windows-1252, which CHAR and CODE use. The five
/// codes it leaves undefined stand for themselves.
const CP1252: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}',
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

pub fn char_(ev: &Eval, args: &[Expr]) -> FnResult {
    let n = ev.number(&args[0])?.trunc();
    if !(1.0..=255.0).contains(&n) {
        return Err(ErrorKind::Value);
    }
    let n = n as u8;
    let c = match n {
        128..=159 => CP1252[usize::from(n - 128)],
        n => char::from(n),
    };
    val(c.to_string())
}

pub fn code(ev: &Eval, args: &[Expr]) -> FnResult {
    let t = ev.text(&args[0])?;
    let c = t.chars().next().ok_or(ErrorKind::Value)?;
    let code = match CP1252.iter().position(|x| *x == c) {
        Some(i) => i as u32 + 128,
        None if u32::from(c) < 128 || (160..256).contains(&u32::from(c)) => c.into(),
        // Excel's stand-in for a character the code page does not have.
        None => u32::from('?'),
    };
    num(f64::from(code))
}

pub fn unichar(ev: &Eval, args: &[Expr]) -> FnResult {
    let n = ev.number(&args[0])?.trunc();
    if !(1.0..=1_114_111.0).contains(&n) {
        return Err(ErrorKind::Value);
    }
    let n = n as u32;
    match char::from_u32(n) {
        Some(c) if n & 0xfffe != 0xfffe => val(c.to_string()),
        _ => Err(ErrorKind::NA),
    }
}

pub fn unicode(ev: &Eval, args: &[Expr]) -> FnResult {
    let t = ev.text(&args[0])?;
    num(f64::from(u32::from(
        t.chars().next().ok_or(ErrorKind::Value)?,
    )))
}

/// Text without control characters.
pub fn clean(ev: &Eval, args: &[Expr]) -> FnResult {
    let text = ev.text(&args[0])?;
    let kept = |c: &char| *c >= ' ' && !('\u{80}'..='\u{9f}').contains(c);
    val(text.chars().filter(kept).collect::<String>())
}

/// A number rounded and written with a fixed number of decimals.
fn with_decimals(x: f64, decimals: f64, commas: bool) -> Result<String, ErrorKind> {
    let decimals = decimals.trunc();
    if decimals > 127.0 {
        return Err(ErrorKind::Value);
    }
    let decimals = decimals.max(-400.0) as i32;
    let rounded = round_decimal(x.abs(), decimals, Rounding::HalfAway);
    let text = format!("{rounded:.*}", decimals.max(0) as usize);
    if !commas {
        return Ok(text);
    }
    let (whole, rest) = text.split_at(text.find('.').unwrap_or(text.len()));
    let mut out = String::with_capacity(text.len() + whole.len() / 3);
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    Ok(out + rest)
}

fn is_zero(digits: &str) -> bool {
    !digits.bytes().any(|b| (b'1'..=b'9').contains(&b))
}

pub fn fixed(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.number(&args[0])?;
    let decimals = ev.opt_number(args.get(1), 2.0)?;
    let plain = ev.opt_bool(args.get(2), false)?;
    let digits = with_decimals(x, decimals, !plain)?;
    val(if x < 0.0 && !is_zero(&digits) {
        format!("-{digits}")
    } else {
        digits
    })
}

pub fn dollar(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.number(&args[0])?;
    let digits = with_decimals(x, ev.opt_number(args.get(1), 2.0)?, true)?;
    val(if x < 0.0 && !is_zero(&digits) {
        format!("(${digits})")
    } else {
        format!("${digits}")
    })
}

/// Reads a number written with the given separators, whatever the language.
pub fn numbervalue(ev: &Eval, args: &[Expr]) -> FnResult {
    let text = ev.text(&args[0])?;
    let separator = |i: usize, default: char| match args.get(i) {
        None => Ok(default),
        Some(e) => ev.text(e)?.chars().next().ok_or(ErrorKind::Value),
    };
    let decimal = separator(1, '.')?;
    // Without its own, thousands keep out of the way of the decimal comma.
    let group = separator(2, if decimal == ',' { '.' } else { ',' })?;
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if text.is_empty() {
        return num(0.0);
    }
    let number = text.trim_end_matches('%');
    let percents = (text.len() - number.len()) as i32;
    let mut plain = String::with_capacity(number.len());
    let mut seen_decimal = false;
    for c in number.chars() {
        if c == decimal {
            if std::mem::replace(&mut seen_decimal, true) {
                return Err(ErrorKind::Value);
            }
            plain.push('.');
        } else if c == group {
            if seen_decimal {
                return Err(ErrorKind::Value);
            }
        } else if c.is_ascii_digit() || matches!(c, '+' | '-' | 'e' | 'E') {
            plain.push(c);
        } else {
            return Err(ErrorKind::Value);
        }
    }
    let n: f64 = plain.parse().map_err(|_| ErrorKind::Value)?;
    num(n / 10f64.powi(2 * percents.min(200)))
}
