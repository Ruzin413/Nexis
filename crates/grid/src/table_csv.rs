//! Reads files of separated texts: the encoding, the separator, and what the
//! texts of each column are.

use std::borrow::Cow;

use ed_formula::date::serial_from_ymd;
use ed_formula::{MAX_COLS, MAX_ROWS};
use ed_model::sheet::CellValue;

use crate::entry::{Entry, MAX_TEXT};

/// Rows looked at to guess how a file is written.
pub const LOOKED_AT: usize = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coding {
    Utf8,
    Utf16Le,
    Utf16Be,
    /// Windows-1252, of older programs in Western languages.
    Western,
}

impl Coding {
    pub const ALL: [(Coding, &'static str); 4] = [
        (Coding::Utf8, "Unicode (UTF-8)"),
        (Coding::Utf16Le, "Unicode (UTF-16)"),
        (Coding::Utf16Be, "Unicode (UTF-16, big end first)"),
        (Coding::Western, "Western (Windows-1252)"),
    ];

    pub fn guess(bytes: &[u8]) -> Coding {
        match bytes {
            [0xef, 0xbb, 0xbf, ..] => return Coding::Utf8,
            [0xff, 0xfe, ..] => return Coding::Utf16Le,
            [0xfe, 0xff, ..] => return Coding::Utf16Be,
            _ => {}
        }
        // Separators and line ends have a zero beside them in UTF-16.
        let head = &bytes[..bytes.len().min(4096)];
        let zeros = |from: usize| {
            head.iter()
                .skip(from)
                .step_by(2)
                .filter(|b| **b == 0)
                .count()
        };
        let (even, odd) = (zeros(0), zeros(1));
        if odd * 20 > head.len() && odd > even {
            return Coding::Utf16Le;
        }
        if even * 20 > head.len() {
            return Coding::Utf16Be;
        }
        match std::str::from_utf8(bytes) {
            Ok(_) => Coding::Utf8,
            // A file cut off in the middle of a letter.
            Err(e) if e.error_len().is_none() && e.valid_up_to() > 0 => Coding::Utf8,
            Err(_) => Coding::Western,
        }
    }

    pub fn decode(self, bytes: &[u8]) -> String {
        let text = match self {
            Coding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
            Coding::Utf16Le | Coding::Utf16Be => {
                let unit = |b: &[u8]| match self {
                    Coding::Utf16Le => u16::from_le_bytes([b[0], b[1]]),
                    _ => u16::from_be_bytes([b[0], b[1]]),
                };
                let units = bytes.chunks_exact(2).map(unit);
                let letters = char::decode_utf16(units);
                letters.map(|c| c.unwrap_or('\u{fffd}')).collect()
            }
            Coding::Western => bytes.iter().map(|b| western(*b)).collect(),
        };
        match text.strip_prefix('\u{feff}') {
            Some(rest) => rest.to_owned(),
            None => text,
        }
    }
}

fn western(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9f => HIGH[usize::from(b - 0x80)],
        _ => char::from(b),
    }
}

/// The records of a text, one by one. A record may go on over several lines
/// inside of quotes.
pub struct Records<'a> {
    rest: &'a str,
    separator: &'a str,
    /// A quote was never closed; from there on quotes are letters.
    broken: bool,
}

pub fn records<'a>(text: &'a str, separator: &'a str) -> Records<'a> {
    Records {
        rest: text,
        separator,
        broken: false,
    }
}

impl<'a> Records<'a> {
    /// The text in quotes at the start of `rest`, and what follows it.
    fn quoted(&mut self, rest: &'a str) -> Option<(Cow<'a, str>, &'a str)> {
        let inside = rest.strip_prefix('"').filter(|_| !self.broken)?;
        let mut text = Cow::Borrowed("");
        let mut from = 0;
        while let Some(n) = inside[from..].find('"') {
            let end = from + n;
            let double = inside[end + 1..].starts_with('"');
            let part = &inside[from..end + usize::from(double)];
            match text.is_empty() {
                true => text = Cow::Borrowed(part),
                false => text.to_mut().push_str(part),
            }
            if !double {
                return Some((text, &inside[end + 1..]));
            }
            from = end + 2;
        }
        self.broken = true;
        None
    }

