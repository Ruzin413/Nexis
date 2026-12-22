//! The TEXT function: values shown in an Excel number format.

use crate::coerce::{parse_number, to_text, utf16_len};
use crate::date::{max_serial, weekday, ymd_from_serial};
use crate::value::{ErrorKind, Value};

/// Longest format, text argument and result TEXT takes, in UTF-16 units.
const MAX_UNITS: usize = 255;
/// Characters a number in General format gets.
const GENERAL_WIDTH: usize = 11;

pub(crate) fn format_value(v: &Value, code: &str, date1904: bool) -> Result<String, ErrorKind> {
    if utf16_len(code) > MAX_UNITS {
        return Err(ErrorKind::Value);
    }
    let (number, text) = match v {
        Value::Number(n) => (Some(*n), String::new()),
        Value::Blank => (Some(0.0), String::new()),
        Value::Error(k) => return Err(*k),
        Value::Bool(_) => (None, to_text(v)?),
        Value::Text(t) if utf16_len(t) > MAX_UNITS => return Err(ErrorKind::Value),
        Value::Text(t) => (parse_number(t, date1904), t.clone()),
    };
    let mut sections = split_sections(code)
        .into_iter()
        .map(Section::new)
        .collect::<Result<Vec<_>, _>>()?;
    if sections.len() > 4 {
        return Err(ErrorKind::Value);
    }
    let last_is_text = sections.last().is_some_and(|s| s.toks.contains(&Tok::At));
    let text_section = if sections.len() == 4 || last_is_text {
        sections.pop()
    } else {
        None
    };
    let mixes_text = |s: &Section| {
        let is_value = |t: &Tok| matches!(t, Tok::Digit(_)) || t.is_time_part();
        s.toks.contains(&Tok::At) && s.toks.iter().any(is_value)
    };
    if sections.iter().any(|s| s.toks.contains(&Tok::At))
        || text_section.as_ref().is_some_and(mixes_text)
    {
        return Err(ErrorKind::Value);
    }
    let out = match number {
        Some(n) if code.is_empty() || !n.is_finite() => String::new(),
        Some(n) => format_number(n, &sections, date1904)?,
        None => match text_section {
            Some(s) => s.toks.iter().fold(String::new(), |mut out, t| {
                match t {
                    Tok::At => out.push_str(&text),
                    t => t.push_literal(&mut out),
                }
                out
            }),
            None => text,
        },
    };
    if utf16_len(&out) > MAX_UNITS {
        return Err(ErrorKind::Value);
    }
    Ok(out)
}

/// Splits a format at `;` outside quotes, escapes and brackets.
fn split_sections(code: &str) -> Vec<&str> {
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
    out
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Lit(String),
    /// `0`, `#` or `?`.
    Digit(char),
    /// `1` to `9`: a literal, or part of a fixed denominator.
    Num(char),
    Point,
    Comma,
    Slash,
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
    /// `AM/PM`.
    AmPm,
    /// `A/P` with the letters as typed.
    AP(char, char),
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
                | Tok::AmPm
                | Tok::AP(..)
                | Tok::Elapsed(..)
        )
    }

    /// Writes tokens that stand for themselves; others write nothing.
    fn push_literal(&self, out: &mut String) {
        match self {
            Tok::Lit(l) => out.push_str(l),
            Tok::Num(c) => out.push(*c),
            Tok::Point => out.push('.'),
            Tok::Comma => out.push(','),
            Tok::Slash => out.push('/'),
            Tok::Percent => out.push('%'),
            _ => {}
        }
    }
}

/// The condition of a section, such as `[>=100]`.
#[derive(Clone, Copy, Debug)]
struct Condition {
    op: &'static str,
    bound: f64,
}

impl Condition {
    fn parse(s: &str) -> Option<Self> {
        ["<=", ">=", "<>", "<", ">", "="]
            .into_iter()
            .find_map(|op| {
                let bound = s.strip_prefix(op)?.trim().parse::<f64>().ok()?;
                bound.is_finite().then_some(Condition { op, bound })
            })
    }

