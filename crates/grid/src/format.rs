//! Excel number formats: how a cell's value is shown.

use ed_formula::date::{MAX_SERIAL_1900, MAX_SERIAL_1904, ymd_from_serial};
use ed_model::sheet::CellValue;

/// The widest a General number is shown, in characters, as in Excel.
pub const GENERAL_WIDTH: usize = 11;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// A value as a cell shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    /// `None` when the value cannot be shown in its format, such as a
    /// negative date: the cell is filled with `#`.
    pub text: Option<String>,
    pub align: Align,
    /// 0xRRGGBB from a color in the format, such as `[Red]`.
    pub color: Option<u32>,
    /// A number in General format, which may be shortened to fit its column
    /// with [`general_number`].
    pub general: Option<f64>,
    /// Where in the text the room goes that is left in the cell: a currency
    /// sign stands at the side then.
    pub gap: Option<usize>,
}

/// A number formatted by one format code.
#[derive(Clone, Debug, PartialEq)]
pub struct Formatted {
    pub text: Option<String>,
    pub color: Option<u32>,
    /// As in [`Shown::gap`].
    pub gap: Option<usize>,
}

pub fn is_general(code: &str) -> bool {
    code.is_empty() || code.eq_ignore_ascii_case("general")
}

/// What a format code is for, judged by its first section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    General,
    Number,
    Percent,
    Date { date: bool, time: bool },
    Text,
}

pub fn kind(code: &str) -> Kind {
    if is_general(code) {
        return Kind::General;
    }
    let (toks, _) = tokens(sections(code)[0]);
    let toks = resolve_minutes(toks);
    let mut date = false;
    let mut time = false;
    for t in &toks {
        match t {
            Tok::Year(_) | Tok::Month(_) | Tok::Day(_) => date = true,
            Tok::Hour(_) | Tok::Minute(_) | Tok::Second(_) | Tok::AmPm(_) | Tok::Elapsed(..) => {
                time = true
            }
            _ => {}
        }
    }
    if date || time {
        Kind::Date { date, time }
    } else if toks.contains(&Tok::Percent) {
        Kind::Percent
    } else if toks.contains(&Tok::General) {
        Kind::General
    } else if toks.iter().any(|t| matches!(t, Tok::Digit(_))) {
        Kind::Number
    } else if toks.contains(&Tok::At) {
        Kind::Text
    } else {
        Kind::Number
    }
}

/// Shows a cell value: numbers right, text left, booleans and errors centered.
pub fn show(value: &CellValue, code: &str, date1904: bool) -> Shown {
    let shown = |text: String, align| Shown {
        text: Some(text),
        align,
        color: None,
        general: None,
        gap: None,
    };
    match value {
        CellValue::Empty => shown(String::new(), Align::Left),
        CellValue::Bool(b) => shown(if *b { "TRUE" } else { "FALSE" }.to_owned(), Align::Center),
        CellValue::Error(e) => shown(e.clone(), Align::Center),
        CellValue::Text(t) => {
            let parts = sections(code);
            let section = match parts.len() {
                4.. => Some(parts[3]),
                1 if code.contains('@') => Some(parts[0]),
                _ => None,
            };
            match section {
                Some(s) => {
                    let (toks, color) = tokens(s);
                    let mut out = String::new();
                    for tok in toks {
                        match tok {
                            Tok::At => out.push_str(t),
                            Tok::Lit(l) => out.push_str(&l),
                            _ => {}
                        }
                    }
                    Shown {
                        color,
                        ..shown(out, Align::Left)
                    }
                }
                None => shown(t.clone(), Align::Left),
            }
        }
        CellValue::Number(n) => {
            if is_general(code) {
                return Shown {
                    general: Some(*n),
                    ..shown(
                        general_number(*n, GENERAL_WIDTH).unwrap_or_default(),
                        Align::Right,
                    )
                };
            }
            let f = format_number(*n, code, date1904);
            Shown {
                text: f.text,
                align: Align::Right,
                color: f.color,
                general: None,
                gap: f.gap,
            }
        }
    }
}

