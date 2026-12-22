use std::collections::HashMap;

use super::{FnResult, num};
use crate::ast::Expr;
use crate::coerce::parse_number;
use crate::eval::{Eval, From, Operand};
use crate::value::{ErrorKind, Value};

pub fn average(ev: &Eval, args: &[Expr]) -> FnResult {
    let v = ev.numbers(args)?;
    if v.is_empty() {
        return Err(ErrorKind::Div0);
    }
    num(v.iter().sum::<f64>() / v.len() as f64)
}

pub fn count(ev: &Eval, args: &[Expr]) -> FnResult {
    let mut n = 0u32;
    let date1904 = ev.date1904();
    ev.for_each(args, &mut |v, from| {
        let typed = from == From::Typed;
        let counts = match v {
            Value::Number(_) => true,
            Value::Bool(_) | Value::Blank => typed,
            Value::Text(t) => typed && parse_number(&t, date1904).is_some(),
            Value::Error(_) => false,
        };
        n += u32::from(counts);
        Ok(())
    })?;
    num(f64::from(n))
}

pub fn counta(ev: &Eval, args: &[Expr]) -> FnResult {
    let mut n = 0u32;
    ev.for_each(args, &mut |v, from| {
        n += u32::from(from != From::Cell || v != Value::Blank);
        Ok(())
    })?;
    num(f64::from(n))
}

pub fn countblank(ev: &Eval, args: &[Expr]) -> FnResult {
    let Operand::Ref(area) = ev.operand(&args[0]) else {
        return Err(ErrorKind::Value);
    };
    let mut filled = 0u64;
    ev.for_each_cell(&area, &mut |v| {
        filled += u64::from(!matches!(&v, Value::Blank) && v != Value::Text(String::new()));
        Ok(())
    })?;
    let total = u64::from(area.rows()) * u64::from(area.cols());
    num((total - filled) as f64)
}

pub fn min(ev: &Eval, args: &[Expr]) -> FnResult {
    let v = ev.numbers(args)?;
    num(v.into_iter().reduce(f64::min).unwrap_or(0.0))
}

pub fn max(ev: &Eval, args: &[Expr]) -> FnResult {
    let v = ev.numbers(args)?;
    num(v.into_iter().reduce(f64::max).unwrap_or(0.0))
}

fn sorted(ev: &Eval, args: &[Expr]) -> Result<Vec<f64>, ErrorKind> {
    let mut v = ev.numbers(args)?;
    v.sort_by(f64::total_cmp);
    Ok(v)
}

pub fn median(ev: &Eval, args: &[Expr]) -> FnResult {
    let v = sorted(ev, args)?;
    let n = v.len();
    if n == 0 {
        return Err(ErrorKind::Num);
    }
    num(if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    })
}

/// Variance of a sample, or of a whole population.
fn variance(v: &[f64], sample: bool) -> Result<f64, ErrorKind> {
    let divisor = v.len().saturating_sub(usize::from(sample));
    if divisor == 0 {
        return Err(ErrorKind::Div0);
    }
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    Ok(v.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / divisor as f64)
}

pub fn var_s(ev: &Eval, args: &[Expr]) -> FnResult {
    num(variance(&ev.numbers(args)?, true)?)
}

pub fn var_p(ev: &Eval, args: &[Expr]) -> FnResult {
    num(variance(&ev.numbers(args)?, false)?)
}

pub fn stdev_s(ev: &Eval, args: &[Expr]) -> FnResult {
    num(variance(&ev.numbers(args)?, true)?.sqrt())
}

pub fn stdev_p(ev: &Eval, args: &[Expr]) -> FnResult {
    num(variance(&ev.numbers(args)?, false)?.sqrt())
}

pub fn subtotal(ev: &Eval, args: &[Expr]) -> FnResult {
    let code = ev.number(&args[0])?.trunc();
    let visible_only = code > 100.0;
    let function = if visible_only { code - 100.0 } else { code };
    if !(1.0..=11.0).contains(&function) {
        return Err(ErrorKind::Value);
    }
    let function = function as u32;
    let mut numbers = Vec::new();
    let mut filled = 0u32;
    let mut error = None;
    for a in &args[1..] {
        let area = match ev.operand(a) {
            Operand::Ref(area) => area,
            Operand::Value(Value::Error(k)) => return Err(k),
            _ => return Err(ErrorKind::Value),
        };
        let (rows, cols) = ev.extent(&area);
        ev.charge(u64::from(rows) * u64::from(cols))?;
        for r in 0..rows {
            if visible_only && ev.src.row_hidden(area.sheet, area.first_row + r) {
                continue;
            }
            for c in 0..cols {
                let at = area.at(r, c);
                let v = ev.cell(at);
                if v == Value::Blank || (ev.state.is_subtotal)(at) {
                    continue;
                }
                filled += 1;
                match v {
                    Value::Number(n) => numbers.push(n),
                    Value::Error(k) => error = error.or(Some(k)),
                    _ => {}
                }
            }
        }
    }
    match function {
        2 => return num(numbers.len() as f64),
        3 => return num(f64::from(filled)),
        _ => {}
    }
    if let Some(k) = error {
        return Err(k);
    }
    let v = numbers;
    num(match function {
        1 if v.is_empty() => return Err(ErrorKind::Div0),
        1 => v.iter().sum::<f64>() / v.len() as f64,
        4 => v.into_iter().reduce(f64::max).unwrap_or(0.0),
        5 => v.into_iter().reduce(f64::min).unwrap_or(0.0),
        6 if v.is_empty() => 0.0,
        6 => v.iter().product(),
        7 => variance(&v, true)?.sqrt(),
        8 => variance(&v, false)?.sqrt(),
        9 => v.iter().sum(),
        10 => variance(&v, true)?,
        _ => variance(&v, false)?,
    })
}

