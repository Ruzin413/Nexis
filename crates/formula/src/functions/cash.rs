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
    if paid == 0.0 {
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
    let factor = ev.opt_number(args.get(5), 2.0)?;
    let stay = ev.opt_bool(args.get(6), false)?;
    if cost < 0.0
        || salvage < 0.0
        || life <= 0.0
        || start < 0.0
        || end < start
        || end > life
        || factor < 0.0
        || life > 1e6
    {
        return Err(ErrorKind::Num);
    }
    ev.charge(end as u64 + 2)?;
    if cost < salvage && !stay {
        // Excel writes it up at once.
        return num(if start == 0.0 && end > 0.0 {
            cost - salvage
        } else {
            0.0
        });
    }
    let rate = (factor / life).min(1.0);
    let (mut book, mut total, mut at) = (cost, 0.0, 0.0);
    // With a start within a year the years are counted from there, unless
    // the method stays the same all the time.
    let mut step = match start.fract() {
        part if part > 0.0 && !stay => part,
        _ => 1.0,
    };
    while at < end {
        let next = if stay {
            at + step
        } else {
            (at + step).min(end)
        };
        let left = (book - salvage).max(0.0);
        let declining = book * rate;
        let straight = left / (life - at);
        let yearly = match !stay && straight > declining {
            true => straight,
            false => declining.min(left),
        };
        let amount = yearly * (next - at);
        let counted = (end.min(next) - start.max(at)).max(0.0);
        total += amount * counted / (next - at);
        book -= amount;
        at = next;
        step = 1.0;
    }
    num(total)
}
