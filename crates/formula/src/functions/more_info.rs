//! Numbers of sheets, values as text, and working days with other weekends.

use super::dates::{strict_serial, whole_serial};
use super::more_math::strict;
use super::{Def, FnResult, addin, many, new, num, val};
use crate::array::{View, combine};
use crate::ast::Expr;
use crate::coerce::{check_text, to_number, to_text};
use crate::date::{max_serial, weekday};
use crate::eval::{Eval, Operand};
use crate::value::{ErrorKind, Value};

pub(super) static DEFS: &[Def] = &[
    Def {
        takes: "",
        ..new("SHEET", 0, 1, sheet)
    },
    Def {
        takes: "",
        ..new("SHEETS", 0, 1, sheets)
    },
    many("VALUETOTEXT", 1, 2, valuetotext),
    many("ARRAYTOTEXT", 1, 2, arraytotext),
    new("ENCODEURL", 1, 1, encodeurl),
    addin("NETWORKDAYS.INTL", 2, 4, "111.", networkdays_intl),
    addin("WORKDAY.INTL", 2, 4, "111.", workday_intl),
];

fn sheet(ev: &Eval, args: &[Expr]) -> FnResult {
    let index = match args.first() {
        None | Some(Expr::Missing) => ev.ctx.cell.sheet,
        Some(e) => match ev.operand(e) {
            Operand::Ref(a) => a.sheet,
            Operand::Value(Value::Error(k)) => return Err(k),
            op => {
                let name = to_text(&ev.deref(op))?;
                ev.src.sheet_index(&name).ok_or(ErrorKind::NA)?
            }
        },
    };
    num(f64::from(index) + 1.0)
}

fn sheets(ev: &Eval, args: &[Expr]) -> FnResult {
    match args.first() {
        None | Some(Expr::Missing) => num(f64::from(ev.src.sheet_count().ok_or(ErrorKind::NA)?)),
        Some(e) => match ev.operand(e) {
            Operand::Ref(_) => num(1.0),
            Operand::Value(Value::Error(k)) => Err(k),
            _ => Err(ErrorKind::NA),
        },
    }
}

/// A value as text; `strict` writes it as a formula would.
fn written(v: &Value, strict: bool) -> String {
    match v {
        Value::Text(t) if strict => format!("\"{}\"", t.replace('"', "\"\"")),
        Value::Error(k) => k.as_str().to_owned(),
        v => to_text(v).unwrap_or_default(),
    }
}

fn is_strict(ev: &Eval, e: Option<&Expr>) -> Result<bool, ErrorKind> {
    match ev.opt_number(e, 0.0)?.trunc() {
        0.0 => Ok(false),
        1.0 => Ok(true),
        _ => Err(ErrorKind::Value),
    }
}

fn valuetotext(ev: &Eval, args: &[Expr]) -> FnResult {
    let strict = is_strict(ev, args.get(1))?;
    let op = if ev.array {
        ev.operand(&args[0])
    } else {
        ev.eval(&args[0])
    };
    if !(ev.array && op.is_many()) {
        return val(check_text(written(&ev.deref(op), strict))?);
    }
    let v = [View::of(ev, op)];
    let array = combine(ev, &v, &mut |r, c| {
        Ok(Value::Text(written(&v[0].get(ev, r, c), strict)))
    })?;
    Ok(array.operand())
}

fn arraytotext(ev: &Eval, args: &[Expr]) -> FnResult {
    let strict = is_strict(ev, args.get(1))?;
    let v = View::new(ev, &args[0])?;
    let (rows, cols) = v.size();
    // Longer than a cell can hold.
    if u64::from(rows) * u64::from(cols) > 1 << 15 {
        return Err(ErrorKind::Value);
    }
    ev.charge(u64::from(rows) * u64::from(cols))?;
    let mut out = String::new();
    if strict {
        out.push('{');
    }
    for r in 0..rows {
        for c in 0..cols {
            if r + c > 0 {
                out.push_str(match (strict, c) {
                    (true, 0) => ";",
                    (true, _) => ",",
                    (false, _) => ", ",
                });
            }
            out.push_str(&written(&v.get(ev, r, c), strict));
        }
    }
    if strict {
        out.push('}');
    }
    val(check_text(out)?)
}

fn encodeurl(ev: &Eval, args: &[Expr]) -> FnResult {
    let mut out = String::new();
    for b in ev.text(&args[0])?.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => {
                out.push(char::from(b));
            }
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    val(check_text(out)?)
}

