//! The items of a field: its different values, or the groups they fall into,
//! in order and with what is shown for them.

use std::cmp::Ordering;
use std::collections::HashMap;

use super::source::plain_text;
use crate::sheet::{CellValue, Pivot, PivotGroup, PivotSort, same_name};

/// The rank of values that are left out.
pub(super) const HIDDEN: u32 = u32::MAX;

pub(super) const BLANK: &str = "(blank)";
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

pub(super) struct Items {
    /// In ascending order.
    pub values: Vec<CellValue>,
    /// What a cell shows for each.
    pub labels: Vec<CellValue>,
    /// For every value in the cache, the place of its item in `values`, or
    /// [`HIDDEN`].
    pub rank: Vec<u32>,
    /// The number format of the labels.
    pub format: String,
}

impl Items {
    pub fn of(pivot: &Pivot, field: usize, date1904: bool) -> Items {
        let f = &pivot.fields[field];
        let empty = crate::sheet::CacheColumn::default();
        let column = pivot.cache.columns.get(f.base.unwrap_or(field));
        let column = column.unwrap_or(&empty);
        let steps = Steps::of(f.group, &column.items);
        let groups: Vec<CellValue> = column
            .items
            .iter()
            .map(|v| group_of(f.group, steps.as_ref(), v, date1904))
            .collect();

        let grouped = f.group != PivotGroup::None;
        let dates = !grouped && column.has_dates();
        let mut order: Vec<(Key, &CellValue)> = Vec::new();
        let mut seen: HashMap<Identity, ()> = HashMap::new();
        for g in &groups {
            if seen.insert(Identity::of(g), ()).is_none() {
                let mut key = Key::of(g, dates);
                if grouped && *g == CellValue::Empty {
                    // Before the groups of numbers.
                    key.kind = 0;
                }
                order.push((key, g));
            }
        }
        order.sort_by(|a, b| a.0.cmp(&b.0));
        if !f.order.is_empty() && f.sort == PivotSort::default() {
            let places: HashMap<Identity, usize> =
                f.order.iter().map(Identity::of).zip(0..).collect();
            let last = f.order.len();
            order.sort_by_key(|(_, v)| places.get(&Identity::of(v)).copied().unwrap_or(last));
        }
        let values: Vec<CellValue> = order.into_iter().map(|(_, g)| g.clone()).collect();

        let ranks: HashMap<Identity, u32> = (0..)
            .zip(&values)
            .map(|(i, v)| (Identity::of(v), i))
            .collect();
        let hidden = |v: &CellValue| {
            f.hidden.iter().any(|h| same_item(h, v))
                || f.chosen
                    .as_ref()
                    .is_some_and(|c| pivot.filters.contains(&field) && !same_item(c, v))
        };
        let hide: Vec<bool> = values.iter().map(hidden).collect();
        let rank = groups
            .iter()
            .map(|g| match ranks.get(&Identity::of(g)) {
                Some(i) if !hide[*i as usize] => *i,
                _ => HIDDEN,
            })
            .collect();
        let has_blank = column.items.contains(&CellValue::Empty);
        let labels = values.iter();
        let first = column.items.iter().filter_map(|v| match v {
            CellValue::Number(n) => Some(*n),
            _ => None,
        });
        let first = first.min_by(f64::total_cmp);
        let first = first.and_then(|n| date(n, date1904));
        let labels = labels.map(|v| label(v, f.group, steps.as_ref(), has_blank, first));
        let format = match f.group {
            PivotGroup::None => column.format.clone(),
            _ => String::new(),
        };
        Items {
            labels: labels.map(fit_label).collect(),
            values,
            rank,
            format,
        }
    }
}