fn kth(ev: &Eval, args: &[Expr], largest: bool) -> FnResult {
    let v = sorted(ev, &args[..1])?;
    let k = ev.number(&args[1])?;
    let k = if largest { k.ceil() } else { k.trunc() };
    if k < 1.0 || k > v.len() as f64 {
        return Err(ErrorKind::Num);
    }
    let k = k as usize;
    num(if largest { v[v.len() - k] } else { v[k - 1] })
}

pub fn large(ev: &Eval, args: &[Expr]) -> FnResult {
    kth(ev, args, true)
}

pub fn small(ev: &Eval, args: &[Expr]) -> FnResult {
    kth(ev, args, false)
}

/// How many values rank before the number and how many equal it.
fn rank(ev: &Eval, args: &[Expr]) -> Result<(usize, usize), ErrorKind> {
    let x = ev.number(&args[0])?;
    let Operand::Ref(area) = ev.operand(&args[1]) else {
        return Err(ErrorKind::NA);
    };
    let ascending = ev.opt_number(args.get(2), 0.0)? != 0.0;
    let mut values = Vec::new();
    ev.for_each_cell(&area, &mut |v| {
        match v {
            Value::Number(n) => values.push(n),
            Value::Error(k) => return Err(k),
            _ => {}
        }
        Ok(())
    })?;
    let ties = values.iter().filter(|&&v| v == x).count();
    if ties == 0 {
        return Err(ErrorKind::NA);
    }
    let ahead = values
        .iter()
        .filter(|&&v| if ascending { v < x } else { v > x })
        .count();
    Ok((ahead, ties))
}

pub fn rank_eq(ev: &Eval, args: &[Expr]) -> FnResult {
    num(rank(ev, args)?.0 as f64 + 1.0)
}

pub fn rank_avg(ev: &Eval, args: &[Expr]) -> FnResult {
    let (ahead, ties) = rank(ev, args)?;
    num(ahead as f64 + (ties as f64 + 1.0) / 2.0)
}

/// The most frequent number, the first of them on a tie.
pub fn mode(ev: &Eval, args: &[Expr]) -> FnResult {
    let mut values = Vec::new();
    ev.for_each(args, &mut |v, _| {
        match v {
            // Adding zero turns -0 into 0.
            Value::Number(n) => values.push(n + 0.0),
            Value::Error(k) => return Err(k),
            _ => {}
        }
        Ok(())
    })?;
    let mut counts: HashMap<u64, usize> = HashMap::new();
    for v in &values {
        *counts.entry(v.to_bits()).or_default() += 1;
    }
    let most = counts.values().copied().max().unwrap_or(0);
    let first = values.iter().find(|v| counts[&v.to_bits()] == most);
    match first {
        Some(v) if most > 1 => num(*v),
        _ => Err(ErrorKind::NA),
    }
}

/// The value at a zero-based position between sorted values.
fn between(v: &[f64], position: f64) -> FnResult {
    if v.is_empty() || !(0.0..=v.len() as f64 - 1.0).contains(&position) {
        return Err(ErrorKind::Num);
    }
    let i = position.floor() as usize;
    let next = v.get(i + 1).copied().unwrap_or(v[i]);
    num(v[i] + (position - i as f64) * (next - v[i]))
}

fn percentile(ev: &Eval, args: &[Expr], k: f64, inclusive: bool) -> FnResult {
    let v = sorted(ev, &args[..1])?;
    let n = v.len() as f64;
    if inclusive {
        between(&v, k * (n - 1.0))
    } else {
        between(&v, k * (n + 1.0) - 1.0)
    }
}

pub fn percentile_inc(ev: &Eval, args: &[Expr]) -> FnResult {
    percentile(ev, args, ev.number(&args[1])?, true)
}

pub fn percentile_exc(ev: &Eval, args: &[Expr]) -> FnResult {
    percentile(ev, args, ev.number(&args[1])?, false)
}

pub fn quartile_inc(ev: &Eval, args: &[Expr]) -> FnResult {
    percentile(ev, args, ev.number(&args[1])?.trunc() / 4.0, true)
}

pub fn quartile_exc(ev: &Eval, args: &[Expr]) -> FnResult {
    percentile(ev, args, ev.number(&args[1])?.trunc() / 4.0, false)
}
