//! Loans and cash flows. Money paid out is negative.

use super::{FnResult, num};
use crate::ast::Expr;
use crate::eval::Eval;
use crate::value::ErrorKind;

/// `(1 + rate)^n - 1`, exact for small rates.
fn growth(rate: f64, n: f64) -> f64 {
    if rate > -1.0 {
        (n * rate.ln_1p()).exp_m1()
    } else {
        (1.0 + rate).powf(n) - 1.0
    }
}

/// What payments of 1 grow to by the last period; `due` when they are made
/// at the start of each period.
fn annuity(rate: f64, n: f64, due: bool) -> f64 {
    if rate == 0.0 {
        return n;
    }
    let early = if due { 1.0 + rate } else { 1.0 };
    early * growth(rate, n) / rate
}

fn due(ev: &Eval, e: Option<&Expr>) -> Result<bool, ErrorKind> {
    Ok(ev.opt_number(e, 0.0)? != 0.0)
}

pub fn pmt(ev: &Eval, args: &[Expr]) -> FnResult {
    let rate = ev.number(&args[0])?;
    let n = ev.number(&args[1])?;
    let pv = ev.number(&args[2])?;
    let fv = ev.opt_number(args.get(3), 0.0)?;
    let due = due(ev, args.get(4))?;
    if n == 0.0 || rate <= -1.0 {
        return Err(ErrorKind::Num);
    }
    num(-(pv * (growth(rate, n) + 1.0) + fv) / annuity(rate, n, due))
}

pub fn pv(ev: &Eval, args: &[Expr]) -> FnResult {
    let rate = ev.number(&args[0])?;
    let n = ev.number(&args[1])?;
    let pmt = ev.number(&args[2])?;
    let fv = ev.opt_number(args.get(3), 0.0)?;
    let due = due(ev, args.get(4))?;
    let factor = growth(rate, n) + 1.0;
    if factor == 0.0 {
        return Err(ErrorKind::Div0);
    }
    num(-(fv + pmt * annuity(rate, n, due)) / factor)
}

pub fn fv(ev: &Eval, args: &[Expr]) -> FnResult {
    let rate = ev.number(&args[0])?;
    let n = ev.number(&args[1])?;
    let pmt = ev.number(&args[2])?;
    let pv = ev.opt_number(args.get(3), 0.0)?;
    let due = due(ev, args.get(4))?;
    num(-(pv * (growth(rate, n) + 1.0) + pmt * annuity(rate, n, due)) + 0.0)
}

pub fn nper(ev: &Eval, args: &[Expr]) -> FnResult {
    let rate = ev.number(&args[0])?;
    let pmt = ev.number(&args[1])?;
    let pv = ev.number(&args[2])?;
    let fv = ev.opt_number(args.get(3), 0.0)?;
    let due = due(ev, args.get(4))?;
    if rate == 0.0 {
        if pmt == 0.0 {
            return Err(ErrorKind::Div0);
        }
        return num(-(pv + fv) / pmt);
    }
    if rate <= -1.0 {
        return Err(ErrorKind::Num);
    }
    let forever = pmt * if due { 1.0 + rate } else { 1.0 } / rate;
    num(((forever - fv) / (forever + pv)).ln() / rate.ln_1p())
}

/// A rate above -100% where `f` is zero: Newton's method from the guess, then
/// a search for a change of sign, nearest to the guess first.
fn solve(f: &dyn Fn(f64) -> f64, guess: f64) -> FnResult {
    let mut x = guess;
    for _ in 0..50 {
        let y = f(x);
        let h = 1e-6 * (1.0 + x).min(1.0);
        let step = y * 2.0 * h / (f(x + h) - f(x - h));
        if y == 0.0 || step.abs() < 1e-12 {
            return num(x);
        }
        x -= step;
        if !x.is_finite() || x <= -1.0 {
            break;
        }
    }
    let rates: Vec<f64> = (0..=120)
        .map(|i| 10f64.powf(f64::from(i) / 10.0 - 6.0) - 1.0)
        .collect();
    let mut brackets: Vec<(f64, f64)> = rates
        .windows(2)
        .map(|w| (w[0], w[1]))
        .filter(|(a, b)| f(*a) * f(*b) <= 0.0)
        .collect();
    brackets.sort_by(|a, b| (a.0 - guess).abs().total_cmp(&(b.0 - guess).abs()));
    let (mut low, mut high) = *brackets.first().ok_or(ErrorKind::Num)?;
    let rising = f(high) > f(low);
    for _ in 0..100 {
        let middle = (low + high) / 2.0;
        if (f(middle) > 0.0) == rising {
            high = middle;
        } else {
            low = middle;
        }
    }
    num((low + high) / 2.0)
}

fn guess(ev: &Eval, e: Option<&Expr>) -> Result<f64, ErrorKind> {
    let guess = ev.opt_number(e, 0.1)?;
    if guess <= -1.0 {
        return Err(ErrorKind::Num);
    }
    Ok(guess)
}

pub fn rate(ev: &Eval, args: &[Expr]) -> FnResult {
    let n = ev.number(&args[0])?;
    let pmt = ev.number(&args[1])?;
    let pv = ev.number(&args[2])?;
    let fv = ev.opt_number(args.get(3), 0.0)?;
    let due = due(ev, args.get(4))?;
    let guess = guess(ev, args.get(5))?;
    if n <= 0.0 {
        return Err(ErrorKind::Num);
    }
    solve(
        &|r| pv * (growth(r, n) + 1.0) + pmt * annuity(r, n, due) + fv,
        guess,
    )
}

/// Value today of cash flows, the first of them `first` periods away.
fn present(flows: &[f64], rate: f64, first: i32) -> f64 {
    let mut factor = (1.0 + rate).powi(-first);
    let mut sum = 0.0;
    for v in flows {
        sum += v * factor;
        factor /= 1.0 + rate;
    }
    sum
}

pub fn npv(ev: &Eval, args: &[Expr]) -> FnResult {
    let rate = ev.number(&args[0])?;
    let flows = ev.numbers(&args[1..])?;
    if rate == -1.0 {
        return Err(ErrorKind::Div0);
    }
    num(present(&flows, rate, 1))
}

pub fn irr(ev: &Eval, args: &[Expr]) -> FnResult {
    let flows = ev.numbers(&args[..1])?;
    let guess = guess(ev, args.get(1))?;
    if !flows.iter().any(|v| *v > 0.0) || !flows.iter().any(|v| *v < 0.0) {
        return Err(ErrorKind::Num);
    }
    solve(&|r| present(&flows, r, 0), guess)
}
