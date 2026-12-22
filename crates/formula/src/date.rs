//! Excel date serial numbers.
//!
//! In the 1900 system serial 1 is 1900-01-01 and serial 60 is the fictitious
//! 1900-02-29 that Excel keeps for Lotus 1-2-3 compatibility, so every serial
//! from 61 (1900-03-01) on is one more than the true day count. In the 1904
//! system serial 0 is 1904-01-01.

/// 9999-12-31 in the 1900 system.
pub const MAX_SERIAL_1900: i64 = 2_958_465;
/// 9999-12-31 in the 1904 system.
pub const MAX_SERIAL_1904: i64 = 2_957_003;

/// A calendar date and wall-clock time, supplied by the caller for TODAY and NOW.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DateTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl DateTime {
    /// The serial for the date part, or `None` if out of range.
    pub fn date_serial(&self, date1904: bool) -> Option<i64> {
        serial_from_ymd(i64::from(self.year), self.month, self.day, date1904)
    }

    /// Date and time as one serial number.
    pub fn serial(&self, date1904: bool) -> Option<f64> {
        let day = self.date_serial(date1904)? as f64;
        let secs =
            f64::from(self.hour.min(23) * 3600 + self.minute.min(59) * 60 + self.second.min(59));
        Some(day + secs / 86_400.0)
    }
}

pub(crate) fn max_serial(date1904: bool) -> i64 {
    if date1904 {
        MAX_SERIAL_1904
    } else {
        MAX_SERIAL_1900
    }
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(m);
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

/// Days in a month as Excel counts them: February 1900 has 29 in the 1900 system.
pub(crate) fn days_in_month(y: i64, m: u32, date1904: bool) -> u32 {
    match m {
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(y) || (!date1904 && y == 1900) => 29,
        2 => 28,
        _ => 31,
    }
}

/// Serial of the first day of a month; may be negative or past the end.
pub(crate) fn month_start(y: i64, m: u32, date1904: bool) -> i64 {
    if date1904 {
        days_from_civil(y, m, 1) - days_from_civil(1904, 1, 1)
    } else {
        let s = days_from_civil(y, m, 1) - days_from_civil(1899, 12, 31);
        if (y, m) > (1900, 2) { s + 1 } else { s }
    }
}

fn in_range(serial: i64, date1904: bool) -> Option<i64> {
    (0..=max_serial(date1904))
        .contains(&serial)
        .then_some(serial)
}

/// Serial of an exact calendar date, or `None` if the date is invalid or out of range.
pub fn serial_from_ymd(y: i64, m: u32, d: u32, date1904: bool) -> Option<i64> {
    if !(1..=12).contains(&m)
        || !(1..=9999).contains(&y)
        || d < 1
        || d > days_in_month(y, m, date1904)
    {
        return None;
    }
    in_range(month_start(y, m, date1904) + i64::from(d) - 1, date1904)
}

/// The DATE function: years 0 to 1899 have 1900 added, months and days carry over.
pub fn date_function(year: f64, month: f64, day: f64, date1904: bool) -> Option<i64> {
    const LIMIT: f64 = 1e8;
    if !(year.abs() < LIMIT && month.abs() < LIMIT && day.abs() < LIMIT) {
        return None;
    }
    let (year, month, day) = (
        year.trunc() as i64,
        month.trunc() as i64,
        day.trunc() as i64,
    );
    let year = if (0..1900).contains(&year) {
        year + 1900
    } else {
        year
    };
    if !(0..10_000).contains(&year) {
        return None;
    }
    let total = year * 12 + month - 1;
    let y = total.div_euclid(12);
    let m = (total.rem_euclid(12) + 1) as u32;
    if !(-1..=10_000).contains(&y) {
        return None;
    }
    in_range(month_start(y, m, date1904) + day - 1, date1904)
}

/// Year, month and day of a serial. Serial 0 in the 1900 system is 1900-01-00.
pub fn ymd_from_serial(serial: i64, date1904: bool) -> Option<(i64, u32, u32)> {
    in_range(serial, date1904)?;
    if date1904 {
        return Some(civil_from_days(days_from_civil(1904, 1, 1) + serial));
    }
    let base = days_from_civil(1899, 12, 31);
    Some(match serial {
        0 => (1900, 1, 0),
        60 => (1900, 2, 29),
        s if s < 60 => civil_from_days(base + s),
        s => civil_from_days(base + s - 1),
    })
}

/// Day of the week, 0 for Sunday. Like Excel, treats 1900-01-01 as a Sunday.
pub(crate) fn weekday(serial: i64, date1904: bool) -> u32 {
    let shift = if date1904 { 5 } else { 6 };
    (serial + shift).rem_euclid(7) as u32
}

/// EDATE and EOMONTH.
pub(crate) fn add_months(
    serial: i64,
    months: i64,
    end_of_month: bool,
    date1904: bool,
) -> Option<i64> {
    let (y, m, d) = ymd_from_serial(serial, date1904)?;
    if months.abs() > 1_000_000 {
        return None;
    }
    let total = y * 12 + i64::from(m) - 1 + months;
    let (y, m) = (total.div_euclid(12), (total.rem_euclid(12) + 1) as u32);
    if !(0..=9999).contains(&y) {
        return None;
    }
    let dim = days_in_month(y, m, date1904);
    let day = match end_of_month {
        // EOMONTH does not count the fictitious day.
        true if (y, m) == (1900, 2) => 28,
        true => dim,
        false => d.min(dim),
    };
    in_range(month_start(y, m, date1904) + i64::from(day) - 1, date1904)
}