/// Formats a number with a format code of up to four sections.
pub fn format_number(n: f64, code: &str, date1904: bool) -> Formatted {
    if !n.is_finite() {
        return Formatted {
            text: None,
            color: None,
            gap: None,
        };
    }
    if is_general(code) {
        return Formatted {
            text: general_number(n, GENERAL_WIDTH),
            color: None,
            gap: None,
        };
    }
    let parts = sections(code);
    let conditional = crate::table_codes::conditional(&parts, n);
    let (section, value, minus) = match (parts.len(), n) {
        _ if let Some((i, minus)) = conditional => (parts[i], n.abs(), minus),
        (1, n) => (parts[0], n.abs(), n < 0.0),
        (_, n) if n > 0.0 => (parts[0], n, false),
        (2, 0.0) => (parts[0], 0.0, false),
        (_, 0.0) => (parts[2], 0.0, false),
        (_, n) => (parts[1], -n, false),
    };
    let (toks, color) = tokens(section);
    let toks = resolve_minutes(toks);
    let is_date = toks.iter().any(Tok::is_time_part);
    let text = if is_date {
        // A negative date cannot be shown, whatever its section says.
        if n < 0.0 {
            None
        } else {
            format_date(value, &toks, date1904)
        }
    } else {
        let before = |n, part: &str| format_numeric(n, false, &tokens(part).0);
        let fraction = crate::table_codes::fraction(section, value, minus, before);
        Some(fraction.unwrap_or_else(|| format_numeric(value, minus, &toks)))
    };
    let mut text = text.map(|t| crate::table_codes::own_digits(section, t));
    let gap = text.as_ref().and_then(|t| t.find(GAP));
    if let (Some(at), Some(text)) = (gap, &mut text) {
        text.remove(at);
    }
    Formatted { text, color, gap }
}

/// Stands in a text for the room left in the cell, until it is taken out.
const GAP: char = '\u{1}';

