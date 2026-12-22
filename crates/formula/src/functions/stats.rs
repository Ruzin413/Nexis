use std::collections::HashMap;

use super::math::{Rounding, round_decimal};
use super::{FnResult, num};
use crate::array::{View, combine};
use crate::ast::Expr;
use crate::coerce::{parse_number, to_number};
use crate::eval::{Eval, From, Operand};
use crate::value::{Area, ErrorKind, Value};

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
    middle(&sorted(ev, args)?)
}

fn middle(v: &[f64]) -> FnResult {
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
pub(super) fn variance(v: &[f64], sample: bool) -> Result<f64, ErrorKind> {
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

/// What SUBTOTAL and AGGREGATE leave out.
struct Skip {
    /// Rows hidden in any way; otherwise those a filter hides, if `filtered`.
    hidden: bool,
    filtered: bool,
    /// Cells that are subtotals themselves.
    nested: bool,
    errors: bool,
}

/// The values one or more ranges hold.
#[derive(Default)]
struct Gathered {
    numbers: Vec<f64>,
    filled: u32,
    error: Option<ErrorKind>,
}

impl Gathered {
    fn add(&mut self, v: Value, skip: &Skip) {
        match v {
            Value::Blank => return,
            Value::Error(_) if skip.errors => return,
            Value::Error(k) => self.error = self.error.or(Some(k)),
            Value::Number(n) => self.numbers.push(n),
            _ => {}
        }
        self.filled += 1;
    }

    fn add_area(&mut self, ev: &Eval, area: &Area, skip: &Skip) -> Result<(), ErrorKind> {
        let (rows, cols) = ev.extent(area);
        ev.charge(u64::from(rows) * u64::from(cols))?;
        for r in 0..rows {
            let row = area.first_row + r;
            if skip.hidden && ev.src.row_hidden(area.sheet, row)
                || (skip.hidden || skip.filtered) && ev.src.row_filtered(area.sheet, row)
            {
                continue;
            }
            for c in 0..cols {
                let at = area.at(r, c);
                let v = ev.cell(at);
                if v != Value::Blank && !(skip.nested && ev.state.formulas.is_subtotal(at)) {
                    self.add(v, skip);
                }
            }
        }
        Ok(())
    }
}

fn range(ev: &Eval, e: &Expr) -> Result<Area, ErrorKind> {
    match ev.operand(e) {
        Operand::Ref(area) => Ok(area),
        Operand::Value(Value::Error(k)) => Err(k),
        _ => Err(ErrorKind::Value),
    }
}

/// The function SUBTOTAL and AGGREGATE give the numbers 1 to 11.
fn summary(function: u32, all: Gathered) -> FnResult {
    let v = all.numbers;
    match function {
        2 => return num(v.len() as f64),
        3 => return num(f64::from(all.filled)),
        _ => {}
    }
    if let Some(k) = all.error {
        return Err(k);
    }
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

pub fn subtotal(ev: &Eval, args: &[Expr]) -> FnResult {
    let code = ev.number(&args[0])?.trunc();
    let hidden = code > 100.0;
    let function = if hidden { code - 100.0 } else { code };
    if !(1.0..=11.0).contains(&function) {
        return Err(ErrorKind::Value);
    }
    let skip = Skip {
        hidden,
        filtered: true,
        nested: true,
        errors: false,
    };
    let mut all = Gathered::default();
    for a in &args[1..] {
        all.add_area(ev, &range(ev, a)?, &skip)?;
    }
    summary(function as u32, all)
}

pub fn aggregate(ev: &Eval, args: &[Expr]) -> FnResult {
    let function = ev.number(&args[0])?.trunc();
    let option = ev.opt_number(args.get(1), 0.0)?.trunc();
    if !(1.0..=19.0).contains(&function) || !(0.0..=7.0).contains(&option) {
        return Err(ErrorKind::Value);
    }
    let (function, option) = (function as u32, option as u32);
    let skip = Skip {
        hidden: option % 2 == 1,
        filtered: false,
        nested: option < 4,
        errors: matches!(option, 2 | 3 | 6 | 7),
    };
    let mut all = Gathered::default();
    if function < 14 {
        for a in &args[2..] {
            all.add_area(ev, &range(ev, a)?, &skip)?;
        }
        if function < 12 {
            return summary(function, all);
        }
        if let Some(k) = all.error {
            return Err(k);
        }
        return if function == 12 {
            all.numbers.sort_by(f64::total_cmp);
            middle(&all.numbers)
        } else {
            most_frequent(&all.numbers)
        };
    }
    // These take an array and a number, and nothing more.
    let [_, _, data, k] = args else {
        return Err(ErrorKind::Value);
    };
    match ev.operand(data) {
        Operand::Ref(area) => all.add_area(ev, &area, &skip)?,
        Operand::Value(Value::Error(k)) => return Err(k),
        _ => ev.for_each(std::slice::from_ref(data), &mut |v, _| {
            all.add(v, &skip);
            Ok(())
        })?,
    }
    if let Some(k) = all.error {
        return Err(k);
    }
    all.numbers.sort_by(f64::total_cmp);
    let v = &all.numbers;
    let pick = |k: Value| {
        let k = match to_number(&k, ev.date1904()) {
            Ok(k) => k,
            Err(k) => return Value::Error(k),
        };
        let picked = match function {
            14 => kth_of(v, k, true),
            15 => kth_of(v, k, false),
            16 => percentile_of(v, k, true),
            17 => percentile_of(v, k.trunc() / 4.0, true),
            18 => percentile_of(v, k, false),
            _ => percentile_of(v, k.trunc() / 4.0, false),
        };
        picked.map_or_else(Value::Error, |op| ev.deref(op))
    };
    let k = if ev.array { ev.operand(k) } else { ev.eval(k) };
    if !(ev.array && k.is_many()) {
        return Ok(Operand::Value(pick(ev.deref(k))));
    }
    let k = [View::of(ev, k)];
    let array = combine(ev, &k, &mut |r, c| Ok(pick(k[0].get(ev, r, c))))?;
    Ok(array.operand())
}

fn kth(ev: &Eval, args: &[Expr], largest: bool) -> FnResult {
    let v = sorted(ev, &args[..1])?;
    kth_of(&v, ev.number(&args[1])?, largest)
}

/// The kth of sorted numbers, from the end if `largest`.
fn kth_of(v: &[f64], k: f64, largest: bool) -> FnResult {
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
    most_frequent(&values)
}

fn most_frequent(values: &[f64]) -> FnResult {
    let mut counts: HashMap<u64, usize> = HashMap::new();
    for v in values {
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
    percentile_of(&sorted(ev, &args[..1])?, k, inclusive)
}

fn percentile_of(v: &[f64], k: f64, inclusive: bool) -> FnResult {
    let n = v.len() as f64;
    if inclusive {
        between(v, k * (n - 1.0))
    } else {
        between(v, k * (n + 1.0) - 1.0)
    }
}

/// The rank of a value as a part of all, cut after some digits.
fn percent_rank(ev: &Eval, args: &[Expr], inclusive: bool) -> FnResult {
    let v = sorted(ev, &args[..1])?;
    let x = ev.number(&args[1])?;
    let digits = ev.opt_number(args.get(2), 3.0)?.trunc();
    let (Some(first), Some(last)) = (v.first(), v.last()) else {
        return Err(ErrorKind::Num);
    };
    if !(1.0..=15.0).contains(&digits) {
        return Err(ErrorKind::Num);
    }
    if x < *first || x > *last {
        return Err(ErrorKind::NA);
    }
    let i = v.partition_point(|a| *a < x);
    let at = if v[i] == x {
        i as f64
    } else {
        (i - 1) as f64 + (x - v[i - 1]) / (v[i] - v[i - 1])
    };
    let n = v.len() as f64;
    let part = match (inclusive, v.len()) {
        (true, 1) => 1.0,
        (true, _) => at / (n - 1.0),
        (false, _) => (at + 1.0) / (n + 1.0),
    };
    num(round_decimal(part, digits as i32, Rounding::Toward))
}

pub fn percentrank_inc(ev: &Eval, args: &[Expr]) -> FnResult {
    percent_rank(ev, args, true)
}

pub fn percentrank_exc(ev: &Eval, args: &[Expr]) -> FnResult {
    percent_rank(ev, args, false)
}

/// The mean without the part of the numbers at both ends.
pub fn trimmean(ev: &Eval, args: &[Expr]) -> FnResult {
    let v = sorted(ev, &args[..1])?;
    let part = ev.number(&args[1])?;
    if v.is_empty() || !(0.0..1.0).contains(&part) {
        return Err(ErrorKind::Num);
    }
    let cut = (v.len() as f64 * part / 2.0) as usize;
    let kept = &v[cut..v.len() - cut];
    num(kept.iter().sum::<f64>() / kept.len() as f64)
}

/// Numbers for AVERAGEA and its like: in cells, text is 0 and TRUE is 1. In
/// arrays TRUE is left out, and text as well unless `text_counts`.
fn all_values(ev: &Eval, args: &[Expr], text_counts: bool) -> Result<Vec<f64>, ErrorKind> {
    let mut out = Vec::new();
    ev.for_each(args, &mut |v, from| {
        match (v, from) {
            (Value::Error(k), _) => return Err(k),
            (Value::Number(n), _) => out.push(n),
            (v, From::Typed) => out.push(to_number(&v, ev.date1904())?),
            (Value::Text(_), From::Cell) => out.push(0.0),
            (Value::Text(_), From::Array) if text_counts => out.push(0.0),
            (Value::Bool(b), From::Cell) => out.push(f64::from(u8::from(b))),
            _ => {}
        }
        Ok(())
    })?;
    Ok(out)
}

pub fn averagea(ev: &Eval, args: &[Expr]) -> FnResult {
    let v = all_values(ev, args, true)?;
    if v.is_empty() {
        return Err(ErrorKind::Div0);
    }
    num(v.iter().sum::<f64>() / v.len() as f64)
}

pub fn maxa(ev: &Eval, args: &[Expr]) -> FnResult {
    let v = all_values(ev, args, false)?;
    num(v.into_iter().reduce(f64::max).unwrap_or(0.0))
}

pub fn mina(ev: &Eval, args: &[Expr]) -> FnResult {
    let v = all_values(ev, args, false)?;
    num(v.into_iter().reduce(f64::min).unwrap_or(0.0))
}

pub fn vara(ev: &Eval, args: &[Expr]) -> FnResult {
    num(variance(&all_values(ev, args, true)?, true)?)
}

pub fn stdeva(ev: &Eval, args: &[Expr]) -> FnResult {
    num(variance(&all_values(ev, args, true)?, true)?.sqrt())
}

pub fn varpa(ev: &Eval, args: &[Expr]) -> FnResult {
    num(variance(&all_values(ev, args, true)?, false)?)
}

pub fn stdevpa(ev: &Eval, args: &[Expr]) -> FnResult {
    num(variance(&all_values(ev, args, true)?, false)?.sqrt())
}

/// A mean of numbers that all have to be above 0.
fn mean_of_positive(
    ev: &Eval,
    args: &[Expr],
    to: fn(f64) -> f64,
    back: fn(f64) -> f64,
) -> FnResult {
    let v = ev.numbers(args)?;
    if v.is_empty() || v.iter().any(|x| *x <= 0.0) {
        return Err(ErrorKind::Num);
    }
    num(back(v.iter().map(|x| to(*x)).sum::<f64>() / v.len() as f64))
}

pub fn geomean(ev: &Eval, args: &[Expr]) -> FnResult {
    mean_of_positive(ev, args, f64::ln, f64::exp)
}

pub fn harmean(ev: &Eval, args: &[Expr]) -> FnResult {
    mean_of_positive(ev, args, f64::recip, f64::recip)
}

/// Distances from the mean, put through `f` and added up.
fn distances(ev: &Eval, args: &[Expr], f: fn(f64) -> f64) -> Result<(f64, f64), ErrorKind> {
    let v = ev.numbers(args)?;
    if v.is_empty() {
        return Err(ErrorKind::Num);
    }
    let n = v.len() as f64;
    let mean = v.iter().sum::<f64>() / n;
    Ok((v.iter().map(|x| f(x - mean)).sum(), n))
}

pub fn avedev(ev: &Eval, args: &[Expr]) -> FnResult {
    let (sum, n) = distances(ev, args, f64::abs)?;
    num(sum / n)
}

pub fn devsq(ev: &Eval, args: &[Expr]) -> FnResult {
    num(distances(ev, args, |d| d * d)?.0)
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
