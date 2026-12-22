//! Spans of time that filters and rules name: this week, last month, Q2.

use ed_formula::date::{serial_from_ymd, ymd_from_serial};
use ed_model::sheet::DateGroup;

use crate::book::Book;

/// What a name stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Period {
    /// The first and the last day, as serial numbers.
    Days(i64, i64),
    /// These months of any year.
    Months(u32, u32),
}

impl Period {
    /// `name` as files write it, seen from the day `today`.
    pub fn new(name: &str, today: i64, date1904: bool) -> Option<Period> {
        let (year, month, _) = ymd_from_serial(today, date1904)?;
        // The first day of a month counted from January of this year.
        let first = |m: i64| {
            let (y, m) = (year + m.div_euclid(12), m.rem_euclid(12) as u32 + 1);
            serial_from_ymd(y, m, 1, date1904)
        };
        let months = |from: i64, count: i64| {
            let last = first(from + count)? - 1;
            Some(Period::Days(first(from)?, last))
        };
        let month = i64::from(month) - 1;
        let quarter = month / 3 * 3;
        let sunday = today - (today + if date1904 { 5 } else { 6 }).rem_euclid(7);
        let days = |from, count| Some(Period::Days(from, from + count - 1));
        match name {
            "today" => days(today, 1),
            "yesterday" => days(today - 1, 1),
            "tomorrow" => days(today + 1, 1),
            "last7Days" => days(today - 6, 7),
            "thisWeek" => days(sunday, 7),
            "lastWeek" => days(sunday - 7, 7),
            "nextWeek" => days(sunday + 7, 7),
            "thisMonth" => months(month, 1),
            "lastMonth" => months(month - 1, 1),
            "nextMonth" => months(month + 1, 1),
            "thisQuarter" => months(quarter, 3),
            "lastQuarter" => months(quarter - 3, 3),
            "nextQuarter" => months(quarter + 3, 3),
            "thisYear" => months(0, 12),
            "lastYear" => months(-12, 12),
            "nextYear" => months(12, 12),
            "yearToDate" => Some(Period::Days(first(0)?, today)),
            _ => {
                let (kind, n) = name.split_at_checked(1)?;
                let n: u32 = n.parse().ok()?;
                match kind {
                    "Q" if (1..=4).contains(&n) => Some(Period::Months(n * 3 - 2, n * 3)),
                    "M" if (1..=12).contains(&n) => Some(Period::Months(n, n)),
                    _ => None,
                }
            }
        }
    }

    pub fn contains(&self, serial: f64, date1904: bool) -> bool {
        let day = serial.floor() as i64;
        match *self {
            Period::Days(first, last) => (first..=last).contains(&day),
            Period::Months(first, last) => {
                ymd_from_serial(day, date1904).is_some_and(|(_, m, _)| (first..=last).contains(&m))
            }
        }
    }
}

/// The day of a serial number.
pub(crate) fn day_of(serial: f64, date1904: bool) -> Option<DateGroup> {
    let (y, m, d) = ymd_from_serial(serial.floor() as i64, date1904)?;
    Some(DateGroup {
        year: y as i32,
        month: Some(m as u8),
        day: Some(d as u8),
    })
}

/// Digits as the number parser knows them.
pub(crate) fn western_digits(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\u{966}'..='\u{96F}' => char::from(b'0' + (c as u32 - 0x966) as u8),
            c => c,
        })
        .collect()
}

impl Book {
    /// Today as a serial number.
    pub(crate) fn today(&self) -> i64 {
        let now = self.now();
        let date1904 = self.workbook().date1904;
        serial_from_ymd(i64::from(now.year), now.month, now.day, date1904).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn periods_are_seen_from_today() {
        // Checked against Excel: Tuesday, 22 December 2026 is 46378.
        let days = |name| match Period::new(name, 46378, false) {
            Some(Period::Days(a, b)) => (a, b),
            other => panic!("{name}: {other:?}"),
        };
        let day = |y, m, d| serial_from_ymd(y, m, d, false).unwrap();
        assert_eq!(day(2026, 12, 22), 46378);
        assert_eq!(days("thisWeek"), (day(2026, 12, 20), day(2026, 12, 26)));
        assert_eq!(days("nextMonth"), (day(2027, 1, 1), day(2027, 1, 31)));
        assert_eq!(days("lastQuarter"), (day(2026, 7, 1), day(2026, 9, 30)));
        assert_eq!(days("nextQuarter"), (day(2027, 1, 1), day(2027, 3, 31)));
        assert_eq!(days("lastYear"), (day(2025, 1, 1), day(2025, 12, 31)));
        assert_eq!(days("yearToDate"), (day(2026, 1, 1), 46378));
        assert_eq!(days("last7Days"), (46372, 46378));
        // The same Sunday counted from 1904.
        let sunday = serial_from_ymd(2026, 12, 20, true).unwrap();
        let week = Period::new("thisWeek", sunday + 2, true);
        assert_eq!(week, Some(Period::Days(sunday, sunday + 6)));
        let q2 = Period::new("Q2", 46378, false).unwrap();
        assert!(q2.contains(day(2020, 6, 30) as f64 + 0.9, false));
        assert!(!q2.contains(day(2020, 7, 1) as f64, false));
        for unknown in ["", "Q5", "M0", "fortnight", "ग"] {
            assert_eq!(Period::new(unknown, 46378, false), None);
        }
    }
}
