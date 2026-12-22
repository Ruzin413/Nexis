use super::{FnResult, num};
use crate::ast::Expr;
use crate::coerce::{parse_date_time, to_number};
use crate::date::{
    add_months, date_function, days_in_month, max_serial, month_start, weekday as weekday_of,
    ymd_from_serial,
};
use crate::eval::Eval;
use crate::value::{ErrorKind, Value};

/// A date argument as a whole serial number.
fn serial(ev: &Eval, e: &Expr) -> Result<i64, ErrorKind> {
    whole_serial(ev.number(e)?)
}

pub(super) fn whole_serial(s: f64) -> Result<i64, ErrorKind> {
    if s < 0.0 || s >= 1e8 {
        return Err(ErrorKind::Num);
    }
    Ok(s.trunc() as i64)
}

/// A number for the functions that came from Excel's Analysis ToolPak, which
/// refuse booleans.
fn strict_number(ev: &Eval, v: &Value) -> Result<f64, ErrorKind> {
    match v {
        Value::Bool(_) => Err(ErrorKind::Value),
        v => to_number(v, ev.date1904()),
    }
}

pub(super) fn strict_serial(ev: &Eval, e: &Expr) -> Result<i64, ErrorKind> {
    let s = whole_serial(strict_number(ev, &ev.value(e))?)?;
    if s > max_serial(ev.date1904()) {
        return Err(ErrorKind::Num);
    }
    Ok(s)
}

fn ymd(ev: &Eval, e: &Expr) -> Result<(i64, u32, u32), ErrorKind> {
    ymd_from_serial(serial(ev, e)?, ev.date1904()).ok_or(ErrorKind::Num)
}

pub fn date(ev: &Eval, args: &[Expr]) -> FnResult {
    let y = ev.number(&args[0])?;
    let m = ev.number(&args[1])?;
    let d = ev.number(&args[2])?;
    num(date_function(y, m, d, ev.date1904()).ok_or(ErrorKind::Num)? as f64)
}

pub fn year(ev: &Eval, args: &[Expr]) -> FnResult {
    num(ymd(ev, &args[0])?.0 as f64)
}

pub fn month(ev: &Eval, args: &[Expr]) -> FnResult {
    num(f64::from(ymd(ev, &args[0])?.1))
}

pub fn day(ev: &Eval, args: &[Expr]) -> FnResult {
    num(f64::from(ymd(ev, &args[0])?.2))
}

pub fn weekday(ev: &Eval, args: &[Expr]) -> FnResult {
    let s = serial(ev, &args[0])?;
    ymd_from_serial(s, ev.date1904()).ok_or(ErrorKind::Num)?;
    let sunday0 = weekday_of(s, ev.date1904());
    let kind = ev.opt_number(args.get(1), 1.0)?.trunc();
    // Days after the week's first day: 1 is Sunday-first, 2 Monday-first,
    // 11 to 17 start on Monday to Sunday.
    let (first, base) = match kind as i64 {
        1 | 17 => (0, 1),
        2 | 11 => (1, 1),
        3 => (1, 0),
        k @ 12..=16 => ((k - 10) as u32, 1),
        _ => return Err(ErrorKind::Num),
    };
    num(f64::from((sunday0 + 7 - first) % 7 + base))
}

fn months_from(ev: &Eval, args: &[Expr], end_of_month: bool) -> FnResult {
    let s = strict_serial(ev, &args[0])?;
    let months = strict_number(ev, &ev.value(&args[1]))?.trunc();
    if months.abs() > 1e6 {
        return Err(ErrorKind::Num);
    }
    num(add_months(s, months as i64, end_of_month, ev.date1904()).ok_or(ErrorKind::Num)? as f64)
}

pub fn edate(ev: &Eval, args: &[Expr]) -> FnResult {
    months_from(ev, args, false)
}

pub fn eomonth(ev: &Eval, args: &[Expr]) -> FnResult {
    months_from(ev, args, true)
}