    /// Where an unquoted text ends: at a separator or the end of the line.
    fn end(&self, text: &str) -> usize {
        let bytes = text.as_bytes();
        let line = |b: u8| b == b'\n' || b == b'\r';
        match self.separator.as_bytes() {
            [] => bytes.iter().position(|b| line(*b)),
            [one] => bytes.iter().position(|b| b == one || line(*b)),
            many => (0..bytes.len()).find(|i| line(bytes[*i]) || bytes[*i..].starts_with(many)),
        }
        .unwrap_or(bytes.len())
    }
}

impl<'a> Iterator for Records<'a> {
    type Item = Vec<Cow<'a, str>>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.rest.is_empty() {
            return None;
        }
        let mut record = Vec::new();
        loop {
            let cut = self.separator != " ";
            let spaces = move |c: char| c == ' ' && cut;
            let start = self.rest.trim_start_matches(spaces);
            let (field, after) = match self.quoted(start) {
                Some((text, after)) => {
                    let end = self.end(after);
                    let more = after[..end].trim_end();
                    let text = match more.is_empty() {
                        true => text,
                        false => Cow::Owned(text.into_owned() + more),
                    };
                    (text, &after[end..])
                }
                None => {
                    let end = self.end(start);
                    (
                        Cow::Borrowed(start[..end].trim_end_matches(spaces)),
                        &start[end..],
                    )
                }
            };
            if record.len() < MAX_COLS as usize {
                record.push(field);
            }
            let next = after.strip_prefix(self.separator);
            match next.filter(|_| !self.separator.is_empty()) {
                Some(rest) => self.rest = rest,
                None => {
                    let line = after.strip_prefix("\r\n");
                    self.rest = line.or_else(|| after.get(1..)).unwrap_or("");
                    return Some(record);
                }
            }
        }
    }
}

pub const SEPARATORS: [(&str, &str); 5] = [
    ("Comma", ","),
    ("Semicolon", ";"),
    ("Tab", "\t"),
    ("Vertical bar", "|"),
    ("Space", " "),
];

/// The separator that cuts most lines into equally many parts, as a place in
/// [`SEPARATORS`]. A space is never guessed.
pub fn guess_separator(text: &str) -> usize {
    let mut best = (0, 0);
    for (i, name) in [(2, "\t"), (1, ";"), (3, "|"), (0, ",")] {
        let rows = records(text, name).filter(|r| r.len() > 1 || !r[0].is_empty());
        let mut counts: Vec<usize> = rows.take(200).map(|r| r.len()).collect();
        let lines = counts.len();
        counts.retain(|n| *n > 1);
        counts.sort_unstable();
        let Some(usual) = counts.get(counts.len() / 2) else {
            continue;
        };
        let alike = counts.iter().filter(|n| *n == usual).count() * 100 / lines;
        if alike > best.0 {
            best = (alike, i);
        }
    }
    best.1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateOrder {
    DayFirst,
    MonthFirst,
    YearFirst,
}

/// What the texts of a column are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Numbers where a text is one, and text elsewhere.
    Numbers,
    Text,
    Dates(DateOrder),
    /// Dates of the Nepali calendar. No date of a cell can hold them, so they
    /// stay texts.
    Nepali,
    LeftOut,
}

/// How numbers and dates are written in a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    /// 1.234,5 instead of 1,234.5.
    pub decimal_comma: bool,
    /// For dates such as 3/4/2024, which can be read both ways.
    pub month_first: bool,
}