/// Which days of the week are free, from Monday on.
type Weekend = [bool; 7];

fn weekend(ev: &Eval, e: Option<&Expr>) -> Result<Weekend, ErrorKind> {
    let two = |first: usize| {
        let mut free = [false; 7];
        free[first] = true;
        free[(first + 1) % 7] = true;
        free
    };
    let value = match e {
        None | Some(Expr::Missing) => return Ok(two(5)),
        Some(e) => ev.value(e),
    };
    if let Value::Text(t) = &value {
        let days = t.as_bytes();
        if days.len() != 7 || days.iter().any(|d| !matches!(d, b'0' | b'1')) {
            return Err(ErrorKind::Value);
        }
        return Ok(std::array::from_fn(|i| days[i] == b'1'));
    }
    match to_number(&value, ev.date1904())?.trunc() {
        // Saturday and Sunday, Sunday and Monday, and so on.
        n if (1.0..=7.0).contains(&n) => Ok(two((n as usize + 4) % 7)),
        // Sunday only, Monday only, and so on.
        n if (11.0..=17.0).contains(&n) => {
            Ok(std::array::from_fn(|i| i == (n as usize - 11 + 6) % 7))
        }
        _ => Err(ErrorKind::Num),
    }
}

/// The days that nobody works though the weekend does not say so.
fn holidays(ev: &Eval, e: Option<&Expr>, free: &Weekend) -> Result<Vec<i64>, ErrorKind> {
    let mut out = Vec::new();
    if let Some(e) = e.filter(|e| **e != Expr::Missing) {
        ev.for_each(std::slice::from_ref(e), &mut |v, _| {
            match v {
                Value::Blank => {}
                Value::Bool(_) => return Err(ErrorKind::Value),
                v => out.push(whole_serial(to_number(&v, ev.date1904())?)?),
            }
            Ok(())
        })?;
    }
    out.retain(|s| !free[day_of_week(ev, *s)]);
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// 0 for Monday.
fn day_of_week(ev: &Eval, serial: i64) -> usize {
    (weekday(serial, ev.date1904()) as usize + 6) % 7
}

fn networkdays_intl(ev: &Eval, args: &[Expr]) -> FnResult {
    let (a, b) = (strict_serial(ev, &args[0])?, strict_serial(ev, &args[1])?);
    let free = weekend(ev, args.get(2))?;
    let holidays = holidays(ev, args.get(3), &free)?;
    let (first, last) = (a.min(b), a.max(b));
    let days = last - first + 1;
    let works = |from: i64, count: i64| {
        let days = (from..from + count).filter(|s| !free[day_of_week(ev, *s)]);
        days.count() as i64
    };
    // The odd days are at the end, whatever weekday they are.
    let weeks = days / 7;
    let n = weeks * works(first, 7) + works(first + weeks * 7, days % 7);
    let off = holidays.iter().filter(|s| (first..=last).contains(s));
    let n = n - off.count() as i64;
    num(if a > b { -n } else { n } as f64)
}

fn workday_intl(ev: &Eval, args: &[Expr]) -> FnResult {
    let start = strict_serial(ev, &args[0])?;
    let n = strict(ev, &args[1])?.trunc();
    let free = weekend(ev, args.get(2))?;
    if free.iter().all(|f| *f) {
        return Err(ErrorKind::Value);
    }
    let holidays = holidays(ev, args.get(3), &free)?;
    if n == 0.0 {
        return num(start as f64);
    }
    if n.abs() > 1e7 {
        return Err(ErrorKind::Num);
    }
    let step = n.signum() as i64;
    let per_week = free.iter().filter(|f| !**f).count() as i64;
    let mut at = start;
    let mut left = n.abs() as i64;
    while left > 0 {
        // Whole weeks at once, but not the last days.
        let weeks = (left - 1) / per_week;
        if weeks > 0 {
            let to = at + weeks * 7 * step;
            let off = holidays.iter().filter(|s| match step > 0 {
                true => **s > at && **s <= to,
                false => **s < at && **s >= to,
            });
            left -= weeks * per_week - off.count() as i64;
            at = to;
            continue;
        }
        at += step;
        if !(0..=max_serial(ev.date1904())).contains(&at) {
            return Err(ErrorKind::Num);
        }
        let off = free[day_of_week(ev, at)] || holidays.binary_search(&at).is_ok();
        left -= i64::from(!off);
    }
    num(at as f64)
}