pub(super) fn groups(pivot: &Pivot, field: usize, date1904: bool) -> Vec<(CellValue, String)> {
    let Some(f) = pivot.fields.get(field) else {
        return Vec::new();
    };
    let column = pivot.cache.columns.get(f.base.unwrap_or(field));
    let items = column.map_or(&[][..], |c| &c.items);
    let blank = items.contains(&CellValue::Empty);
    let number = |n: f64| CellValue::Number(n);
    let mut out = Vec::new();
    if let Some(steps) = Steps::of(f.group, items) {
        out.push(match steps.given.0 {
            false if blank => (CellValue::Empty, BLANK.to_owned()),
            _ => (
                number(f64::NEG_INFINITY),
                steps.label(f64::NEG_INFINITY, blank),
            ),
        });
        let mut i = 0.0;
        while i < steps.count().min(MAX_GROUPS) {
            let start = steps.start + i * steps.step;
            out.push((number(start), steps.label(start, blank)));
            i += 1.0;
        }
        let end = f64::INFINITY;
        out.push((number(end), steps.label(end, blank)));
        return out;
    }
    let dates = items.iter().filter_map(|v| match v {
        CellValue::Number(n) => Some((*n, date(*n, date1904)?)),
        _ => None,
    });
    let first = dates.clone().min_by(|a, b| a.0.total_cmp(&b.0));
    let last = dates.max_by(|a, b| a.0.total_cmp(&b.0));
    let (Some((_, first)), Some((end, last))) = (first, last) else {
        return out;
    };
    let short = |(y, m, d): (i64, u32, u32)| format!("{m}/{d}/{y}");
    // Blank cells are in there, whatever its name says.
    out.push((number(f64::NEG_INFINITY), format!("<{}", short(first))));
    let list: Vec<f64> = match f.group {
        PivotGroup::None | PivotGroup::Steps { .. } => return Vec::new(),
        PivotGroup::Years => (first.0..=last.0).map(|y| y as f64).collect(),
        PivotGroup::Quarters => (1..=4).map(f64::from).collect(),
        PivotGroup::Months => (1..=12).map(f64::from).collect(),
        PivotGroup::Days => {
            let days = [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
            let month = |(m, days)| (1..=days).map(move |d| f64::from(m * 100 + d));
            (1..).zip(days).flat_map(month).collect()
        }
    };
    let name = |n: f64| plain_text(&label(&number(n), f.group, None, blank, None));
    out.extend(list.into_iter().map(|n| (number(n), name(n))));
    // With a time of day it is the last moment, else the day after.
    let after = if end.fract() == 0.0 { end + 1.0 } else { end };
    let after = date(after, date1904).unwrap_or(last);
    out.push((number(f64::INFINITY), format!(">{}", short(after))));
    out
}

/// Excel has no more groups than this in a field either.
const MAX_GROUPS: f64 = 32_000.0;

/// Numbers stay numbers with a format; anything else becomes text.
fn fit_label(label: CellValue) -> CellValue {
    match label {
        CellValue::Number(_) | CellValue::Text(_) => label,
        CellValue::Empty => CellValue::Text(BLANK.to_owned()),
        other => CellValue::Text(plain_text(&other)),
    }
}

pub(super) fn same_item(a: &CellValue, b: &CellValue) -> bool {
    match (a, b) {
        (CellValue::Text(a), CellValue::Text(b)) => same_name(a, b),
        _ => a == b,
    }
}

/// An item for looking it up: a hash of numbers and of text without case.
#[derive(PartialEq, Eq, Hash)]
pub(super) enum Identity {
    Blank,
    Number(u64),
    Text(String),
    Bool(bool),
    Error(String),
}

impl Identity {
    pub fn of(v: &CellValue) -> Identity {
        match v {
            CellValue::Empty => Identity::Blank,
            CellValue::Number(n) => Identity::Number((n + 0.0).to_bits()),
            CellValue::Text(t) => Identity::Text(t.to_lowercase()),
            CellValue::Bool(b) => Identity::Bool(*b),
            CellValue::Error(e) => Identity::Error(e.clone()),
        }
    }
}

/// Sorts numbers, then text, logical values, dates, errors and blanks.
struct Key {
    kind: u8,
    number: f64,
    text: String,
}

impl Key {
    fn of(v: &CellValue, dates: bool) -> Key {
        let (kind, number, text) = match v {
            CellValue::Number(n) => (if dates { 4 } else { 1 }, *n, String::new()),
            CellValue::Text(t) => (2, 0.0, sort_key(t)),
            CellValue::Bool(b) => (3, f64::from(u8::from(*b)), String::new()),
            CellValue::Error(e) => (5, 0.0, e.clone()),
            CellValue::Empty => (6, 0.0, String::new()),
        };
        Key { kind, number, text }
    }

    fn cmp(&self, o: &Key) -> Ordering {
        (self.kind.cmp(&o.kind))
            .then_with(|| self.number.total_cmp(&o.number))
            .then_with(|| self.text.cmp(&o.text))
    }
}

/// Text for sorting: without case, and with accents counting only between
/// words that are the same without them.
fn sort_key(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut accents = false;
    for c in text.chars().flat_map(char::to_lowercase) {
        let base = match c {
            'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'ď' | 'đ' => 'd',
            'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
            'ì'..='ï' | 'ī' | 'į' => 'i',
            'ł' => 'l',
            'ñ' | 'ń' | 'ň' => 'n',
            'ò'..='ö' | 'ø' | 'ō' | 'ő' => 'o',
            'ř' => 'r',
            'ś' | 'ş' | 'š' => 's',
            'ť' => 't',
            'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
            'ý' | 'ÿ' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            c => c,
        };
        accents |= base != c;
        plain.push(base);
    }
    if accents {
        plain.push('\0');
        plain.extend(text.chars().flat_map(char::to_lowercase));
    }
    plain
}

/// Groups of numbers with their bounds worked out.
struct Steps {
    start: f64,
    end: f64,
    step: f64,
    /// The bounds were given, and values can lie outside.
    given: (bool, bool),
    whole: bool,
}

impl Steps {
    fn of(group: PivotGroup, items: &[CellValue]) -> Option<Steps> {
        let PivotGroup::Steps { start, end, step } = group else {
            return None;
        };
        let numbers = items.iter().filter_map(|v| match v {
            CellValue::Number(n) if n.is_finite() => Some(*n),
            _ => None,
        });
        let min = numbers.clone().fold(f64::INFINITY, f64::min);
        let max = numbers.clone().fold(f64::NEG_INFINITY, f64::max);
        let step = if step > 0.0 && step.is_finite() {
            step
        } else {
            1.0
        };
        let first = start.unwrap_or(if min.is_finite() { min } else { 0.0 });
        let last = end.unwrap_or(if max.is_finite() { max } else { first });
        let whole = |n: f64| n.fract() == 0.0;
        Some(Steps {
            start: first,
            end: last.max(first),
            step,
            given: (start.is_some(), end.is_some()),
            whole: whole(first) && whole(step) && numbers.clone().all(whole),
        })
    }

    fn count(&self) -> f64 {
        ((self.end - self.start) / self.step).ceil().max(1.0)
    }

    /// Where the last group ends.
    fn limit(&self) -> f64 {
        self.start + self.count() * self.step
    }

    fn group(&self, n: f64) -> CellValue {
        if n < self.start {
            return CellValue::Number(f64::NEG_INFINITY);
        }
        if self.given.1 && n > self.end {
            return CellValue::Number(f64::INFINITY);
        }
        let mut i = ((n - self.start) / self.step).floor();
        // The largest number belongs to the last group: 30-40 after 20-29.
        if n == self.limit() {
            i -= 1.0;
        }
        CellValue::Number(self.start + i * self.step)
    }

    fn label(&self, start: f64, has_blank: bool) -> String {
        if start == f64::NEG_INFINITY {
            let blank = if has_blank { " or (blank)" } else { "" };
            return format!("<{}{blank}", self.start);
        }
        if start == f64::INFINITY {
            return format!(">{}", tidy(self.limit()));
        }
        let end = start + self.step;
        let closed = end == self.limit() && end == self.end;
        match self.whole {
            true => format!("{start}-{}", if closed { end } else { end - 1.0 }),
            false => format!("{}-{}", tidy(start), tidy(end)),
        }
    }
}

/// Without the noise of adding up steps.
fn tidy(n: f64) -> f64 {
    let short: f64 = format!("{n:.12e}").parse().unwrap_or(n);
    if short == 0.0 { 0.0 } else { short }
}

fn group_of(group: PivotGroup, steps: Option<&Steps>, v: &CellValue, date1904: bool) -> CellValue {
    if let Some(steps) = steps {
        return match v {
            CellValue::Number(n) => steps.group(*n),
            CellValue::Empty if steps.given.0 => CellValue::Number(f64::NEG_INFINITY),
            other => other.clone(),
        };
    }
    let (CellValue::Number(n), false) = (v, group == PivotGroup::None) else {
        // Blanks among dates are in the group before the first.
        return match v {
            CellValue::Empty if group != PivotGroup::None => CellValue::Number(f64::NEG_INFINITY),
            _ => v.clone(),
        };
    };
    let Some((year, month, day)) = date(*n, date1904) else {
        return CellValue::Error("#NUM!".to_owned());
    };
    CellValue::Number(match group {
        PivotGroup::Years => year as f64,
        PivotGroup::Quarters => f64::from((month - 1) / 3 + 1),
        PivotGroup::Months => f64::from(month),
        PivotGroup::Days => f64::from(month * 100 + day),
        PivotGroup::None | PivotGroup::Steps { .. } => *n,
    })
}

/// Year, month and day of a serial number.
pub(super) fn date(serial: f64, date1904: bool) -> Option<(i64, u32, u32)> {
    if !(0.0..=2_958_466.0).contains(&serial) {
        return None;
    }
    let mut days = serial.floor() as i64;
    if date1904 {
        days += 1462;
    } else if days == 60 {
        // Excel's calendar has the 29th of February 1900.
        return Some((1900, 2, 29));
    } else if days < 60 {
        days += 1;
    }
    // Days since the 1st of March of year 0, in eras of 400 years.
    let z = days + 693_899;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    Some((yoe + era * 400 + i64::from(month <= 2), month, day))
}

/// `first` is the first day among dates.
fn label(
    v: &CellValue,
    group: PivotGroup,
    steps: Option<&Steps>,
    has_blank: bool,
    first: Option<(i64, u32, u32)>,
) -> CellValue {
    let CellValue::Number(n) = v else {
        return v.clone();
    };
    if steps.is_none() && *n == f64::NEG_INFINITY {
        let (y, m, d) = first.unwrap_or_default();
        return CellValue::Text(format!("<{m}/{d}/{y}"));
    }
    let month = |m: f64| MONTHS.get(m as usize - 1).copied().unwrap_or_default();
    CellValue::Text(match group {
        PivotGroup::None => return v.clone(),
        PivotGroup::Years => n.to_string(),
        PivotGroup::Quarters => format!("Qtr{n}"),
        PivotGroup::Months => month(*n).to_owned(),
        PivotGroup::Days => format!("{}-{}", n % 100.0, month((n / 100.0).floor())),
        PivotGroup::Steps { .. } => steps.map_or(String::new(), |s| s.label(*n, has_blank)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_of_serial_numbers() {
        assert_eq!(date(1.0, false), Some((1900, 1, 1)));
        assert_eq!(date(59.0, false), Some((1900, 2, 28)));
        assert_eq!(date(60.0, false), Some((1900, 2, 29)));
        assert_eq!(date(61.0, false), Some((1900, 3, 1)));
        assert_eq!(date(45_356.75, false), Some((2024, 3, 5)));
        assert_eq!(date(0.0, true), Some((1904, 1, 1)));
        assert_eq!(date(2_958_465.0, false), Some((9999, 12, 31)));
        assert_eq!(date(-1.0, false), None);
        assert_eq!(date(f64::NAN, false), None);
    }

    #[test]
    fn accents_count_last() {
        let mut words = ["zebra", "Éclair", "eclair", "Unit", "apple", "Ünit", "Tea"];
        words.sort_by_key(|w| sort_key(w));
        let want = ["apple", "eclair", "Éclair", "Tea", "Unit", "Ünit", "zebra"];
        assert_eq!(words, want);
    }
}
