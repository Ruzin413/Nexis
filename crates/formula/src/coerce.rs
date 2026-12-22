//! Conversions between values, and comparison.

use std::cmp::Ordering;

use crate::date;
use crate::value::{ErrorKind, Value};

/// Longest text a formula may produce, in UTF-16 units.
pub(crate) const MAX_TEXT_UNITS: usize = 32_767;

pub(crate) fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

pub(crate) fn check_text(s: String) -> Result<String, ErrorKind> {
    if s.len() > MAX_TEXT_UNITS && utf16_len(&s) > MAX_TEXT_UNITS {
        Err(ErrorKind::Value)
    } else {
        Ok(s)
    }
}

/// Joins texts as `&` and CONCATENATE do: what goes past the longest text a
/// cell can hold is cut off, keeping whole characters.
pub(crate) fn join_text(mut a: String, b: &str) -> String {
    a.push_str(b);
    if a.len() > MAX_TEXT_UNITS && utf16_len(&a) > MAX_TEXT_UNITS {
        let mut units = 0;
        let end = a
            .char_indices()
            .find(|(_, c)| {
                units += c.len_utf16();
                units > MAX_TEXT_UNITS
            })
            .map_or(a.len(), |(i, _)| i);
        a.truncate(end);
    }
    a
}

/// Mantissa digits (15, no trailing zeros) and decimal exponent of |x|.
fn digits15(x: f64) -> (Vec<u8>, i32) {
    let s = format!("{:.14e}", x.abs());
    let (mantissa, exp) = s.split_once('e').unwrap_or((&s, "0"));
    let mut digits: Vec<u8> = mantissa
        .bytes()
        .filter(u8::is_ascii_digit)
        .map(|b| b - b'0')
        .collect();
    while digits.len() > 1 && digits.last() == Some(&0) {
        digits.pop();
    }
    (digits, exp.parse().unwrap_or(0))
}

/// Text form of a number, as `=x&""` gives it: up to 15 significant digits.
pub fn number_to_text(x: f64) -> String {
    if x == 0.0 || !x.is_finite() {
        return "0".to_string();
    }
    let (digits, exp) = digits15(x);
    let mut out = String::new();
    if x < 0.0 {
        out.push('-');
    }
    let digit = |d: &u8| char::from(b'0' + d);
    if !(-10..15).contains(&exp) {
        out.push(digit(&digits[0]));
        if digits.len() > 1 {
            out.push('.');
            out.extend(digits[1..].iter().map(digit));
        }
        out.push_str(&format!(
            "E{}{:02}",
            if exp < 0 { '-' } else { '+' },
            exp.abs()
        ));
    } else if exp >= 0 {
        let int_len = exp as usize + 1;
        for i in 0..int_len {
            out.push(digits.get(i).map_or('0', digit));
        }
        if digits.len() > int_len {
            out.push('.');
            out.extend(digits[int_len..].iter().map(digit));
        }
    } else {
        out.push_str("0.");
        for _ in 0..(-exp - 1) {
            out.push('0');
        }
        out.extend(digits.iter().map(digit));
    }
    out
}

/// Rounds to 15 significant digits, the precision Excel shows and compares at.
pub(crate) fn round15(x: f64) -> f64 {
    format!("{x:.14e}").parse().unwrap_or(x)
}

/// Numbers that agree to 15 significant digits are equal, so `0.1+0.2=0.3` holds.
pub(crate) fn num_cmp(a: f64, b: f64) -> Ordering {
    if a == b {
        return Ordering::Equal;
    }
    let scale = a.abs().max(b.abs());
    if (a - b).abs() <= scale * 1e-14 && round15(a) == round15(b) {
        return Ordering::Equal;
    }
    a.partial_cmp(&b).unwrap_or(Ordering::Equal)
}

fn fold(c: char) -> char {
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(l), None) => l,
        _ => c,
    }
}

/// One character case-folded, keeping the character count unchanged.
pub(crate) fn fold_char(c: char) -> char {
    fold(c)
}

/// Case-insensitive text order.
pub(crate) fn text_cmp(a: &str, b: &str) -> Ordering {
    a.chars().map(fold).cmp(b.chars().map(fold))
}

pub(crate) fn text_eq(a: &str, b: &str) -> bool {
    text_cmp(a, b) == Ordering::Equal
}

fn type_rank(v: &Value) -> u8 {
    match v {
        Value::Number(_) | Value::Blank => 0,
        Value::Text(_) => 1,
        Value::Bool(_) => 2,
        Value::Error(_) => 3,
    }
}

/// Excel's order for non-error values: numbers, then text, then booleans.
/// A blank takes the type of the other side.
pub(crate) fn compare(a: &Value, b: &Value) -> Ordering {
    use Value::*;
    match (a, b) {
        (Blank, Blank) => Ordering::Equal,
        (Blank, Number(y)) => num_cmp(0.0, *y),
        (Number(x), Blank) => num_cmp(*x, 0.0),
        (Blank, Text(y)) => text_cmp("", y),
        (Text(x), Blank) => text_cmp(x, ""),
        (Blank, Bool(y)) => false.cmp(y),
        (Bool(x), Blank) => x.cmp(&false),
        (Number(x), Number(y)) => num_cmp(*x, *y),
        (Text(x), Text(y)) => text_cmp(x, y),
        (Bool(x), Bool(y)) => x.cmp(y),
        _ => type_rank(a).cmp(&type_rank(b)),
    }
}