/// Splits a format code at `;` outside quotes, escapes and brackets.
pub(crate) fn sections(code: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let (mut quoted, mut bracket) = (false, false);
    let mut chars = code.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            '\\' if !quoted => {
                chars.next();
            }
            '[' if !quoted => bracket = true,
            ']' if !quoted => bracket = false,
            ';' if !quoted && !bracket => {
                out.push(&code[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&code[start..]);
    out.truncate(4);
    out
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Lit(String),
    /// `0`, `#` or `?`.
    Digit(char),
    /// The room left in the cell.
    Gap,
    Point,
    Comma,
    Percent,
    /// `E+` (true) or `E-`.
    Exp(bool),
    General,
    At,
    Year(usize),
    /// `m` before it is known to be a month or minutes.
    Month(usize),
    Minute(usize),
    Day(usize),
    Hour(usize),
    Second(usize),
    /// True for `AM/PM`, false for `A/P`; the text keeps the case typed.
    AmPm(bool),
    /// `[h]`, `[m]` or `[s]` with the number of letters.
    Elapsed(char, usize),
}

impl Tok {
    fn is_time_part(&self) -> bool {
        matches!(
            self,
            Tok::Year(_)
                | Tok::Month(_)
                | Tok::Minute(_)
                | Tok::Day(_)
                | Tok::Hour(_)
                | Tok::Second(_)
                | Tok::AmPm(_)
                | Tok::Elapsed(..)
        )
    }
}

fn color_named(name: &str) -> Option<u32> {
    Some(match name.to_ascii_lowercase().as_str() {
        "black" => 0x000000,
        "white" => 0xffffff,
        "red" => 0xff0000,
        "green" => 0x00ff00,
        "blue" => 0x0000ff,
        "yellow" => 0xffff00,
        "magenta" => 0xff00ff,
        "cyan" => 0x00ffff,
        _ => return None,
    })
}

fn tokens(section: &str) -> (Vec<Tok>, Option<u32>) {
    let mut out = Vec::new();
    let mut color = None;
    let chars: Vec<char> = section.chars().collect();
    let mut i = 0;
    let rest_is = |i: usize, word: &str| {
        let w: Vec<char> = word.chars().collect();
        chars.len() >= i + w.len()
            && chars[i..i + w.len()]
                .iter()
                .zip(&w)
                .all(|(a, b)| a.eq_ignore_ascii_case(b))
    };
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        match c {
            '"' => {
                let mut lit = String::new();
                while i < chars.len() && chars[i] != '"' {
                    lit.push(chars[i]);
                    i += 1;
                }
                i += 1;
                out.push(Tok::Lit(lit));
            }
            '\\' => {
                if let Some(&next) = chars.get(i) {
                    out.push(Tok::Lit(next.to_string()));
                    i += 1;
                }
            }
            '_' => {
                i += 1;
                out.push(Tok::Lit(" ".to_owned()));
            }
            '*' => {
                i += 1;
                out.push(Tok::Gap);
            }
            '[' => {
                let mut inner = String::new();
                while i < chars.len() && chars[i] != ']' {
                    inner.push(chars[i]);
                    i += 1;
                }
                i += 1;
                let lower = inner.to_ascii_lowercase();
                if let Some(c) = color_named(&inner) {
                    color = Some(c);
                } else if !lower.is_empty()
                    && lower.chars().all(|c| c == lower.as_bytes()[0] as char)
                    && matches!(lower.as_bytes()[0], b'h' | b'm' | b's')
                {
                    out.push(Tok::Elapsed(lower.as_bytes()[0] as char, lower.len()));
                } else if let Some(currency) = inner.strip_prefix('$') {
                    let symbol = currency.split('-').next().unwrap_or("");
                    out.push(Tok::Lit(symbol.to_owned()));
                }
            }
            '0' | '#' | '?' => out.push(Tok::Digit(c)),
            '.' => out.push(Tok::Point),
            ',' => out.push(Tok::Comma),
            '%' => out.push(Tok::Percent),
            'E' | 'e' if matches!(chars.get(i), Some('+' | '-')) => {
                out.push(Tok::Exp(chars[i] == '+'));
                i += 1;
            }
            'G' | 'g' if rest_is(i - 1, "general") => {
                out.push(Tok::General);
                i += 6;
            }
            '@' => out.push(Tok::At),
            'A' | 'a' if rest_is(i - 1, "am/pm") => {
                out.push(Tok::AmPm(true));
                i += 4;
            }
            'A' | 'a' if rest_is(i - 1, "a/p") => {
                out.push(Tok::AmPm(false));
                i += 2;
            }
            'y' | 'Y' | 'm' | 'M' | 'd' | 'D' | 'h' | 'H' | 's' | 'S' => {
                let lower = c.to_ascii_lowercase();
                let mut n = 1;
                while chars
                    .get(i)
                    .is_some_and(|x| x.to_ascii_lowercase() == lower)
                {
                    n += 1;
                    i += 1;
                }
                out.push(match lower {
                    'y' => Tok::Year(n),
                    'm' => Tok::Month(n),
                    'd' => Tok::Day(n),
                    'h' => Tok::Hour(n),
                    _ => Tok::Second(n),
                });
            }
            c => match out.last_mut() {
                Some(Tok::Lit(l)) => l.push(c),
                _ => out.push(Tok::Lit(c.to_string())),
            },
        }
    }
    (out, color)
}

/// `m` and `mm` mean minutes right after hours or right before seconds.
fn resolve_minutes(mut toks: Vec<Tok>) -> Vec<Tok> {
    let parts: Vec<usize> = (0..toks.len())
        .filter(|&i| toks[i].is_time_part())
        .collect();
    for (k, &i) in parts.iter().enumerate() {
        let Tok::Month(n) = toks[i] else { continue };
        if n > 2 {
            continue;
        }
        let after_hour = k > 0 && matches!(toks[parts[k - 1]], Tok::Hour(_) | Tok::Elapsed('h', _));
        let before_second = parts
            .get(k + 1)
            .is_some_and(|&j| matches!(toks[j], Tok::Second(_) | Tok::Elapsed('s', _)));
        if after_hour || before_second {
            toks[i] = Tok::Minute(n);
        }
    }
    toks
}

/// The 15 significant digits of `x > 0` and the power of ten of the first.
fn digits15(x: f64) -> (Vec<u8>, i32) {
    let s = format!("{:.14e}", x.abs());
    let (mantissa, exp) = s.split_once('e').unwrap_or((&s, "0"));
    let digits = mantissa
        .bytes()
        .filter(u8::is_ascii_digit)
        .map(|b| b - b'0')
        .collect();
    (digits, exp.parse().unwrap_or(0))
}

/// Rounds digits half away from zero, keeping `keep` of them. Returns true
/// when the carry added a digit in front.
fn round_digits(digits: &mut Vec<u8>, keep: usize) -> bool {
    if keep >= digits.len() {
        return false;
    }
    let up = digits[keep] >= 5;
    digits.truncate(keep);
    if !up {
        return false;
    }
    for d in digits.iter_mut().rev() {
        if *d == 9 {
            *d = 0;
        } else {
            *d += 1;
            return false;
        }
    }
    digits.insert(0, 1);
    true
}

/// Integer and fraction digits of `x >= 0` rounded to `decimals` places,
/// half away from zero, after rounding to 15 significant digits as Excel
/// does. The integer part is empty when it is zero.
fn fixed(x: f64, decimals: usize) -> (String, String) {
    let decimals = decimals.min(40);
    if x == 0.0 || !x.is_finite() {
        return (String::new(), "0".repeat(decimals));
    }
    let (mut digits, exp) = digits15(x);
    let mut point = i64::from(exp) + 1;
    let keep = point + decimals as i64;
    if keep < 0 {
        return (String::new(), "0".repeat(decimals));
    }
    if keep == 0 {
        // Only the rounding of the first digit can show.
        if digits[0] >= 5 {
            digits = vec![1];
            point += 1;
        } else {
            return (String::new(), "0".repeat(decimals));
        }
    } else if round_digits(&mut digits, keep as usize) {
        point += 1;
    }
    let digit = |i: i64| -> char {
        if i >= 0 && (i as usize) < digits.len() {
            char::from(b'0' + digits[i as usize])
        } else {
            '0'
        }
    };
    let int: String = (0..point.max(0)).map(digit).collect();
    let frac: String = (point..point + decimals as i64).map(digit).collect();
    let int = int.trim_start_matches('0').to_owned();
    (int, frac)
}

fn trim_fraction(int: String, frac: &str) -> String {
    let int = if int.is_empty() { "0".to_owned() } else { int };
    let frac = frac.trim_end_matches('0');
    if frac.is_empty() {
        int
    } else {
        format!("{int}.{frac}")
    }
}

/// A number in General format in at most `width` characters, or `None`
/// when it cannot fit. With the default width of 11 this matches Excel:
/// `0.333333333`, `12345678901`, `1.23457E+11`, `1E-10`.
pub fn general_number(n: f64, width: usize) -> Option<String> {
    if !n.is_finite() {
        return None;
    }
    if n == 0.0 {
        return (width >= 1).then(|| "0".to_owned());
    }
    let neg = n < 0.0;
    let avail = width.checked_sub(usize::from(neg))?;
    let a = n.abs();
    let (_, e) = digits15(a);
    let sign = if neg { "-" } else { "" };
    let fixed_text = |decimals: usize| {
        let (int, frac) = fixed(a, decimals);
        trim_fraction(int, &frac)
    };
    if e >= 0 {
        let int_len = e as usize + 1;
        if int_len <= avail {
            let s = fixed_text(avail.saturating_sub(int_len + 1));
            if s.len() <= avail {
                return Some(format!("{sign}{s}"));
            }
        }
    } else if e >= -4 {
        if avail >= 3 {
            let s = fixed_text(avail - 2);
            if s != "0" {
                return Some(format!("{sign}{s}"));
            }
        }
    } else if e >= -9 {
        let s = fixed_text(12);
        if s.len() <= avail {
            return Some(format!("{sign}{s}"));
        }
    }
    scientific(a, avail).map(|s| format!("{sign}{s}"))
}

/// `x > 0` as `1.23457E+11` in at most `avail` characters.
fn scientific(x: f64, avail: usize) -> Option<String> {
    let (digits, e) = digits15(x);
    let exp_len = |e: i32| e.unsigned_abs().to_string().len().max(2);
    let overhead = 3 + exp_len(e);
    if avail < overhead {
        return None;
    }
    let decimals = avail.saturating_sub(overhead + 1);
    let mut d = digits;
    let mut e = e;
    if round_digits(&mut d, decimals + 1) {
        e += 1;
        d.truncate(decimals + 1);
    }
    if 3 + exp_len(e) > avail {
        return None;
    }
    let mut mantissa: String = d.iter().map(|x| char::from(b'0' + x)).collect();
    let rest = mantissa.split_off(1);
    let rest = rest.trim_end_matches('0');
    if !rest.is_empty() {
        mantissa.push('.');
        mantissa.push_str(rest);
    }
    let sign = if e < 0 { '-' } else { '+' };
    Some(format!("{mantissa}E{sign}{:02}", e.unsigned_abs()))
}

fn format_numeric(value: f64, minus: bool, toks: &[Tok]) -> String {
    let digit_at: Vec<usize> = (0..toks.len())
        .filter(|&i| matches!(toks[i], Tok::Digit(_)))
        .collect();
    let point = toks.iter().position(|t| *t == Tok::Point);
    let exp = toks.iter().position(|t| matches!(t, Tok::Exp(_)));
    let int_end = point.or(exp).unwrap_or(toks.len());
    let frac_end = exp.unwrap_or(toks.len());
    let int_ph: Vec<usize> = digit_at.iter().copied().filter(|&i| i < int_end).collect();
    let frac_ph: Vec<usize> = digit_at
        .iter()
        .copied()
        .filter(|&i| i > int_end && i < frac_end)
        .collect();
    let exp_ph: Vec<usize> = digit_at.iter().copied().filter(|&i| i > frac_end).collect();

    // A comma between digit placeholders groups thousands; one after the
    // last placeholder before the point or the end divides by 1000.
    let mut thousands = false;
    let mut scale = 0;
    for (i, t) in toks.iter().enumerate() {
        if *t != Tok::Comma {
            continue;
        }
        let digit_before = digit_at.iter().any(|&d| d < i);
        let next = toks[i + 1..].iter().find(|t| **t != Tok::Comma);
        match next {
            Some(Tok::Digit(_)) if digit_before && i < int_end => thousands = true,
            Some(Tok::Digit(_)) => {}
            _ if digit_before => scale += 1,
            _ => {}
        }
    }
    let percents = toks.iter().filter(|t| **t == Tok::Percent).count();
    let mut x = value * 100f64.powi(percents as i32) / 1000f64.powi(scale);

    let mut exponent = 0i32;
    if exp.is_some() && x != 0.0 {
        let int_zeros = int_ph.len().max(1) as i32;
        let (_, e) = digits15(x);
        exponent = if int_ph.iter().any(|&i| toks[i] == Tok::Digit('#')) && int_ph.len() > 1 {
            e - e.rem_euclid(int_zeros)
        } else {
            e - (int_zeros - 1)
        };
        x /= 10f64.powi(exponent);
        let (int, _) = fixed(x, frac_ph.len());
        if int.len() > int_ph.len().max(1) {
            exponent += 1;
            x /= 10.0;
        }
    }
    let (int_digits, frac_digits) = fixed(x, frac_ph.len());

    // Integer placeholders, right-aligned; extra digits go to the first.
    let n = int_digits.len();
    let k = int_ph.len();
    let int_chars: Vec<char> = int_digits.chars().collect();
    let mut int_text: Vec<String> = Vec::with_capacity(k);
    for p in 0..k {
        let from_right = k - 1 - p;
        let Tok::Digit(kind) = toks[int_ph[p]] else {
            continue;
        };
        let mut s = String::new();
        if p == 0 && n > k {
            s.extend(&int_chars[..n - k]);
        }
        if from_right < n {
            s.push(int_chars[n - 1 - from_right]);
        } else {
            match kind {
                '0' => s.push('0'),
                '?' => s.push(' '),
                _ => {}
            }
        }
        int_text.push(s);
    }
    if thousands {
        let joined: String = int_text.concat();
        int_text = vec![String::new(); k];
        if k > 0 {
            int_text[0] = group_thousands(&joined);
        }
    }

    let frac_chars: Vec<char> = frac_digits.chars().collect();
    let mut frac_text: Vec<String> = frac_chars.iter().map(|c| c.to_string()).collect();
    for p in (0..frac_ph.len()).rev() {
        if frac_chars[p] != '0' {
            break;
        }
        match toks[frac_ph[p]] {
            Tok::Digit('#') => frac_text[p].clear(),
            Tok::Digit('?') => frac_text[p] = " ".to_owned(),
            _ => break,
        }
    }

    let exp_digits = exponent.unsigned_abs().to_string();
    let mut out = String::new();
    if minus {
        out.push('-');
    }
    let (mut ip, mut fp, mut ep) = (0, 0, 0);
    for (i, t) in toks.iter().enumerate() {
        match t {
            Tok::Lit(l) => out.push_str(l),
            Tok::Digit(_) if i < int_end => {
                out.push_str(&int_text[ip]);
                ip += 1;
            }
            Tok::Digit(_) if i < frac_end => {
                out.push_str(&frac_text[fp]);
                fp += 1;
            }
            Tok::Digit(_) => {
                if ep == 0 {
                    let width = exp_ph.len();
                    out.push_str(&format!("{exp_digits:0>width$}"));
                }
                ep += 1;
            }
            Tok::Gap if !out.contains(GAP) => out.push(GAP),
            Tok::Point => out.push('.'),
            Tok::Percent => out.push('%'),
            Tok::Exp(plus) => {
                out.push('E');
                if exponent < 0 {
                    out.push('-');
                } else if *plus {
                    out.push('+');
                }
            }
            Tok::General => out.push_str(&general_number(x, GENERAL_WIDTH).unwrap_or_default()),
            // Commas group or scale; date parts never reach here.
            _ => {}
        }
    }
    out
}

pub(crate) fn group_thousands(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let digits = chars.iter().filter(|c| c.is_ascii_digit()).count();
    let mut out = String::new();
    let mut seen = 0;
    for c in chars {
        if c.is_ascii_digit() {
            if seen > 0 && (digits - seen) % 3 == 0 {
                out.push(',');
            }
            seen += 1;
        }
        out.push(c);
    }
    out
}

const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAY_NAMES: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

fn format_date(value: f64, toks: &[Tok], date1904: bool) -> Option<String> {
    // Fraction-of-second digits: `.0`, `.00` or `.000` right after seconds.
    let mut sub = 0;
    let mut sub_at = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if toks[i] == Tok::Point
            && i > 0
            && matches!(toks[i - 1], Tok::Second(_) | Tok::Elapsed('s', _))
        {
            let mut j = i + 1;
            while j < toks.len() && toks[j] == Tok::Digit('0') {
                j += 1;
            }
            sub = (j - i - 1).min(3);
            sub_at.push(i);
            i = j;
            continue;
        }
        i += 1;
    }
    let unit = 10f64.powi(sub as i32);
    let ticks = (value * 86_400.0 * unit).round();
    let days = (ticks / (86_400.0 * unit)).floor();
    let max = if date1904 {
        MAX_SERIAL_1904
    } else {
        MAX_SERIAL_1900
    };
    if days > max as f64 + 1.0 {
        return None;
    }
    let in_day = ticks - days * 86_400.0 * unit;
    let whole_secs = (in_day / unit).floor() as u64;
    let fraction = (in_day - whole_secs as f64 * unit) as u64;
    let days = days as i64;
    let (year, month, day) = if days <= max {
        ymd_from_serial(days, date1904)?
    } else {
        (10_000, 1, 1)
    };
    let (hour, minute, second) = (whole_secs / 3600, whole_secs / 60 % 60, whole_secs % 60);
    let twelve = toks.iter().any(|t| matches!(t, Tok::AmPm(_)));
    let weekday = (days + if date1904 { 5 } else { 6 }).rem_euclid(7) as usize;
    let total_secs = days as u64 * 86_400 + whole_secs;
    let pad = |v: u64, n: usize| {
        if n >= 2 {
            format!("{v:02}")
        } else {
            v.to_string()
        }
    };
    let mut out = String::new();
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        match t {
            Tok::Point if sub_at.contains(&i) => {
                if sub > 0 {
                    let digits = format!("{fraction:0>sub$}");
                    out.push('.');
                    out.push_str(&digits);
                }
                i += 1;
                while i < toks.len() && toks[i] == Tok::Digit('0') {
                    i += 1;
                }
                continue;
            }
            Tok::Lit(l) => out.push_str(l),
            Tok::Gap => {}
            Tok::Point => out.push('.'),
            Tok::Comma => out.push(','),
            Tok::Percent => out.push('%'),
            Tok::Digit(c) => out.push(*c),
            Tok::Year(n) if *n <= 2 => out.push_str(&format!("{:02}", year.rem_euclid(100))),
            Tok::Year(_) => out.push_str(&format!("{year:04}")),
            Tok::Month(n) => match n {
                1 => out.push_str(&month.to_string()),
                2 => out.push_str(&format!("{month:02}")),
                3 => out.push_str(&MONTH_NAMES[month as usize - 1][..3]),
                5 => out.push_str(&MONTH_NAMES[month as usize - 1][..1]),
                _ => out.push_str(MONTH_NAMES[month as usize - 1]),
            },
            Tok::Day(n) => match n {
                1 => out.push_str(&day.to_string()),
                2 => out.push_str(&format!("{day:02}")),
                3 => out.push_str(&DAY_NAMES[weekday][..3]),
                _ => out.push_str(DAY_NAMES[weekday]),
            },
            Tok::Hour(n) => {
                let h = if twelve {
                    match hour % 12 {
                        0 => 12,
                        h => h,
                    }
                } else {
                    hour
                };
                out.push_str(&pad(h, *n));
            }
            Tok::Minute(n) => out.push_str(&pad(minute, *n)),
            Tok::Second(n) => out.push_str(&pad(second, *n)),
            Tok::AmPm(full) => {
                let pm = hour >= 12;
                out.push_str(match (full, pm) {
                    (true, false) => "AM",
                    (true, true) => "PM",
                    (false, false) => "A",
                    (false, true) => "P",
                });
            }
            Tok::Elapsed(unit_char, n) => {
                let v = match unit_char {
                    'h' => total_secs / 3600,
                    'm' => total_secs / 60,
                    _ => total_secs,
                };
                out.push_str(&format!("{v:0>n$}"));
            }
            Tok::Exp(_) | Tok::General | Tok::At => {}
        }
        i += 1;
    }
    Some(out)
}
