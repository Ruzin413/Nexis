use super::{FnResult, num};
use crate::ast::Expr;
use crate::date::{add_months, date_function, weekday as weekday_of, ymd_from_serial};
use crate::eval::Eval;
use crate::value::ErrorKind;

/// A date argument as a whole serial number.
fn serial(ev: &Eval, e: &Expr) -> Result<i64, ErrorKind> {
    let s = ev.number(e)?;
    if s < 0.0 || s >= 1e8 {
        return Err(ErrorKind::Num);
    }
    Ok(s.trunc() as i64)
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
    let s = serial(ev, &args[0])?;
    let months = ev.number(&args[1])?.trunc();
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