pub(crate) fn to_number(v: &Value, date1904: bool) -> Result<f64, ErrorKind> {
    match v {
        Value::Number(n) => Ok(*n),
        Value::Blank => Ok(0.0),
        Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Value::Text(t) => parse_number(t, date1904).ok_or(ErrorKind::Value),
        Value::Error(e) => Err(*e),
    }
}

pub(crate) fn to_text(v: &Value) -> Result<String, ErrorKind> {
    match v {
        Value::Number(n) => Ok(number_to_text(*n)),
        Value::Blank => Ok(String::new()),
        Value::Bool(true) => Ok("TRUE".to_string()),
        Value::Bool(false) => Ok("FALSE".to_string()),
        Value::Text(t) => Ok(t.clone()),
        Value::Error(e) => Err(*e),
    }
}

pub(crate) fn to_bool(v: &Value) -> Result<bool, ErrorKind> {
    match v {
        Value::Bool(b) => Ok(*b),
        Value::Number(n) => Ok(*n != 0.0),
        Value::Blank => Ok(false),
        Value::Text(t) if t.eq_ignore_ascii_case("TRUE") => Ok(true),
        Value::Text(t) if t.eq_ignore_ascii_case("FALSE") => Ok(false),
        Value::Text(_) => Err(ErrorKind::Value),
        Value::Error(e) => Err(*e),
    }
}

/// Reads text as a number the way Excel coerces it: `1,000`, `$5`, `50%`,
/// `(3)`, `1e3`, and US-style dates and times such as `2/14/2008`,
/// `2008-02-14`, `15-Apr-2011`, `Jan 2010` and `4:30 PM`, and `1 1/2`.
pub fn parse_number(text: &str, date1904: bool) -> Option<f64> {
    let t = text.trim_matches(' ');
    if t.is_empty() || t.len() > 255 {
        return None;
    }
    parse_plain(t).or_else(|| parse_date_time(t, date1904))
}

/// Largest number Excel reads above or below the line in `1 1/2`.
const MAX_FRACTION_PART: u32 = 32_767;

fn parse_plain(t: &str) -> Option<f64> {
    let mut s = t;
    let mut negative = false;
    if let Some(inner) = s.strip_prefix('(').and_then(|r| r.strip_suffix(')')) {
        negative = true;
        s = inner.trim_matches(' ');
    }
    let mut percent = false;
    if let Some(rest) = s.strip_suffix('%') {
        percent = true;
        s = rest.trim_end_matches(' ');
    }
    let (mut seen_sign, mut seen_currency) = (false, false);
    loop {
        if !seen_sign && let Some(c @ ('-' | '+')) = s.chars().next() {
            if c == '-' {
                if negative {
                    return None;
                }
                negative = true;
            }
            seen_sign = true;
            s = s[1..].trim_start_matches(' ');
        } else if !seen_currency && let Some(rest) = s.strip_prefix('$') {
            seen_currency = true;
            s = rest.trim_start_matches(' ');
        } else {
            break;
        }
    }
    let b = s.as_bytes();
    let mut clean = String::with_capacity(b.len());
    let mut i = 0;
    let mut int_digits = 0;
    let mut group: Option<usize> = None;
    while i < b.len() {
        match b[i] {
            c @ b'0'..=b'9' => {
                clean.push(char::from(c));
                int_digits += 1;
                if let Some(g) = group.as_mut() {
                    *g += 1;
                }
            }
            b',' => {
                if int_digits == 0 || group.is_some_and(|g| g != 3) {
                    return None;
                }
                group = Some(0);
            }
            _ => break,
        }
        i += 1;
    }
    if group.is_some_and(|g| g != 3) {
        return None;
    }
    if int_digits > 0
        && let Some((top, bottom)) = s[i..].strip_prefix(' ').and_then(|f| f.split_once('/'))
    {
        let part = |t: &str| digits_value(t, 5).filter(|n| *n <= MAX_FRACTION_PART);
        let fraction = f64::from(part(top)?) / f64::from(part(bottom).filter(|n| *n > 0)?);
        let v = (clean.parse::<f64>().ok()? + fraction) / if percent { 100.0 } else { 1.0 };
        return Some(if negative { -v } else { v });
    }
    let mut frac_digits = 0;
    if b.get(i) == Some(&b'.') {
        clean.push('.');
        i += 1;
        while let Some(c @ b'0'..=b'9') = b.get(i) {
            clean.push(char::from(*c));
            frac_digits += 1;
            i += 1;
        }
    }
    if int_digits + frac_digits == 0 {
        return None;
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        clean.push('e');
        i += 1;
        if let Some(c @ (b'+' | b'-')) = b.get(i) {
            clean.push(char::from(*c));
            i += 1;
        }
        let start = i;
        while let Some(c @ b'0'..=b'9') = b.get(i) {
            clean.push(char::from(*c));
            i += 1;
        }
        if i == start {
            return None;
        }
    }
    if i != b.len() {
        return None;
    }
    let mut v: f64 = clean.parse().ok()?;
    if !v.is_finite() {
        return None;
    }
    if percent {
        v /= 100.0;
    }
    Some(if negative { -v } else { v })
}