/// Digits of Devanagari as those of English, and whether there were some.
fn plain_digits(t: &str) -> (Cow<'_, str>, bool) {
    if !t.chars().any(|c| ('०'..='९').contains(&c)) {
        return (Cow::Borrowed(t), false);
    }
    let plain = |c: char| match c {
        '०'..='९' => char::from(b'0' + (c as u32 - '०' as u32) as u8),
        c => c,
    };
    (Cow::Owned(t.chars().map(plain).collect()), true)
}

/// A text that is a number, and the format that writes it as it was. Codes
/// with zeros in front, long card and telephone numbers and 12E3 are none.
fn number(text: &str, decimal_comma: bool) -> Option<(f64, Option<&'static str>)> {
    let (plain, nepali) = plain_digits(text.trim());
    let mut t = plain.as_ref();
    let percent = t.ends_with('%');
    t = t.strip_suffix('%').unwrap_or(t).trim_end();
    let mut minus = false;
    if let Some(inner) = t.strip_prefix('(').and_then(|t| t.strip_suffix(')')) {
        (t, minus) = (inner, true);
    } else if let Some(rest) = t.strip_prefix(['-', '−']) {
        (t, minus) = (rest, true);
    } else if let Some(rest) = t.strip_prefix('+') {
        // +9779812345678 is a telephone number.
        t = Some(rest).filter(|r| r.len() < 9)?;
    }
    let (point, comma) = if decimal_comma {
        (',', '.')
    } else {
        ('.', ',')
    };
    let (t, power) = match t.split_once(['e', 'E']) {
        Some((m, p)) if m.contains(point) || p.starts_with(['+', '-']) => {
            (m, p.parse::<i32>().ok().filter(|p| p.abs() < 400)?)
        }
        Some(_) => return None,
        None => (t, 0),
    };
    let (whole, part) = t.split_once(point).unwrap_or((t, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if !digits(part) || whole.is_empty() && part.is_empty() {
        return None;
    }
    let grouped = whole.contains(comma);
    let mut clean = String::with_capacity(t.len() + 1);
    if grouped {
        // 1,234,567 and 12,34,567.
        let groups: Vec<&str> = whole.split(comma).collect();
        let last = groups.len() - 1;
        for (i, g) in groups.iter().enumerate() {
            let fits = match i {
                0 => (1..=3).contains(&g.len()),
                _ if i == last => g.len() == 3,
                _ => (2..=3).contains(&g.len()),
            };
            if !fits || !digits(g) {
                return None;
            }
            clean.push_str(g);
        }
    } else {
        if !digits(whole) {
            return None;
        }
        clean.push_str(whole);
    }
    if clean.len() > 1 && clean.starts_with('0') || clean.len() + part.len() > 17 {
        return None;
    }
    if part.is_empty() && clean.len() > 15 {
        return None;
    }
    if !part.is_empty() {
        clean.push('.');
        clean.push_str(part);
    }
    let mut value: f64 = clean.parse().ok()?;
    value *= 10f64.powi(power);
    if percent {
        value /= 100.0;
    }
    let format = match (nepali, percent, grouped, part.is_empty()) {
        (false, true, _, true) => Some("0%"),
        (false, true, _, false) => Some("0.00%"),
        (false, false, true, true) => Some("#,##0"),
        (false, false, true, false) => Some("#,##0.00"),
        (false, false, false, _) => None,
        (true, true, ..) => Some("[$-4000439]0%"),
        (true, false, true, true) => Some("[$-4000439]#,##0"),
        (true, false, true, false) => Some("[$-4000439]#,##0.00"),
        (true, false, false, true) => Some("[$-4000439]0"),
        (true, false, false, false) => Some("[$-4000439]0.00"),
    };
    let value = if minus { -value } else { value };
    value.is_finite().then_some((value, format))
}

/// Digits only, but a code: with zeros in front, or too long for a number.
fn is_code(text: &str) -> bool {
    let (t, _) = plain_digits(text.trim());
    let digits = t.strip_prefix('+').unwrap_or(&t);
    let all = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    all && (digits.len() > 1 && digits.starts_with('0')
        || digits.len() > 15
        || t.len() > 9 && t.len() > digits.len())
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

/// Year, month and day of a date in the parts of its text, before the order is
/// known: a named month says which it is.
struct DateParts {
    parts: [u32; 3],
    /// The place of a month written as a word.
    named: Option<usize>,
    /// The first part has four digits.
    year_first: bool,
    /// Of the day, and whether seconds are written.
    time: Option<(f64, bool)>,
}

fn date_parts(text: &str) -> Option<DateParts> {
    let (plain, _) = plain_digits(text.trim());
    let t = plain.as_ref();
    if t.len() > 40 || !t.starts_with(|c: char| c.is_ascii_alphanumeric()) {
        return None;
    }
    let (day, time) = match t.split_once('T').filter(|(d, _)| d.len() == 10) {
        Some((d, time)) => (d, Some(time.strip_suffix('Z').unwrap_or(time))),
        None => match t.find(':') {
            Some(colon) => {
                let cut = t[..colon].rfind(' ')?;
                (t[..cut].trim_end(), Some(&t[cut + 1..]))
            }
            None => (t, None),
        },
    };
    let time = match time {
        Some(time) => Some(time_of(time)?),
        None => None,
    };
    let mut words = day
        .split(['/', '-', '.', ' ', ','])
        .filter(|p| !p.is_empty());
    let words = [
        words.next()?,
        words.next()?,
        words.next().filter(|_| words.next().is_none())?,
    ];
    let mut parts = [0; 3];
    let mut named = None;
    for (i, w) in words.into_iter().enumerate() {
        if w.bytes().all(|b| b.is_ascii_digit()) && w.len() <= 4 {
            parts[i] = w.parse().ok()?;
        } else {
            let w = w.to_ascii_lowercase();
            let month = MONTHS
                .iter()
                .position(|m| w.len() >= 3 && m.starts_with(&w));
            parts[i] = month.or((w == "sept").then_some(8))? as u32 + 1;
            if named.replace(i).is_some() {
                return None;
            }
        }
    }
    // 1.2.3 is a version, 12-3-4 may be anything.
    let long = [words[0].len(), words[2].len()];
    let year_first = long[0] == 4;
    let two = long[1] == 2 && named.is_some() || long[1] == 2 && !day.contains('.');
    if !year_first && long[1] != 4 && !two || year_first && long[1] > 2 {
        return None;
    }
    Some(DateParts {
        parts,
        named,
        year_first,
        time,
    })
}

/// A time as a part of the day, and whether seconds are written.
fn time_of(t: &str) -> Option<(f64, bool)> {
    let lower = t.trim().to_ascii_lowercase();
    let (t, half) = match (lower.strip_suffix("am"), lower.strip_suffix("pm")) {
        (Some(t), _) => (t.trim_end(), Some(0)),
        (_, Some(t)) => (t.trim_end(), Some(12)),
        _ => (lower.as_str(), None),
    };
    let mut parts = t.split(':');
    let mut part = |most: u32| {
        let p = parts.next()?;
        let n = p.parse::<u32>().ok()?;
        (p.len() <= 2 && n <= most).then_some(n)
    };
    let (mut hour, minute) = (part(23)?, part(59)?);
    let second = match parts.next() {
        Some(s) => Some(s.parse::<f64>().ok().filter(|s| (0.0..60.0).contains(s))?),
        None => None,
    };
    if parts.next().is_some() {
        return None;
    }
    if let Some(half) = half {
        hour = Some(hour).filter(|h| (1..=12).contains(h))? % 12 + half;
    }
    let seconds = f64::from(hour * 3600 + minute * 60) + second.unwrap_or(0.0);
    Some((seconds / 86_400.0, second.is_some()))
}

impl DateParts {
    /// Year, month, day.
    fn in_order(&self, order: DateOrder) -> (u32, u32, u32) {
        let [a, b, c] = self.parts;
        let (y, m, d) = match (self.year_first, self.named, order) {
            (true, ..) => return (a, b, c),
            (_, Some(0), _) => (c, a, b),
            (_, Some(_), _) => (c, b, a),
            (_, None, DateOrder::MonthFirst) => (c, a, b),
            _ => (c, b, a),
        };
        let y = match y {
            0..=29 => 2000 + y,
            30..=99 => 1900 + y,
            y => y,
        };
        (y, m, d)
    }

    fn serial(&self, order: DateOrder, date1904: bool) -> Option<f64> {
        let (y, m, d) = self.in_order(order);
        // 31 February is no date.
        let longest = match m {
            2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            1..=12 => 31,
            _ => return None,
        };
        if d == 0 || d > longest {
            return None;
        }
        let day = serial_from_ymd(i64::from(y), m, d, date1904)?;
        Some(day as f64 + self.time.map_or(0.0, |t| t.0))
    }
}

/// The value of a date with the format that writes it as it was.
fn date(text: &str, order: DateOrder, date1904: bool) -> Option<(f64, &'static str)> {
    let parts = date_parts(text)?;
    let value = parts.serial(order, date1904)?;
    let format = match (parts.named.is_some(), parts.year_first, order, parts.time) {
        (true, _, _, None) => "d mmm yyyy",
        (true, ..) => "d mmm yyyy h:mm",
        (_, true, _, None) => "yyyy-mm-dd",
        (_, true, _, Some((_, false))) => "yyyy-mm-dd hh:mm",
        (_, true, ..) => "yyyy-mm-dd hh:mm:ss",
        (_, _, DateOrder::MonthFirst, None) => "mm/dd/yyyy",
        (_, _, DateOrder::MonthFirst, _) => "mm/dd/yyyy hh:mm",
        (_, _, _, None) => "dd/mm/yyyy",
        _ => "dd/mm/yyyy hh:mm",
    };
    Some((value, format))
}

/// What is known about a column after some of its texts.
#[derive(Clone, Debug)]
struct Seen {
    texts: usize,
    numbers: usize,
    code: bool,
    dates: usize,
    day_first: bool,
    month_first: bool,
    year_first: bool,
    /// Years that are some of the Nepali calendar today.
    nepali: usize,
}

/// Looks at whole columns, so that one text does not become a date among
/// others that are none.
pub fn kinds<'a>(
    rows: impl Iterator<Item = Vec<Cow<'a, str>>>,
    style: Style,
    date1904: bool,
) -> Vec<Kind> {
    let mut all: Vec<Seen> = Vec::new();
    for row in rows {
        for (i, text) in row.iter().enumerate() {
            if i == all.len() {
                all.push(Seen {
                    texts: 0,
                    numbers: 0,
                    code: false,
                    dates: 0,
                    day_first: true,
                    month_first: true,
                    year_first: false,
                    nepali: 0,
                });
            }
            let seen = &mut all[i];
            if text.trim().is_empty() {
                continue;
            }
            seen.texts += 1;
            if number(text, style.decimal_comma).is_some() {
                seen.numbers += 1;
                continue;
            }
            seen.code |= is_code(text);
            // Once a column has other texts its dates stay texts as well.
            if seen.dates + 1 < seen.texts {
                continue;
            }
            let Some(parts) = date_parts(text) else {
                continue;
            };
            seen.dates += 1;
            let (year, month, day) = parts.in_order(DateOrder::DayFirst);
            if (2070..=2099).contains(&year) && parts.named.is_none() {
                seen.nepali += usize::from((1..=12).contains(&month) && (1..=32).contains(&day));
            }
            seen.day_first &= parts.serial(DateOrder::DayFirst, date1904).is_some();
            seen.month_first &= parts.serial(DateOrder::MonthFirst, date1904).is_some();
            seen.year_first |= parts.year_first;
        }
    }
    let kind = |s: Seen| {
        if s.code {
            return Kind::Text;
        }
        if s.texts == 0 || s.dates < s.texts {
            return Kind::Numbers;
        }
        if s.nepali == s.dates {
            return Kind::Nepali;
        }
        match (s.day_first, s.month_first) {
            (false, false) => Kind::Text,
            _ if s.year_first => Kind::Dates(DateOrder::YearFirst),
            (true, true) if style.month_first => Kind::Dates(DateOrder::MonthFirst),
            (true, _) => Kind::Dates(DateOrder::DayFirst),
            _ => Kind::Dates(DateOrder::MonthFirst),
        }
    };
    all.into_iter().map(kind).collect()
}

/// Whether numbers have a decimal comma: some can only be read so, and none
/// can only be read the other way.
pub fn has_decimal_comma<'a>(rows: impl Iterator<Item = Vec<Cow<'a, str>>>) -> bool {
    let (mut comma, mut point) = (0, 0);
    for text in rows.flatten() {
        match (
            number(&text, true).is_some(),
            number(&text, false).is_some(),
        ) {
            (true, false) => comma += 1,
            (false, true) => point += 1,
            _ => {}
        }
    }
    comma > point
}

/// Whether the first record names the columns.
pub fn has_headings<'a>(rows: impl Iterator<Item = Vec<Cow<'a, str>>>, style: Style) -> bool {
    let mut rows = rows;
    let Some(first) = rows.next() else {
        return false;
    };
    let mut names = std::collections::HashSet::new();
    let named = first.iter().all(|t| {
        let value =
            number(t, style.decimal_comma).is_some() || date_parts(t).is_some() || is_code(t);
        !t.trim().is_empty() && !value && names.insert(t.trim().to_lowercase())
    });
    named && rows.next().is_some()
}

