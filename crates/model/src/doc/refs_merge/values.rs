//! Numbers and days in the list of people, and how a field shows them.

use std::cmp::Ordering;

use crate::doc_ops::format_moment;

/// `1,234.50`, `-3` or `१२३` as a number.
pub(super) fn number(text: &str) -> Option<f64> {
    let mut out = String::with_capacity(text.len());
    for c in text.trim().chars() {
        match c {
            ',' => {}
            '०'..='९' => out.push(char::from(b'0' + (c as u32 - '०' as u32) as u8)),
            '0'..='9' | '.' | '-' | '+' => out.push(c),
            _ => return None,
        }
    }
    out.parse().ok().filter(|n: &f64| n.is_finite())
}

/// Two values as numbers if both are, otherwise as text, whatever their
/// case.
pub(super) fn compare(a: &str, b: &str) -> Ordering {
    SortKey::new(a).cmp(&SortKey::new(b))
}

pub(super) struct SortKey {
    number: Option<f64>,
    text: String,
}

impl SortKey {
    pub fn new(text: &str) -> Self {
        SortKey {
            number: number(text),
            text: text.trim().to_lowercase(),
        }
    }
}

impl Ord for SortKey {
    /// Empty ones first, then numbers, then text.
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.number, other.number) {
            (Some(a), Some(b)) => a.total_cmp(&b),
            (Some(_), None) if !other.text.is_empty() => Ordering::Less,
            (None, Some(_)) if !self.text.is_empty() => Ordering::Greater,
            _ => self.text.cmp(&other.text),
        }
    }
}

impl PartialOrd for SortKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for SortKey {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for SortKey {}

/// A number in a picture such as `#,##0.00`, or `$0;($0)` with one for
/// numbers below zero. What is no number stays as it is.
pub(super) fn in_picture(value: &str, picture: &str) -> String {
    let Some(n) = number(value) else {
        return value.to_string();
    };
    let mut pictures = picture.split(';');
    let first = pictures.next().unwrap_or_default();
    let below = pictures.next().filter(|_| n < 0.0);
    let zero = pictures.next().filter(|_| n == 0.0);
    let used = below.or(zero).unwrap_or(first);
    let is_digit = |c: char| matches!(c, '0' | '#' | 'x');
    let (Some(start), Some(end)) = (used.find(is_digit), used.rfind(is_digit)) else {
        return used.replace('\'', "");
    };
    let digits = &used[start..=end];
    let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
    let places = part.chars().filter(|c| is_digit(*c)).count().min(15);
    let needed = part.chars().filter(|c| *c == '0').count().min(15);
    let mut shown = format!("{:.places$}", n.abs());
    let mut cents = String::new();
    if let Some((w, c)) = shown.split_once('.') {
        cents = c.to_string();
        shown = w.to_string();
    }
    while cents.len() > needed && cents.ends_with('0') {
        cents.pop();
    }
    let least = whole.chars().filter(|c| *c == '0').count().min(15);
    if shown == "0" && least == 0 {
        shown.clear();
    }
    while shown.len() < least {
        shown.insert(0, '0');
    }
    if whole.contains(',') {
        let mut at = shown.len();
        while at > 3 {
            at -= 3;
            shown.insert(at, ',');
        }
    }
    if !cents.is_empty() {
        shown = format!("{shown}.{cents}");
    }
    let sign = if n < 0.0 && below.is_none() { "-" } else { "" };
    let text = |s: &str| s.replace('\'', "");
    format!(
        "{}{sign}{shown}{}",
        text(&used[..start]),
        text(&used[end + 1..])
    )
}

/// `2026-12-22`, `22.12.2026`, `12/22/2026` and the like, with or without
/// a time, as `2026-12-22T00:00`.
fn moment(value: &str) -> Option<String> {
    let value = value.trim();
    let (day, time) = value.split_once([' ', 'T']).unwrap_or((value, ""));
    let mut n = day.split(['-', '/', '.']);
    let mut part = || n.next()?.parse::<u32>().ok();
    let (a, b, c) = (part()?, part()?, part()?);
    if n.next().is_some() {
        return None;
    }
    let (y, m, d) = match () {
        _ if a > 31 => (a, b, c),
        // Points stand behind the day first; else the month is first, if it
        // can be.
        _ if day.contains('.') || a > 12 => (c, b, a),
        _ => (c, a, b),
    };
    let y = if y < 100 { y + 2000 } else { y };
    let mut clock = time.split(':').map(|t| t.trim().parse::<u32>().ok());
    let (h, min) = (clock.next().flatten(), clock.next().flatten());
    let time = format!("{:02}:{:02}", h.unwrap_or(0), min.unwrap_or(0));
    Some(format!("{y:04}-{m:02}-{d:02}T{time}"))
}

/// A day in a format such as `d MMMM yyyy`. What is no day stays as it is.
pub(super) fn in_format(value: &str, format: &str) -> String {
    let shown = moment(value).and_then(|m| format_moment(&m, format, false));
    shown.unwrap_or_else(|| value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_days_are_shown_as_word_shows_them() {
        for (value, picture, shown) in [
            ("1234.5", "0.00", "1234.50"),
            ("1234.5", "#,##0.00", "1,234.50"),
            ("1234567", "#,##0", "1,234,567"),
            ("-12.5", "$0.00;($0.00)", "($12.50)"),
            ("-12.5", "0.0", "-12.5"),
            ("7", "000", "007"),
            ("0.5", "0%", "0%"),
            ("abc", "0.00", "abc"),
            ("12", "'Rs. '#,##0", "Rs. 12"),
        ] {
            assert_eq!(in_picture(value, picture), shown, "{value} {picture}");
        }
        for (value, shown) in [
            ("2026-12-24", "24 December 2026"),
            ("12/24/2026", "24 December 2026"),
            ("24/12/2026", "24 December 2026"),
            ("24.12.2026", "24 December 2026"),
            ("5.1.2026 10:30:00", "5 January 2026"),
            ("tomorrow", "tomorrow"),
            ("2026-13-45", "2026-13-45"),
        ] {
            assert_eq!(in_format(value, "d MMMM yyyy"), shown);
        }
    }

    #[test]
    fn values_have_an_order() {
        assert_eq!(compare("9", "10"), Ordering::Less);
        assert_eq!(compare("1,000", "१०००"), Ordering::Equal);
        assert_eq!(compare("Rai", "rai "), Ordering::Equal);
        assert_eq!(compare("", "0"), Ordering::Less);
        assert_eq!(compare("9", "a"), Ordering::Less);
        assert_eq!(compare("कमल", "राम"), Ordering::Less);
    }
}