pub(crate) fn parse_date_time(t: &str, date1904: bool) -> Option<f64> {
    if let Some(v) = parse_time(t) {
        return Some(v);
    }
    if let Some(d) = parse_date(t, date1904) {
        return Some(d as f64);
    }
    for (i, _) in t.match_indices(' ') {
        let (left, right) = (t[..i].trim_end(), t[i + 1..].trim_start());
        if let (Some(d), Some(time)) = (parse_date(left, date1904), parse_time(right)) {
            return Some(d as f64 + time);
        }
    }
    None
}

fn digits_value(s: &str, max_len: usize) -> Option<u32> {
    if s.is_empty() || s.len() > max_len || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn parse_time(t: &str) -> Option<f64> {
    let lower = t.to_ascii_lowercase();
    let (body, pm) = if let Some(b) = lower.strip_suffix("am").or_else(|| lower.strip_suffix('a')) {
        (b.trim_end(), Some(false))
    } else if let Some(b) = lower.strip_suffix("pm").or_else(|| lower.strip_suffix('p')) {
        (b.trim_end(), Some(true))
    } else {
        (lower.as_str(), None)
    };
    let parts: Vec<&str> = body.split(':').collect();
    if parts.len() > 3 || (parts.len() == 1 && pm.is_none()) {
        return None;
    }
    let mut hour = digits_value(parts[0], 4)?;
    let minute = match parts.get(1) {
        Some(m) => digits_value(m, 2)?,
        None => 0,
    };
    let second: f64 = match parts.get(2) {
        Some(s) => {
            let (whole, frac) = s.split_once('.').unwrap_or((s, ""));
            let w = digits_value(whole, 2)?;
            if !frac.is_empty() && !frac.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            f64::from(w) + format!("0.{frac}0").parse::<f64>().ok()?
        }
        None => 0.0,
    };
    if minute >= 60 || second >= 60.0 {
        return None;
    }
    if let Some(pm) = pm {
        if !(1..=12).contains(&hour) {
            return None;
        }
        hour = match (hour, pm) {
            (12, false) => 0,
            (12, true) => 12,
            (h, true) => h + 12,
            (h, false) => h,
        };
    }
    Some((f64::from(hour) * 3600.0 + f64::from(minute) * 60.0 + second) / 86_400.0)
}

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

fn month_name(s: &str) -> Option<u32> {
    if s.len() < 3 {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    MONTHS
        .iter()
        .position(|m| m.starts_with(&lower))
        .map(|i| i as u32 + 1)
}

fn year_value(s: &str) -> Option<i64> {
    let y = i64::from(digits_value(s, 4)?);
    match s.len() {
        1 | 2 if y < 30 => Some(2000 + y),
        1 | 2 => Some(1900 + y),
        4 => Some(y),
        _ => None,
    }
}

/// The first day of a month: `Jan 2010`, `1/2010`, or `Jan 40` for 1940. A
/// last part that can be a day means the current year, which is not known here.
fn parse_month(month: &str, year: &str, joined: bool, date1904: bool) -> Option<i64> {
    let m = match month_name(month) {
        Some(m) => m,
        None if joined => digits_value(month, 2)?,
        None => return None,
    };
    let y = year_value(year)?;
    if year.len() < 4 && digits_value(year, 2)? <= days_in_month(m)? {
        return None;
    }
    date::serial_from_ymd(y, m, 1, date1904)
}

/// Days a month can have at most.
fn days_in_month(month: u32) -> Option<u32> {
    match month {
        2 => Some(29),
        4 | 6 | 9 | 11 => Some(30),
        1..=12 => Some(31),
        _ => None,
    }
}

fn parse_date(t: &str, date1904: bool) -> Option<i64> {
    let parts: Vec<&str> = t
        .split(['/', '-', ' ', ','])
        .filter(|p| !p.is_empty())
        .collect();
    if let [month, year] = parts[..] {
        return parse_month(month, year, t.contains(['/', '-']), date1904);
    }
    if parts.len() != 3 {
        return None;
    }
    let (y, m, d) = if let Some(m) = month_name(parts[1]) {
        (year_value(parts[2])?, m, digits_value(parts[0], 2)?)
    } else if let Some(m) = month_name(parts[0]) {
        (year_value(parts[2])?, m, digits_value(parts[1], 2)?)
    } else if t.contains(' ') {
        return None;
    } else if parts[0].len() == 4 {
        (
            year_value(parts[0])?,
            digits_value(parts[1], 2)?,
            digits_value(parts[2], 2)?,
        )
    } else {
        (
            year_value(parts[2])?,
            digits_value(parts[0], 2)?,
            digits_value(parts[1], 2)?,
        )
    };
    date::serial_from_ymd(y, m, d, date1904)
}