pub fn today(ev: &Eval, _: &[Expr]) -> FnResult {
    num(ev
        .ctx
        .now
        .date_serial(ev.date1904())
        .ok_or(ErrorKind::Num)? as f64)
}

pub fn now(ev: &Eval, _: &[Expr]) -> FnResult {
    num(ev.ctx.now.serial(ev.date1904()).ok_or(ErrorKind::Num)?)
}

/// Days after Monday, 0 to 6.
fn after_monday(serial: i64, date1904: bool) -> i64 {
    i64::from((weekday_of(serial, date1904) + 6) % 7)
}

/// Holidays that fall on a weekday, sorted, each once.
fn holidays(ev: &Eval, e: Option<&Expr>) -> Result<Vec<i64>, ErrorKind> {
    let mut out = Vec::new();
    let Some(e) = e else { return Ok(out) };
    let mut add = |v: Value| {
        if v != Value::Blank {
            out.push(whole_serial(strict_number(ev, &v)?)?);
        }
        Ok(())
    };
    ev.for_each(std::slice::from_ref(e), &mut |v, _| add(v))?;
    out.retain(|s| after_monday(*s, ev.date1904()) < 5);
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

pub fn networkdays(ev: &Eval, args: &[Expr]) -> FnResult {
    let start = strict_serial(ev, &args[0])?;
    let end = strict_serial(ev, &args[1])?;
    let free = holidays(ev, args.get(2))?;
    let (first, last) = (start.min(end), start.max(end));
    let days = last - first + 1;
    let odd_days = (0..days % 7)
        .filter(|i| after_monday(first + i, ev.date1904()) < 5)
        .count() as i64;
    let free = free.iter().filter(|s| (first..=last).contains(s)).count() as i64;
    let n = days / 7 * 5 + odd_days - free;
    num(if start > end { -n } else { n } as f64)
}

/// The weekday `n` weekdays after a day, or before it for a negative `n`.
fn add_weekdays(serial: i64, n: i64, date1904: bool) -> i64 {
    let day = after_monday(serial, date1904);
    if n >= 0 {
        let day_or_friday = day.min(4);
        let total = day_or_friday + n;
        serial - day + total / 5 * 7 + total % 5
    } else {
        let (serial, day) = if day > 4 {
            (serial + 7 - day, 0)
        } else {
            (serial, day)
        };
        let total = 4 - day - n;
        serial + 4 - day - total / 5 * 7 - total % 5
    }
}

pub fn workday(ev: &Eval, args: &[Expr]) -> FnResult {
    let start = strict_serial(ev, &args[0])?;
    let n = strict_number(ev, &ev.value(&args[1]))?.trunc();
    let free = holidays(ev, args.get(2))?;
    if n == 0.0 {
        return num(start as f64);
    }
    if n.abs() > 1e7 {
        return Err(ErrorKind::Num);
    }
    let n = n as i64;
    let mut at = start;
    let mut left = n;
    // Every holiday passed over costs one more weekday.
    while left != 0 {
        let next = add_weekdays(at, left, ev.date1904());
        let passed = free
            .iter()
            .filter(|&&s| (s > at && s <= next) || (s < at && s >= next))
            .count() as i64;
        at = next;
        left = passed * n.signum();
    }
    if !(0..=max_serial(ev.date1904())).contains(&at) {
        return Err(ErrorKind::Num);
    }
    num(at as f64)
}

/// ISO weeks belong to the year their Thursday is in.
fn iso_week(s: i64, date1904: bool) -> Option<i64> {
    let (year, _, _) = ymd_from_serial(s, date1904)?;
    let thursday = s - after_monday(s, date1904) + 3;
    let year = if thursday < month_start(year, 1, date1904) {
        year - 1
    } else if thursday >= month_start(year + 1, 1, date1904) {
        year + 1
    } else {
        year
    };
    Some((thursday - month_start(year, 1, date1904)) / 7 + 1)
}

pub fn isoweeknum(ev: &Eval, args: &[Expr]) -> FnResult {
    let s = serial(ev, &args[0])?;
    num(iso_week(s, ev.date1904()).ok_or(ErrorKind::Num)? as f64)
}

pub fn days(ev: &Eval, args: &[Expr]) -> FnResult {
    let end = serial(ev, &args[0])?;
    let start = serial(ev, &args[1])?;
    num((end - start) as f64)
}

/// Days between two dates in years of twelve months with 30 days.
pub fn days360(ev: &Eval, args: &[Expr]) -> FnResult {
    let (y1, m1, mut d1) = ymd(ev, &args[0])?;
    let (y2, m2, mut d2) = ymd(ev, &args[1])?;
    if ev.opt_bool(args.get(2), false)? {
        (d1, d2) = (d1.min(30), d2.min(30));
    } else {
        if d1 == days_in_month(y1, m1, ev.date1904()) && (d1 == 31 || m1 == 2) {
            d1 = 30;
        }
        if d2 == 31 && d1 >= 30 {
            d2 = 30;
        }
    }
    let months = (y2 - y1) * 12 + i64::from(m2) - i64::from(m1);
    num((months * 30 + i64::from(d2) - i64::from(d1)) as f64)
}

/// The date and time a text says, each on its own.
fn date_time(ev: &Eval, e: &Expr) -> Result<f64, ErrorKind> {
    match ev.value(e) {
        Value::Text(t) => {
            parse_date_time(t.trim_matches(' '), ev.date1904()).ok_or(ErrorKind::Value)
        }
        Value::Error(k) => Err(k),
        _ => Err(ErrorKind::Value),
    }
}

pub fn datevalue(ev: &Eval, args: &[Expr]) -> FnResult {
    num(date_time(ev, &args[0])?.floor())
}

pub fn timevalue(ev: &Eval, args: &[Expr]) -> FnResult {
    num(date_time(ev, &args[0])?.rem_euclid(1.0))
}

pub fn weeknum(ev: &Eval, args: &[Expr]) -> FnResult {
    let date1904 = ev.date1904();
    let s = strict_serial(ev, &args[0])?;
    let kind = match args.get(1) {
        Some(e) => strict_number(ev, &ev.value(e))?.trunc(),
        None => 1.0,
    };
    let (year, _, _) = ymd_from_serial(s, date1904).ok_or(ErrorKind::Num)?;
    // The day the week starts on, 0 for Sunday.
    let first_day = match kind as i64 {
        1 | 17 => 0,
        2 | 11 => 1,
        k @ 12..=16 => k - 10,
        21 => {
            return num(iso_week(s, date1904).ok_or(ErrorKind::Num)? as f64);
        }
        _ => return Err(ErrorKind::Num),
    };
    let start = month_start(year, 1, date1904);
    let before = (i64::from(weekday_of(start, date1904)) - first_day).rem_euclid(7);
    num(((s - start + before).div_euclid(7) + 1) as f64)
}

/// DATEDIF, with Excel's results for "md", which can be negative.
pub fn datedif(ev: &Eval, args: &[Expr]) -> FnResult {
    let date1904 = ev.date1904();
    let start = serial(ev, &args[0])?;
    let end = serial(ev, &args[1])?;
    let unit = ev.text(&args[2])?.to_ascii_lowercase();
    let (y1, m1, d1) = ymd_from_serial(start, date1904).ok_or(ErrorKind::Num)?;
    let (y2, m2, d2) = ymd_from_serial(end, date1904).ok_or(ErrorKind::Num)?;
    if start > end {
        return Err(ErrorKind::Num);
    }
    let months = (y2 - y1) * 12 + i64::from(m2) - i64::from(m1) - i64::from(d2 < d1);
    num(match unit.as_str() {
        "y" => months / 12,
        "m" => months,
        "d" => end - start,
        "ym" => months % 12,
        "md" => {
            let days = i64::from(d2) - i64::from(d1);
            if days >= 0 {
                days
            } else if m2 == 1 {
                days + 31
            } else {
                days + i64::from(days_in_month(y2, m2 - 1, date1904))
            }
        }
        "yd" => {
            let year = if (m1, d1) <= (m2, d2) { y2 } else { y2 - 1 };
            end - (month_start(year, m1, date1904) + i64::from(d1) - 1)
        }
        _ => return Err(ErrorKind::Num),
    } as f64)
}

pub fn yearfrac(ev: &Eval, args: &[Expr]) -> FnResult {
    let date1904 = ev.date1904();
    let a = strict_serial(ev, &args[0])?;
    let b = strict_serial(ev, &args[1])?;
    let basis = match args.get(2) {
        Some(e) => strict_number(ev, &ev.value(e))?.trunc(),
        None => 0.0,
    };
    let (start, end) = (a.min(b), a.max(b));
    let (y1, m1, d1) = ymd_from_serial(start, date1904).ok_or(ErrorKind::Num)?;
    let (y2, m2, d2) = ymd_from_serial(end, date1904).ok_or(ErrorKind::Num)?;
    let days = (end - start) as f64;
    let days360 = |d1: u32, d2: u32| {
        let days = (y2 - y1) * 360 + (i64::from(m2) - i64::from(m1)) * 30;
        (days + i64::from(d2) - i64::from(d1)) as f64
    };
    num(match basis as i64 {
        0 => {
            let ends_february = |y, m, d| m == 2 && d == days_in_month(y, m, date1904);
            let (mut from, mut to) = (d1, d2);
            if to == 31 && from >= 30 {
                to = 30;
            }
            if ends_february(y1, m1, d1) {
                from = 30;
                if ends_february(y2, m2, d2) {
                    to = 30;
                }
            }
            days360(from.min(30), to) / 360.0
        }
        1 => {
            let is_leap = |y| days_in_month(y, 2, date1904) == 29;
            let within_a_year = y1 == y2 || (y2 == y1 + 1 && (m1, d1) >= (m2, d2));
            let year = if !within_a_year {
                let all = month_start(y2 + 1, 1, date1904) - month_start(y1, 1, date1904);
                all as f64 / (y2 - y1 + 1) as f64
            } else if (y1 == y2 && is_leap(y1))
                || (y1 != y2 && is_leap(y1) && (m1, d1) <= (2, 29))
                || (y1 != y2 && is_leap(y2) && (m2, d2) >= (2, 29))
            {
                366.0
            } else {
                365.0
            };
            days / year
        }
        2 => days / 360.0,
        3 => days / 365.0,
        4 => days360(d1.min(30), d2.min(30)) / 360.0,
        _ => return Err(ErrorKind::Num),
    })
}

/// Seconds into the day, rounded to a whole second as Excel does.
fn second_of_day(ev: &Eval, e: &Expr) -> Result<i64, ErrorKind> {
    let s = ev.number(e)?;
    if s < 0.0 || s >= max_serial(ev.date1904()) as f64 + 1.0 {
        return Err(ErrorKind::Num);
    }
    Ok((s * 86_400.0).round() as i64 % 86_400)
}

pub fn hour(ev: &Eval, args: &[Expr]) -> FnResult {
    num((second_of_day(ev, &args[0])? / 3600) as f64)
}

pub fn minute(ev: &Eval, args: &[Expr]) -> FnResult {
    num((second_of_day(ev, &args[0])? / 60 % 60) as f64)
}

pub fn second(ev: &Eval, args: &[Expr]) -> FnResult {
    num((second_of_day(ev, &args[0])? % 60) as f64)
}

pub fn time(ev: &Eval, args: &[Expr]) -> FnResult {
    let mut total = 0.0;
    for (e, unit) in args.iter().zip([3600.0, 60.0, 1.0]) {
        let n = ev.number(e)?.trunc();
        if n > 32_767.0 {
            return Err(ErrorKind::Num);
        }
        total += n * unit;
    }
    if total < 0.0 {
        return Err(ErrorKind::Num);
    }
    num(total % 86_400.0 / 86_400.0)
}