/// What a text becomes in a cell. Nothing in a file becomes a formula.
pub fn entry(text: &str, kind: Kind, style: Style, date1904: bool) -> Entry {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Entry::Clear;
    }
    let value = |value, format| Entry::Value { value, format };
    let read = match kind {
        Kind::Numbers => number(trimmed, style.decimal_comma),
        Kind::Dates(order) => date(trimmed, order, date1904).map(|(v, f)| (v, Some(f))),
        _ => None,
    };
    if let Some((n, format)) = read {
        return value(CellValue::Number(n), format);
    }
    if kind == Kind::Numbers {
        match trimmed {
            "TRUE" | "True" | "true" => return value(CellValue::Bool(true), None),
            "FALSE" | "False" | "false" => return value(CellValue::Bool(false), None),
            _ => {}
        }
    }
    let mut text = text.to_owned();
    if text.len() > MAX_TEXT {
        let mut units = 0;
        let end = text.char_indices().find(|(_, c)| {
            units += c.len_utf16();
            units > MAX_TEXT
        });
        if let Some((end, _)) = end {
            text.truncate(end);
        }
    }
    // A number kept as text stays one when the cell is edited.
    let format = number(trimmed, style.decimal_comma).is_some() || is_code(trimmed);
    value(CellValue::Text(text), format.then_some("@"))
}