    fn holds(&self, n: f64) -> bool {
        match self.op {
            "<=" => n <= self.bound,
            ">=" => n >= self.bound,
            "<>" => n != self.bound,
            "<" => n < self.bound,
            ">" => n > self.bound,
            _ => n == self.bound,
        }
    }

    /// Holds for negative numbers only, so the section shows no minus sign.
    fn only_negative(&self) -> bool {
        (self.op == "<" && self.bound <= 0.0) || (self.op == "<=" && self.bound < 0.0)
    }

    /// Fails for negative numbers and at most 0.
    fn is_sign_test(&self) -> bool {
        matches!(self.op, ">" | ">=") && self.bound == 0.0
    }
}

#[derive(Debug)]
struct Section {
    toks: Vec<Tok>,
    condition: Option<Condition>,
}

impl Section {
    fn new(code: &str) -> Result<Self, ErrorKind> {
        let mut toks = Vec::new();
        let mut condition = None;
        let chars: Vec<char> = code.chars().collect();
        let mut i = 0;
        let rest_is = |i: usize, word: &str| {
            word.chars()
                .enumerate()
                .all(|(k, w)| chars.get(i + k).is_some_and(|c| c.eq_ignore_ascii_case(&w)))
        };
        while i < chars.len() {
            let c = chars[i];
            i += 1;
            match c {
                '"' | '[' => {
                    let close = if c == '"' { '"' } else { ']' };
                    let len = chars[i..]
                        .iter()
                        .position(|x| *x == close)
                        .ok_or(ErrorKind::Value)?;
                    let inner: String = chars[i..i + len].iter().collect();
                    i += len + 1;
                    if c == '"' {
                        toks.push(Tok::Lit(inner));
                    } else if let Some(cond) = Condition::parse(&inner) {
                        condition = Some(cond);
                    } else {
                        toks.extend(bracketed(&inner)?);
                    }
                }
                '\\' => {
                    let next = chars.get(i).ok_or(ErrorKind::Value)?;
                    toks.push(Tok::Lit(next.to_string()));
                    i += 1;
                }
                '_' => {
                    i += 1;
                    toks.push(Tok::Lit(" ".to_owned()));
                }
                '*' => i += 1,
                '0' | '#' | '?' => toks.push(Tok::Digit(c)),
                '1'..='9' => toks.push(Tok::Num(c)),
                '.' => toks.push(Tok::Point),
                ',' => toks.push(Tok::Comma),
                '/' => toks.push(Tok::Slash),
                '%' => toks.push(Tok::Percent),
                '@' => toks.push(Tok::At),
                'E' | 'e' if matches!(chars.get(i), Some('+' | '-')) => {
                    toks.push(Tok::Exp(chars[i] == '+'));
                    i += 1;
                }
                'E' | 'e' => toks.push(Tok::Year(4)),
                'G' | 'g' if rest_is(i - 1, "general") => {
                    toks.push(Tok::General);
                    i += 6;
                }
                'A' | 'a' if rest_is(i - 1, "am/pm") => {
                    toks.push(Tok::AmPm);
                    i += 4;
                }
                'A' | 'a' if rest_is(i - 1, "a/p") => {
                    toks.push(Tok::AP(c, chars[i + 1]));
                    i += 2;
                }
                'y' | 'Y' | 'm' | 'M' | 'd' | 'D' | 'h' | 'H' | 's' | 'S' => {
                    let same = chars[i..]
                        .iter()
                        .take_while(|x| x.eq_ignore_ascii_case(&c))
                        .count();
                    i += same;
                    let n = same + 1;
                    toks.push(match c.to_ascii_lowercase() {
                        'y' => Tok::Year(n),
                        'm' => Tok::Month(n),
                        'd' => Tok::Day(n),
                        'h' => Tok::Hour(n),
                        _ => Tok::Second(n),
                    });
                }
                // Codes of calendars this engine does not have.
                'b' | 'B' | 'g' | 'G' | 'n' | 'N' => return Err(ErrorKind::Value),
                c => toks.push(Tok::Lit(c.to_string())),
            }
        }
        Ok(Section {
            toks: resolve_minutes(toks),
            condition,
        })
    }
}

