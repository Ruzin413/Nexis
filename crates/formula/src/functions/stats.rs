use super::{FnResult, num};
use crate::ast::Expr;
use crate::coerce::parse_number;
use crate::eval::{Eval, Operand};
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
    ev.for_each(args, &mut |v, in_ref| {
        let counts = match v {
            Value::Number(_) => true,
            Value::Bool(_) | Value::Blank => !in_ref,
            Value::Text(t) => !in_ref && parse_number(&t, date1904).is_some(),
            Value::Error(_) => false,
        };
        n += u32::from(counts);
        Ok(())
    })?;
    num(f64::from(n))
}

pub fn counta(ev: &Eval, args: &[Expr]) -> FnResult {
    let mut n = 0u32;
    ev.for_each(args, &mut |v, in_ref| {
        n += u32::from(!(in_ref && v == Value::Blank));
        Ok(())
    })?;
    num(f64::from(n))
}

pub fn countblank(ev: &Eval, args: &[Expr]) -> FnResult {
    let Operand::Ref(area) = ev.eval(&args[0]) else {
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

fn sample_variance(ev: &Eval, args: &[Expr]) -> Result<f64, ErrorKind> {
    let v = ev.numbers(args)?;
    if v.len() < 2 {
        return Err(ErrorKind::Div0);
    }
    let n = v.len() as f64;
    let mean = v.iter().sum::<f64>() / n;
    Ok(v.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / (n - 1.0))
}

pub fn var_s(ev: &Eval, args: &[Expr]) -> FnResult {
    num(sample_variance(ev, args)?)
}

pub fn stdev_s(ev: &Eval, args: &[Expr]) -> FnResult {
    num(sample_variance(ev, args)?.sqrt())
}

fn kth(ev: &Eval, args: &[Expr], largest: bool) -> FnResult {
    let v = sorted(ev, &args[..1])?;
    let k = ev.number(&args[1])?.ceil();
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

pub fn rank_eq(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.number(&args[0])?;
    let Operand::Ref(area) = ev.eval(&args[1]) else {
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
    if !values.contains(&x) {
        return Err(ErrorKind::NA);
    }
    let ahead = values
        .iter()
        .filter(|&&v| if ascending { v < x } else { v > x })
        .count();
    num(ahead as f64 + 1.0)
}
