//! More of loans, savings and what things are still worth.

use super::more_math::strict;
use super::{Def, FnResult, addin, new, num, some};
use crate::ast::Expr;
use crate::eval::Eval;
use crate::value::{ErrorKind, Value};

pub(super) static DEFS: &[Def] = &[
    some("MIRR", 3, 3, ".1", mirr),
    new("RRI", 3, 3, rri),
    new("PDURATION", 3, 3, pduration),
    addin("FVSCHEDULE", 2, 2, "1.", fvschedule),
    new("ISPMT", 4, 4, ispmt),
    addin("DOLLARDE", 2, 2, "1", dollarde),
    addin("DOLLARFR", 2, 2, "1", dollarfr),
    new("VDB", 5, 7, vdb),
];

fn mirr(ev: &Eval, args: &[Expr]) -> FnResult {
    let flows = ev.numbers(&args[..1])?;
    let finance = ev.number(&args[1])?;
    let reinvest = ev.number(&args[2])?;
    let n = flows.len() as f64;
    if n < 2.0 || finance <= -1.0 || reinvest <= -1.0 {
        return Err(ErrorKind::Div0);
    }
    let worth = |rate: f64, wanted: fn(f64) -> bool| {
        let years = flows.iter().zip(1..);
        let chosen = years.filter(|(f, _)| wanted(**f));
        chosen.map(|(f, i)| f / (1.0 + rate).powi(i)).sum::<f64>()
    };
    let earned = worth(reinvest, |f| f > 0.0) * (1.0 + reinvest).powf(n);
    let paid = worth(finance, |f| f < 0.0) * (1.0 + finance);
    if earned == 0.0 || paid == 0.0 {
        return Err(ErrorKind::Div0);
    }
    num((-earned / paid).powf(1.0 / (n - 1.0)) - 1.0)
}

fn rri(ev: &Eval, args: &[Expr]) -> FnResult {
    let n = ev.number(&args[0])?;
    let (pv, fv) = (ev.number(&args[1])?, ev.number(&args[2])?);
    if n <= 0.0 || pv == 0.0 {
        return Err(ErrorKind::Num);
    }
    num((fv / pv).powf(1.0 / n) - 1.0)
}

fn pduration(ev: &Eval, args: &[Expr]) -> FnResult {
    let rate = ev.number(&args[0])?;
    let (pv, fv) = (ev.number(&args[1])?, ev.number(&args[2])?);
    if rate <= 0.0 || pv <= 0.0 || fv <= 0.0 {
        return Err(ErrorKind::Num);
    }
    num((fv.ln() - pv.ln()) / rate.ln_1p())
}

fn fvschedule(ev: &Eval, args: &[Expr]) -> FnResult {
    let mut worth = strict(ev, &args[0])?;
    ev.for_each(&args[1..], &mut |v, _| {
        worth *= 1.0
            + match v {
                Value::Number(n) => n,
                Value::Blank => 0.0,
                Value::Error(k) => return Err(k),
                _ => return Err(ErrorKind::Value),
            };
        Ok(())
    })?;
    num(worth)
}

fn ispmt(ev: &Eval, args: &[Expr]) -> FnResult {
    let rate = ev.number(&args[0])?;
    let (per, n) = (ev.number(&args[1])?, ev.number(&args[2])?);
    let pv = ev.number(&args[3])?;
    if n == 0.0 {
        return Err(ErrorKind::Div0);
    }
    num(pv * rate * (per / n - 1.0))
}

/// The digits after the point count parts of `fraction`: 1.02 with 16 is
/// one and two sixteenths.
fn parts(ev: &Eval, args: &[Expr]) -> Result<(f64, f64, f64), ErrorKind> {
    let x = strict(ev, &args[0])?;
    let fraction = strict(ev, &args[1])?.trunc();
    if fraction < 0.0 {
        return Err(ErrorKind::Num);
    }
    if fraction == 0.0 {
        return Err(ErrorKind::Div0);
    }
    Ok((x, fraction, 10f64.powf(fraction.log10().ceil())))
}

fn dollarde(ev: &Eval, args: &[Expr]) -> FnResult {
    let (x, fraction, scale) = parts(ev, args)?;
    num(x.trunc() + x.fract() * scale / fraction)
}

fn dollarfr(ev: &Eval, args: &[Expr]) -> FnResult {
    let (x, fraction, scale) = parts(ev, args)?;
    num(x.trunc() + x.fract() * fraction / scale)
}

/// Declining balance from one time to another, with even amounts from where
/// they are larger.
fn vdb(ev: &Eval, args: &[Expr]) -> FnResult {
    let cost = ev.number(&args[0])?;
    let salvage = ev.number(&args[1])?;
    let life = ev.number(&args[2])?;
    let (start, end) = (ev.number(&args[3])?, ev.number(&args[4])?);
    let factor = match args.get(5) {
        None | Some(Expr::Missing) => 2.0,
        Some(e) => ev.number(e)?,
    };
    let stay = ev.opt_bool(args.get(6), false)?;
    if cost < 0.0
        || salvage < 0.0
        || life <= 0.0
        || start < 0.0
        || end < start
        || end > life
        || factor <= 0.0
    {
        return Err(ErrorKind::Num);
    }
    if life > 1e6 {
        return Err(ErrorKind::Num);
    }
    let whole_periods = end.ceil() as u64;
    ev.charge(whole_periods)?;
    let (mut book, mut total) = (cost, 0.0);
    let mut even = None;
    for i in 0..whole_periods {
        let from = i as f64;
        let left = (book - salvage).max(0.0);
        let declining = (book * factor / life).min(left);
        let straight = match life - from {
            rest if rest > 0.0 => left / rest,
            _ => left,
        };
        let amount = match even {
            Some(amount) => amount,
            None if !stay && straight > declining => {
                even = Some(straight);
                straight
            }
            None => declining,
        };
        let amount = amount.min(left);
        // The part of this period that counts.
        let part = (end.min(from + 1.0) - start.max(from)).max(0.0);
        total += amount * part;
        book -= amount;
    }
    num(total)
}