/// What stands in brackets, other than a condition.
fn bracketed(inner: &str) -> Result<Option<Tok>, ErrorKind> {
    const COLORS: [&str; 8] = [
        "black", "white", "red", "green", "blue", "yellow", "magenta", "cyan",
    ];
    if let Some(currency) = inner.strip_prefix('$') {
        let symbol = currency.split('-').next().unwrap_or("");
        return Ok(Some(Tok::Lit(symbol.to_owned())));
    }
    let lower = inner.to_ascii_lowercase();
    if let Some(c @ ('h' | 'm' | 's')) = lower.chars().next()
        && lower.chars().all(|x| x == c)
    {
        return Ok(Some(Tok::Elapsed(c, lower.len())));
    }
    let numbered = lower
        .strip_prefix("color")
        .and_then(|n| n.trim().parse::<u32>().ok())
        .is_some_and(|n| (1..=56).contains(&n));
    if numbered || COLORS.contains(&lower.as_str()) {
        Ok(None)
    } else {
        Err(ErrorKind::Value)
    }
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

/// The section for a number and whether to put a minus sign before it.
fn pick(n: f64, sections: &[Section]) -> Result<Option<(&Section, bool)>, ErrorKind> {
    let negative = n < 0.0;
    let cond = |i: usize| sections[i].condition;
    let holds = |i: usize, default: bool| cond(i).map_or(default, |c| c.holds(n));
    let i = match sections.len() {
        0 => return Ok(None),
        1 if holds(0, true) => 0,
        1 => return Ok(None),
        len => {
            // Without conditions, zero goes to the first of two sections.
            let first = n > 0.0 || (n == 0.0 && len == 2 && cond(1).is_none());
            if holds(0, first) {
                0
            } else if len == 2 {
                if !holds(1, true) {
                    return Err(ErrorKind::Value);
                }
                1
            } else if holds(1, negative) {
                1
            } else {
                2
            }
        }
    };
    let hides_minus = cond(i).map_or(
        i == 1 && (sections.len() == 3 || cond(0).is_none_or(|c| c.is_sign_test())),
        |c| c.only_negative(),
    );
    Ok(Some((&sections[i], negative && !hides_minus)))
}

fn format_number(n: f64, sections: &[Section], date1904: bool) -> Result<String, ErrorKind> {
    let Some((section, minus)) = pick(n, sections)? else {
        let sign = if n < 0.0 { "-" } else { "" };
        return Ok(format!("{sign}{}", general(n.abs())));
    };
    let toks = &section.toks;
    if toks.iter().any(Tok::is_time_part) {
        if n < 0.0 && !date1904 {
            return Err(ErrorKind::Value);
        }
        let text = format_date(n.abs(), toks, date1904)?;
        return Ok(if n < 0.0 { format!("-{text}") } else { text });
    }
    if let Some(slash) = fraction_slash(toks) {
        return Ok(format_fraction(n.abs(), minus, toks, slash));
    }
    format_decimal(n.abs(), minus, toks)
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

/// Integer and fraction digits of `digits × 10^exp` rounded half up to
/// `decimals` places. The integer part is empty when it is zero.
fn fixed(digits: &[u8], exp: i32, decimals: usize) -> (String, String) {
    let mut digits = digits.to_vec();
    let mut point = i64::from(exp) + 1;
    let keep = point + decimals as i64;
    if keep < 0 {
        digits.clear();
    } else if (keep as usize) < digits.len() {
        let keep = keep as usize;
        let up = digits[keep] >= 5;
        digits.truncate(keep);
        if up {
            match digits.iter().rposition(|d| *d != 9) {
                Some(i) => {
                    digits[i] += 1;
                    digits[i + 1..].fill(0);
                }
                None => {
                    digits.fill(0);
                    digits.insert(0, 1);
                    point += 1;
                }
            }
        }
    }
    let digit = |i: i64| {
        let d = usize::try_from(i).ok().and_then(|i| digits.get(i));
        d.map_or('0', |d| char::from(b'0' + d))
    };
    let int: String = (0..point.max(0)).map(digit).collect();
    let frac = (point..point + decimals as i64).map(digit).collect();
    (int.trim_start_matches('0').to_owned(), frac)
}

fn fixed_text(x: f64, decimals: usize) -> String {
    let (digits, exp) = digits15(x);
    let (int, frac) = fixed(&digits, exp, decimals);
    let int = if int.is_empty() { "0" } else { &int };
    match frac.trim_end_matches('0') {
        "" => int.to_owned(),
        frac => format!("{int}.{frac}"),
    }
}

/// `x >= 0` in General format.
fn general(x: f64) -> String {
    if x == 0.0 {
        return "0".to_owned();
    }
    let (digits, e) = digits15(x);
    if (0..GENERAL_WIDTH as i32).contains(&e) {
        let s = fixed_text(x, GENERAL_WIDTH.saturating_sub(e as usize + 2));
        if s.len() <= GENERAL_WIDTH {
            return s;
        }
    } else if (-4..0).contains(&e) {
        return fixed_text(x, GENERAL_WIDTH - 2);
    } else if (-9..0).contains(&e) {
        let s = fixed_text(x, 23);
        if s.len() <= GENERAL_WIDTH {
            return s;
        }
    }
    let decimals = if e.abs() >= 100 { 4 } else { 5 };
    let (int, frac) = fixed(&digits, 0, decimals);
    let (int, e) = if int.len() > 1 {
        ("1", e + 1)
    } else {
        (int.as_str(), e)
    };
    let mut out = int.to_owned();
    let frac = frac.trim_end_matches('0');
    if !frac.is_empty() {
        out.push('.');
        out.push_str(frac);
    }
    let sign = if e < 0 { '-' } else { '+' };
    out.push_str(&format!("E{sign}{:02}", e.unsigned_abs()));
    out
}

/// What each integer placeholder shows: digits are right-aligned and extra
/// ones go to the first placeholder.
fn fill_integer(kinds: &[char], digits: &str, thousands: bool) -> Vec<String> {
    let n = digits.len();
    let k = kinds.len();
    let mut out: Vec<String> = Vec::with_capacity(k);
    for (p, kind) in kinds.iter().enumerate() {
        let from_right = k - 1 - p;
        let mut s = String::new();
        if p == 0 && n > k {
            s.push_str(&digits[..n - k]);
        }
        if from_right < n {
            s.push_str(&digits[n - 1 - from_right..n - from_right]);
        } else {
            match kind {
                '0' => s.push('0'),
                '?' => s.push(' '),
                _ => {}
            }
        }
        out.push(s);
    }
    if thousands && k > 0 {
        let joined = out.concat();
        out = vec![String::new(); k];
        out[0] = group_thousands(&joined);
    }
    out
}

fn group_thousands(s: &str) -> String {
    let digits = s.chars().filter(char::is_ascii_digit).count();
    let mut out = String::new();
    let mut seen = 0;
    for c in s.chars() {
        if c.is_ascii_digit() {
            if seen > 0 && (digits - seen).is_multiple_of(3) {
                out.push(',');
            }
            seen += 1;
        }
        out.push(c);
    }
    out
}

fn digit_kinds(toks: &[Tok]) -> Vec<char> {
    toks.iter()
        .filter_map(|t| match t {
            Tok::Digit(c) => Some(*c),
            _ => None,
        })
        .collect()
}

/// What a comma does in a number format.
#[derive(Clone, Copy, PartialEq)]
enum CommaRole {
    Literal,
    Thousands,
    Scale,
}

fn comma_role(toks: &[Tok], i: usize, int_end: usize) -> CommaRole {
    let is_digit = |t: &Tok| matches!(t, Tok::Digit(_));
    if !toks[..i].iter().any(is_digit) {
        return CommaRole::Literal;
    }
    match toks[i + 1..].iter().find(|t| **t != Tok::Comma) {
        Some(t) if is_digit(t) => CommaRole::Thousands,
        _ if i > int_end || !toks[i..int_end].iter().any(is_digit) => CommaRole::Scale,
        _ => CommaRole::Thousands,
    }
}

fn format_decimal(value: f64, minus: bool, toks: &[Tok]) -> Result<String, ErrorKind> {
    let point = toks.iter().position(|t| *t == Tok::Point);
    let exp = toks.iter().position(|t| matches!(t, Tok::Exp(_)));
    let frac_end = exp.unwrap_or(toks.len());
    let int_end = point.map_or(frac_end, |p| p.min(frac_end));
    let int_kinds = digit_kinds(&toks[..int_end]);
    let frac_kinds = digit_kinds(&toks[int_end..frac_end]);
    let exp_width = digit_kinds(&toks[frac_end..]).len();

    let roles: Vec<CommaRole> = (0..toks.len())
        .filter(|&i| toks[i] == Tok::Comma)
        .map(|i| comma_role(toks, i, int_end))
        .collect();
    let thousands = roles.contains(&CommaRole::Thousands);
    let scale = roles.iter().filter(|r| **r == CommaRole::Scale).count();
    let percents = toks.iter().filter(|t| **t == Tok::Percent).count();

    let (digits, first) = digits15(value);
    // The power of ten after `%` and scaling commas.
    let mut power = first + 2 * percents as i32 - 3 * scale as i32;
    let is_zero = value == 0.0;
    let mut exponent = 0;
    if exp.is_some() && !is_zero {
        let places = int_kinds.len().max(1) as i32;
        exponent = if places > 1 && int_kinds.contains(&'#') {
            power - power.rem_euclid(places)
        } else {
            power - (places - 1)
        };
        power -= exponent;
        if fixed(&digits, power, frac_kinds.len()).0.len() > places as usize {
            exponent += 1;
            power -= 1;
        }
    }
    let (int_digits, frac_digits) = if is_zero {
        (String::new(), "0".repeat(frac_kinds.len()))
    } else {
        fixed(&digits, power, frac_kinds.len())
    };
    let int_text = fill_integer(&int_kinds, &int_digits, thousands);
    let mut frac_text: Vec<String> = frac_digits.chars().map(String::from).collect();
    for (text, kind) in frac_text.iter_mut().zip(&frac_kinds).rev() {
        match kind {
            _ if text != "0" => break,
            '#' => text.clear(),
            '?' => *text = " ".to_owned(),
            _ => break,
        }
    }

    let shows_zero = !(int_kinds.is_empty() && frac_kinds.is_empty())
        && int_digits.is_empty()
        && frac_digits.chars().all(|c| c == '0');
    let mut out = String::new();
    if minus && !shows_zero {
        out.push('-');
    }
    let (mut int_text, mut frac_text) = (int_text.into_iter(), frac_text.into_iter());
    let mut roles = roles.into_iter();
    let mut exponent_shown = false;
    for (i, t) in toks.iter().enumerate() {
        match t {
            Tok::Digit(_) if i < int_end => out.extend(int_text.next()),
            Tok::Digit(_) if i < frac_end => out.extend(frac_text.next()),
            Tok::Digit(_) => {
                if !exponent_shown {
                    out.push_str(&format!("{:0>exp_width$}", exponent.unsigned_abs()));
                }
                exponent_shown = true;
            }
            Tok::Exp(plus) => {
                out.push('E');
                if exponent < 0 {
                    out.push('-');
                } else if *plus {
                    out.push('+');
                }
            }
            Tok::Comma => {
                if roles.next() == Some(CommaRole::Literal) {
                    out.push(',');
                }
            }
            Tok::General => out.push_str(&general(value)),
            // Without placeholders before it, the point brings the integer.
            Tok::Point if point == Some(i) && int_kinds.is_empty() => {
                out.push_str(&int_digits);
                out.push('.');
            }
            t => t.push_literal(&mut out),
        }
        if out.len() > 8 * MAX_UNITS {
            return Err(ErrorKind::Value);
        }
    }
    Ok(out)
}

/// The slash of a fraction format such as `# ??/??` or `# ?/8`.
fn fraction_slash(toks: &[Tok]) -> Option<usize> {
    let i = toks.iter().position(|t| *t == Tok::Slash)?;
    let before = i > 0 && matches!(toks[i - 1], Tok::Digit(_));
    let after = matches!(toks.get(i + 1), Some(Tok::Digit(_) | Tok::Num(_)));
    (before && after).then_some(i)
}

/// The last continued-fraction convergent of `x` with a denominator of at
/// most `max`. Excel shows these, not always the closest fraction: 0.14159 in
/// two digits is 1/7, not 14/99.
fn convergent(x: f64, max: u32) -> (f64, u32) {
    let whole = x.floor();
    let (mut num, mut last_num) = (whole, 1.0);
    let (mut den, mut last_den) = (1.0, 0.0);
    let mut rest = x - whole;
    while rest > 1e-9 && (x - num / den).abs() > 1e-13 * x {
        let term = (1.0 / rest).floor();
        rest = 1.0 / rest - term;
        let next_den = term * den + last_den;
        if next_den > f64::from(max) {
            break;
        }
        (num, last_num) = (term * num + last_num, num);
        (den, last_den) = (next_den, den);
    }
    (num, den as u32)
}

fn format_fraction(x: f64, minus: bool, toks: &[Tok], slash: usize) -> String {
    let num_start = toks[..slash]
        .iter()
        .rposition(|t| !matches!(t, Tok::Digit(_)))
        .map_or(0, |i| i + 1);
    let den_end = toks[slash + 1..]
        .iter()
        .position(|t| !matches!(t, Tok::Digit(_) | Tok::Num(_)))
        .map_or(toks.len(), |i| slash + 1 + i);
    let den_toks = &toks[slash + 1..den_end];
    let int_kinds = digit_kinds(&toks[..num_start]);
    let num_kinds = digit_kinds(&toks[num_start..slash]);
    let den_kinds = digit_kinds(den_toks);
    let fixed_den: Option<u32> = (den_kinds.len() < den_toks.len()).then(|| {
        let digits: String = den_toks
            .iter()
            .map(|t| match t {
                Tok::Num(c) => *c,
                _ => '0',
            })
            .collect();
        digits.parse().unwrap_or(u32::MAX).max(1)
    });

    let mixed = !int_kinds.is_empty();
    let mut whole = if mixed { x.floor() } else { 0.0 };
    let rest = x - whole;
    let (mut num, den) = match fixed_den {
        Some(d) => ((rest * f64::from(d)).round(), d),
        None => convergent(rest, 10u32.pow(den_kinds.len().min(5) as u32) - 1),
    };
    if mixed && num >= f64::from(den) {
        whole += 1.0;
        num = 0.0;
    }

    let mut out = String::new();
    if minus && (whole > 0.0 || num > 0.0) {
        out.push('-');
    }
    let blank = mixed && num == 0.0;
    let mut int_digits = match whole {
        0.0 => String::new(),
        w => fixed_text(w, 0),
    };
    if blank && int_digits.is_empty() {
        int_digits.push('0');
    }
    let thousands = toks[..num_start].contains(&Tok::Comma);
    let mut int_text = fill_integer(&int_kinds, &int_digits, thousands).into_iter();
    for t in &toks[..num_start] {
        match t {
            Tok::Digit(_) => out.extend(int_text.next()),
            Tok::Comma => {}
            t => t.push_literal(&mut out),
        }
    }
    if blank {
        out.push_str(&" ".repeat(den_end - num_start));
    } else {
        let num_digits = if num == 0.0 {
            "0".to_owned()
        } else {
            fixed_text(num, 0)
        };
        out.push_str(&fill_integer(&num_kinds, &num_digits, false).concat());
        out.push('/');
        let den_digits = den.to_string();
        out.push_str(&den_digits);
        let spare = den_kinds.iter().skip(den_digits.len());
        out.extend(
            spare
                .filter(|k| **k == '?' && fixed_den.is_none())
                .map(|_| ' '),
        );
    }
    for t in &toks[den_end..] {
        t.push_literal(&mut out);
    }
    out
}

const MONTHS: [&str; 12] = [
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
const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

fn format_date(value: f64, toks: &[Tok], date1904: bool) -> Result<String, ErrorKind> {
    // `.0`, `.00` or `.000` right after seconds shows parts of a second.
    let is_fraction = |i: usize| {
        toks[i] == Tok::Point
            && i > 0
            && matches!(toks[i - 1], Tok::Second(_) | Tok::Elapsed('s', _))
    };
    let zeros = |i: usize| {
        toks[i + 1..]
            .iter()
            .take_while(|t| **t == Tok::Digit('0'))
            .count()
    };
    let places = (0..toks.len())
        .filter(|&i| is_fraction(i))
        .map(|i| zeros(i).min(3))
        .max()
        .unwrap_or(0);
    let unit = 10f64.powi(places as i32);
    if value > max_serial(date1904) as f64 + 1.0 {
        return Err(ErrorKind::Value);
    }
    let ticks = (value * 86_400.0 * unit).round();
    let day_ticks = 86_400.0 * unit;
    let serial = (ticks / day_ticks).floor();
    let in_day = ticks - serial * day_ticks;
    let secs = (in_day / unit).floor() as u64;
    let fraction = (in_day - secs as f64 * unit) as u64;
    let serial = serial as i64;
    let (year, month, day) = ymd_from_serial(serial, date1904).ok_or(ErrorKind::Value)?;
    let (month_name, day_name) = (
        MONTHS[month as usize - 1],
        DAYS[weekday(serial, date1904) as usize],
    );
    let (hour, minute, second) = (secs / 3600, secs / 60 % 60, secs % 60);
    let twelve = toks.iter().any(|t| matches!(t, Tok::AmPm | Tok::AP(..)));
    let total_secs = serial as u64 * 86_400 + secs;
    let number = |v: u64, letters: usize| match letters {
        1 => v.to_string(),
        _ => format!("{v:02}"),
    };
    let mut out = String::new();
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Tok::Point if is_fraction(i) => {
                let n = zeros(i);
                if n > 0 {
                    let digits = format!("{fraction:0>places$}");
                    out.push('.');
                    out.push_str(&digits);
                }
                i += n;
            }
            Tok::Year(1 | 2) => out.push_str(&format!("{:02}", year.rem_euclid(100))),
            Tok::Year(_) => out.push_str(&format!("{year:04}")),
            Tok::Month(3) => out.push_str(&month_name[..3]),
            Tok::Month(5) => out.push_str(&month_name[..1]),
            Tok::Month(n @ (1 | 2)) => out.push_str(&number(u64::from(month), *n)),
            Tok::Month(_) => out.push_str(month_name),
            Tok::Day(3) => out.push_str(&day_name[..3]),
            Tok::Day(n @ (1 | 2)) => out.push_str(&number(u64::from(day), *n)),
            Tok::Day(_) => out.push_str(day_name),
            Tok::Hour(n) if twelve => out.push_str(&number((hour + 11) % 12 + 1, *n)),
            Tok::Hour(n) => out.push_str(&number(hour, *n)),
            Tok::Minute(n) => out.push_str(&number(minute, *n)),
            Tok::Second(n) => out.push_str(&number(second, *n)),
            Tok::AmPm => out.push_str(if hour < 12 { "AM" } else { "PM" }),
            Tok::AP(a, p) => out.push(if hour < 12 { *a } else { *p }),
            Tok::Elapsed(part, n) => {
                let v = match part {
                    'h' => total_secs / 3600,
                    'm' => total_secs / 60,
                    _ => total_secs,
                };
                out.push_str(&format!("{v:0>n$}"));
            }
            // A number placeholder in a date.
            Tok::Digit(_) | Tok::Exp(_) | Tok::General => return Err(ErrorKind::Value),
            t => t.push_literal(&mut out),
        }
        i += 1;
    }
    Ok(out)
}