/// How many records of a file there is room for from `row` on.
pub fn room_below(row: u32) -> usize {
    (MAX_ROWS - row) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const PLAIN: Style = Style {
        decimal_comma: false,
        month_first: false,
    };

    fn read(text: &str, separator: &str) -> Vec<Vec<String>> {
        let rows = records(text, separator);
        rows.map(|r| r.into_iter().map(Cow::into_owned).collect())
            .collect()
    }

    fn column(texts: &[&str]) -> Kind {
        let rows = texts.iter().map(|t| vec![Cow::Borrowed(*t)]);
        kinds(rows, PLAIN, false)[0]
    }

    #[test]
    fn records_are_read_as_rfc_4180_says() {
        assert_eq!(
            read("a,b\r\n\"Tea, green\",\"5\"\" cup\"\r\n,\r\n", ","),
            [["a", "b"], ["Tea, green", "5\" cup"], ["", ""]]
        );
        assert_eq!(
            read("\"दुई\nलाइन\", राम \nx,y", ","),
            [["दुई\nलाइन", "राम"], ["x", "y"]]
        );
        // A quote that is never closed is a letter.
        assert_eq!(read("a,\"b\nc,d", ","), [["a", "\"b"], ["c", "d"]]);
        assert_eq!(read("5\" pipe;2\n", ";"), [["5\" pipe", "2"]]);
        assert_eq!(read("a::b", "::"), [["a", "b"]]);
        assert_eq!(read("a\n\nb", ",").len(), 3);
    }

    #[test]
    fn encodings_are_recognized() {
        let text = "नाम,रकम\nसीता,5\n";
        let wide = |f: fn(u16) -> [u8; 2]| text.encode_utf16().flat_map(f).collect::<Vec<u8>>();
        let mut marked = vec![0xff, 0xfe];
        marked.extend(wide(u16::to_le_bytes));
        for (bytes, coding) in [
            (text.as_bytes().to_vec(), Coding::Utf8),
            ([b"\xef\xbb\xbf", text.as_bytes()].concat(), Coding::Utf8),
            (marked, Coding::Utf16Le),
            (wide(u16::to_le_bytes), Coding::Utf16Le),
            (wide(u16::to_be_bytes), Coding::Utf16Be),
        ] {
            assert_eq!(Coding::guess(&bytes), coding);
            assert_eq!(coding.decode(&bytes), text);
        }
        assert_eq!(Coding::guess(b"caf\xe9;\x80 5"), Coding::Western);
        assert_eq!(Coding::Western.decode(b"caf\xe9;\x80 5"), "café;€ 5");
    }

    #[test]
    fn numbers_keep_their_look_and_codes_stay() {
        let n = |t| number(t, false);
        assert_eq!(n("-1234.5"), Some((-1234.5, None)));
        assert_eq!(n("12,34,567.50"), Some((1_234_567.5, Some("#,##0.00"))));
        assert_eq!(n("(1,200)"), Some((-1200.0, Some("#,##0"))));
        assert_eq!(n("12.5%"), Some((0.125, Some("0.00%"))));
        assert_eq!(n("1.5E+3"), Some((1500.0, None)));
        assert_eq!(n("१२,३४५"), Some((12_345.0, Some("[$-4000439]#,##0"))));
        assert_eq!(number("1.234,5", true), Some((1234.5, Some("#,##0.00"))));
        for t in [
            "007",
            "12E3",
            "1,2",
            "1234567890123456",
            "+9779812345678",
            "",
            "-",
            "1.2.3",
        ] {
            assert_eq!(n(t), None, "{t}");
        }
    }

    #[test]
    fn a_column_is_judged_as_a_whole() {
        assert_eq!(column(&["12", "n/a", "5"]), Kind::Numbers);
        assert_eq!(column(&["12", "007"]), Kind::Text);
        assert_eq!(column(&["9841000001", "0142"]), Kind::Text);
        assert_eq!(
            column(&["3/4/2024", "13/4/2024"]),
            Kind::Dates(DateOrder::DayFirst)
        );
        assert_eq!(
            column(&["3/4/2024", "4/13/2024"]),
            Kind::Dates(DateOrder::MonthFirst)
        );
        assert_eq!(column(&["3/4/2024", "13/14/2024"]), Kind::Text);
        assert_eq!(
            column(&["2024-02-29", ""]),
            Kind::Dates(DateOrder::YearFirst)
        );
        // A gene name that Excel turns into the first of March.
        assert_eq!(column(&["MARCH1", "SEPT2"]), Kind::Numbers);
        assert_eq!(column(&["1-2", "3/4"]), Kind::Numbers);
        assert_eq!(column(&["2081-02-32", "2081-01-15"]), Kind::Nepali);
    }

    #[test]
    fn dates_are_serial_numbers() {
        // 2024-05-01 is 45413 in Excel.
        let d = |t, order| date(t, order, false);
        assert_eq!(
            d("2024-05-01", DateOrder::YearFirst),
            Some((45_413.0, "yyyy-mm-dd"))
        );
        assert_eq!(
            d("1/5/24", DateOrder::DayFirst),
            Some((45_413.0, "dd/mm/yyyy"))
        );
        assert_eq!(
            d("5/1/2024", DateOrder::MonthFirst),
            Some((45_413.0, "mm/dd/yyyy"))
        );
        assert_eq!(
            d("1 May 2024", DateOrder::DayFirst),
            Some((45_413.0, "d mmm yyyy"))
        );
        assert_eq!(
            d("2024-05-01T18:00:00Z", DateOrder::YearFirst),
            Some((45_413.75, "yyyy-mm-dd hh:mm:ss"))
        );
        assert_eq!(
            d("1/5/2024 6:00 pm", DateOrder::DayFirst),
            Some((45_413.75, "dd/mm/yyyy hh:mm"))
        );
        assert_eq!(d("2023-02-29", DateOrder::YearFirst), None);
        assert_eq!(d("1.2.3", DateOrder::DayFirst), None);
    }

    #[test]
    fn the_way_a_file_is_written_is_guessed() {
        assert_eq!(guess_separator("a;1,5\nb;2,75\nc;3"), 1);
        assert_eq!(guess_separator("a\tb, c\nd\te"), 2);
        assert_eq!(guess_separator("नाम,उमेर\nराम,5"), 0);
        assert_eq!(guess_separator("one\ntwo"), 0);
        assert!(has_decimal_comma(records("a;1,5\nb;2,75", ";")));
        assert!(!has_decimal_comma(records("a;1.5\nb;1,275", ";")));
        assert!(has_headings(records("नाम,रकम\nराम,5", ","), PLAIN));
        assert!(!has_headings(records("राम,5\nसीता,6", ","), PLAIN));
    }

    #[test]
    fn nothing_becomes_a_formula() {
        let e = entry("=1+1", Kind::Numbers, PLAIN, false);
        let text = CellValue::Text("=1+1".into());
        assert_eq!(
            e,
            Entry::Value {
                value: text,
                format: None
            }
        );
    }

    proptest! {
        #[test]
        fn any_bytes_are_read(bytes in prop::collection::vec(any::<u8>(), 0..400), sep in ".{0,2}") {
            let coding = Coding::guess(&bytes);
            for coding in [coding, Coding::Utf8, Coding::Utf16Be, Coding::Western] {
                let text = coding.decode(&bytes);
                guess_separator(&text);
                let kinds = kinds(records(&text, &sep), PLAIN, false);
                for row in records(&text, &sep) {
                    for (t, kind) in row.iter().zip(&kinds) {
                        entry(t, *kind, PLAIN, false);
                    }
                }
            }
        }

        #[test]
        fn written_records_come_back(rows in prop::collection::vec(prop::collection::vec("[a-c\"\n,क ]{1,6}", 2..4), 1..6)) {
            let quote = |t: &String| format!("\"{}\"", t.replace('"', "\"\""));
            let line = |r: &Vec<String>| r.iter().map(quote).collect::<Vec<_>>().join(",");
            let text = rows.iter().map(line).collect::<Vec<_>>().join("\r\n");
            prop_assert_eq!(read(&text, ","), rows);
        }

        #[test]
        fn texts_like_numbers_and_dates_never_fail(t in "[-+0-9०-९/.:, TZEe%()apmJanMay]{0,24}") {
            number(&t, true);
            number(&t, false);
            if let Some((v, _)) = date(&t, DateOrder::DayFirst, false) {
                prop_assert!(v.is_finite());
            }
        }
    }
}
