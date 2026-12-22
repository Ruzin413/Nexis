//! Loans and cash flows. Money paid out is negative.

use super::{FnResult, num};
use crate::ast::Expr;
use crate::eval::Eval;
use crate::value::{ErrorKind, Value};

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

/// What is owed before a period, paid down as agreed; money owed is negative
/// here. `period` counts from 1.
struct Loan {
    rate: f64,
    period: f64,
    pmt: f64,
    pv: f64,
    due: bool,
}

impl Loan {
    fn new(ev: &Eval, args: &[Expr]) -> Result<Self, ErrorKind> {
        let rate = ev.number(&args[0])?;
        let period = ev.number(&args[1])?;
        let periods = ev.number(&args[2])?;
        let pv = ev.number(&args[3])?;
        let fv = ev.opt_number(args.get(4), 0.0)?;
        let due = due(ev, args.get(5))?;
        if period < 1.0 || period >= periods + 1.0 || rate <= -1.0 {
            return Err(ErrorKind::Num);
        }
        let pmt = -(pv * (growth(rate, periods) + 1.0) + fv) / annuity(rate, periods, due);
        Ok(Loan {
            rate,
            period,
            pmt,
            pv,
            due,
        })
    }

    fn interest(&self) -> f64 {
        if self.due && self.period == 1.0 {
            return 0.0;
        }
        let before = self.period - 1.0;
        let grown = self.pv * (growth(self.rate, before) + 1.0);
        let owed = -(grown + self.pmt * annuity(self.rate, before, self.due));
        // Paid at the start of a period, it is one period's growth less.
        owed * self.rate / if self.due { 1.0 + self.rate } else { 1.0 }
    }

    /// Owed after the payment of a period.
    fn left(&self, period: f64) -> f64 {
        let grown = if !self.due {
            period
        } else {
            (period - 1.0).max(0.0)
        };
        self.pv * (growth(self.rate, grown) + 1.0) + self.pmt * annuity(self.rate, period, false)
    }
}

pub fn ipmt(ev: &Eval, args: &[Expr]) -> FnResult {
    num(Loan::new(ev, args)?.interest() + 0.0)
}

pub fn ppmt(ev: &Eval, args: &[Expr]) -> FnResult {
    let loan = Loan::new(ev, args)?;
    num(loan.pmt - loan.interest())
}

/// Interest and principal paid from one period to another.
fn cumulative(ev: &Eval, args: &[Expr]) -> Result<(f64, f64), ErrorKind> {
    let rate = ev.number(&args[0])?;
    let periods = ev.number(&args[1])?.trunc();
    let pv = ev.number(&args[2])?;
    let first = ev.number(&args[3])?.trunc();
    let last = ev.number(&args[4])?.trunc();
    let due = match ev.number(&args[5])?.trunc() {
        0.0 => false,
        1.0 => true,
        _ => return Err(ErrorKind::Num),
    };
    if rate <= 0.0 || periods < 1.0 || pv <= 0.0 || first < 1.0 || last < first || last > periods {
        return Err(ErrorKind::Num);
    }
    let loan = Loan {
        rate,
        period: first,
        pmt: -pv * (growth(rate, periods) + 1.0) / annuity(rate, periods, due),
        pv,
        due,
    };
    let principal = loan.left(last) - loan.left(first - 1.0);
    Ok((loan.pmt * (last - first + 1.0) - principal, principal))
}

pub fn cumipmt(ev: &Eval, args: &[Expr]) -> FnResult {
    let interest = cumulative(ev, args)?.0;
    // What rounding leaves of no interest at all.
    num(if interest.abs() < 1e-9 { 0.0 } else { interest })
}

pub fn cumprinc(ev: &Eval, args: &[Expr]) -> FnResult {
    num(cumulative(ev, args)?.1)
}

fn effective(ev: &Eval, args: &[Expr], f: fn(f64, f64) -> f64) -> FnResult {
    let rate = ev.number(&args[0])?;
    let periods = ev.number(&args[1])?.trunc();
    if rate <= 0.0 || periods < 1.0 {
        return Err(ErrorKind::Num);
    }
    num(f(rate, periods))
}

pub fn effect(ev: &Eval, args: &[Expr]) -> FnResult {
    effective(ev, args, |rate, n| growth(rate / n, n))
}

pub fn nominal(ev: &Eval, args: &[Expr]) -> FnResult {
    effective(ev, args, |rate, n| growth(rate, 1.0 / n) * n)
}

pub fn sln(ev: &Eval, args: &[Expr]) -> FnResult {
    let cost = ev.number(&args[0])?;
    let salvage = ev.number(&args[1])?;
    let life = ev.number(&args[2])?;
    if life == 0.0 {
        return Err(ErrorKind::Div0);
    }
    num((cost - salvage) / life)
}

pub fn syd(ev: &Eval, args: &[Expr]) -> FnResult {
    let cost = ev.number(&args[0])?;
    let salvage = ev.number(&args[1])?;
    let life = ev.number(&args[2])?;
    let period = ev.number(&args[3])?;
    if life <= 0.0 || period < 1.0 || period > life {
        return Err(ErrorKind::Num);
    }
    num((cost - salvage) * (life - period + 1.0) * 2.0 / (life * (life + 1.0)))
}

/// Depreciation by a fixed rate that is rounded to three places.
pub fn db(ev: &Eval, args: &[Expr]) -> FnResult {
    let cost = ev.number(&args[0])?;
    let salvage = ev.number(&args[1])?;
    let life = ev.number(&args[2])?.trunc();
    let period = ev.number(&args[3])?.trunc();
    let months = ev.opt_number(args.get(4), 12.0)?.trunc();
    let last = if months < 12.0 { life + 1.0 } else { life };
    if cost < 0.0
        || salvage < 0.0
        || life <= 0.0
        || !(1.0..=last).contains(&period)
        || !(1.0..=12.0).contains(&months)
    {
        return Err(ErrorKind::Num);
    }
    if cost == 0.0 {
        return num(0.0);
    }
    let rate = 1.0 - (salvage / cost).powf(1.0 / life);
    let rate = (rate * 1000.0).round() / 1000.0;
    let first = cost * rate * months / 12.0;
    if period == 1.0 {
        return num(first);
    }
    // Each period takes its share of what the ones before left.
    let left = (cost - first) * (1.0 - rate).powf(period - 2.0);
    num(if period == life + 1.0 {
        left * rate * (12.0 - months) / 12.0
    } else {
        left * rate
    })
}

pub fn ddb(ev: &Eval, args: &[Expr]) -> FnResult {
    let cost = ev.number(&args[0])?;
    let salvage = ev.number(&args[1])?;
    let life = ev.number(&args[2])?;
    let period = ev.number(&args[3])?;
    let factor = ev.opt_number(args.get(4), 2.0)?;
    if cost < 0.0
        || salvage < 0.0
        || life <= 0.0
        || !(1.0..=life).contains(&period)
        || factor <= 0.0
    {
        return Err(ErrorKind::Num);
    }
    let rate = (factor / life).min(1.0);
    let left = cost * (1.0 - rate).powf(period - 1.0);
    num((left * rate).min(left - salvage).max(0.0))
}

/// Amounts with their dates in days after the first one.
fn dated(ev: &Eval, amounts: &Expr, dates: &Expr) -> Result<Vec<(f64, f64)>, ErrorKind> {
    let list = |e: &Expr| {
        let mut out = Vec::new();
        ev.for_each(std::slice::from_ref(e), &mut |v, _| match v {
            Value::Number(n) => {
                out.push(n);
                Ok(())
            }
            Value::Error(k) => Err(k),
            _ => Err(ErrorKind::Value),
        })?;
        Ok::<_, ErrorKind>(out)
    };
    let amounts = list(amounts)?;
    let dates: Vec<f64> = list(dates)?.into_iter().map(f64::trunc).collect();
    let first = *dates.first().ok_or(ErrorKind::Num)?;
    if amounts.len() != dates.len() || first < 0.0 || dates.iter().any(|d| *d < first) {
        return Err(ErrorKind::Num);
    }
    let days = dates.into_iter().map(|d| d - first);
    Ok(amounts.into_iter().zip(days).collect())
}

fn dated_present(flows: &[(f64, f64)], rate: f64) -> f64 {
    let flow = |(v, days): &(f64, f64)| v / (1.0 + rate).powf(days / 365.0);
    flows.iter().map(flow).sum()
}

pub fn xnpv(ev: &Eval, args: &[Expr]) -> FnResult {
    let rate = ev.number(&args[0])?;
    let flows = dated(ev, &args[1], &args[2])?;
    if rate <= 0.0 {
        return Err(ErrorKind::Num);
    }
    num(dated_present(&flows, rate))
}

pub fn xirr(ev: &Eval, args: &[Expr]) -> FnResult {
    let flows = dated(ev, &args[0], &args[1])?;
    let guess = guess(ev, args.get(2))?;
    if !flows.iter().any(|f| f.0 > 0.0) || !flows.iter().any(|f| f.0 < 0.0) {
        return Err(ErrorKind::Num);
    }
    solve(&|r| dated_present(&flows, r), guess)
}
