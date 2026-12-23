//! Statistics over pairs of numbers, FREQUENCY, and matrices.

use super::{FnResult, num};
use crate::array::{Array, MAX_ARRAY, View, common_size, for_each_position};
use crate::ast::Expr;
use crate::eval::{Eval, From};
use crate::value::{ErrorKind, Value};

/// Largest matrix MDETERM and MINVERSE take, in rows and columns.
const MAX_ORDER: usize = 500;

/// Calls `f` with every pair of numbers at the same place in two ranges of
/// the same size; pairs with anything else are left out.
pub(super) fn for_each_pair(
    ev: &Eval,
    a: &Expr,
    b: &Expr,
    f: &mut dyn FnMut(f64, f64, f64),
) -> Result<(), ErrorKind> {
    let v = [View::new(ev, a)?, View::new(ev, b)?];
    let count = |v: &View| u64::from(v.rows()) * u64::from(v.cols());
    if count(&v[0]) != count(&v[1]) {
        return Err(ErrorKind::NA);
    }
    let mut take = |x: Value, y: Value, times: u64| match (x, y) {
        (Value::Error(k), _) | (_, Value::Error(k)) => Err(k),
        (Value::Number(x), Value::Number(y)) => {
            f(x, y, times as f64);
            Ok(())
        }
        // One value each has to be a pair.
        _ if count(&v[0]) == 1 => Err(ErrorKind::Value),
        _ => Ok(()),
    };
    if v[0].size() == v[1].size() {
        let (size, distinct) = common_size(&v);
        return for_each_position(ev, size, distinct, &mut |r, c, times| {
            take(v[0].get(ev, r, c), v[1].get(ev, r, c), times)
        });
    }
    // A row and a column, or other shapes: in reading order.
    let (rows, cols) = v[0].size();
    let width = v[1].cols();
    ev.charge(count(&v[0]))?;
    for i in 0..rows * cols {
        let x = v[0].get(ev, i / cols, i % cols);
        take(x, v[1].get(ev, i / width, i % width), 1)?;
    }
    Ok(())
}

/// Sums around the means of pairs of numbers.
#[derive(Default)]
struct Pairs {
    n: f64,
    mean_x: f64,
    mean_y: f64,
    xx: f64,
    yy: f64,
    xy: f64,
}

impl Pairs {
    fn new(ev: &Eval, x: &Expr, y: &Expr) -> Result<Self, ErrorKind> {
        let (mut n, mut sum_x, mut sum_y) = (0.0, 0.0, 0.0);
        for_each_pair(ev, x, y, &mut |x, y, times| {
            n += times;
            sum_x += x * times;
            sum_y += y * times;
        })?;
        if n == 0.0 {
            return Err(ErrorKind::Div0);
        }
        let mut p = Pairs {
            n,
            mean_x: sum_x / n,
            mean_y: sum_y / n,
            ..Pairs::default()
        };
        for_each_pair(ev, x, y, &mut |x, y, times| {
            let (dx, dy) = (x - p.mean_x, y - p.mean_y);
            p.xx += dx * dx * times;
            p.yy += dy * dy * times;
            p.xy += dx * dy * times;
        })?;
        Ok(p)
    }

    fn correlation(&self) -> Result<f64, ErrorKind> {
        if self.xx == 0.0 || self.yy == 0.0 {
            return Err(ErrorKind::Div0);
        }
        Ok(self.xy / (self.xx.sqrt() * self.yy.sqrt()))
    }

    fn slope(&self) -> Result<f64, ErrorKind> {
        if self.xx == 0.0 {
            return Err(ErrorKind::Div0);
        }
        Ok(self.xy / self.xx)
    }
}

pub fn correl(ev: &Eval, args: &[Expr]) -> FnResult {
    num(Pairs::new(ev, &args[0], &args[1])?.correlation()?)
}

pub fn rsq(ev: &Eval, args: &[Expr]) -> FnResult {
    let r = Pairs::new(ev, &args[0], &args[1])?.correlation()?;
    num(r * r)
}

pub fn covariance_p(ev: &Eval, args: &[Expr]) -> FnResult {
    let p = Pairs::new(ev, &args[0], &args[1])?;
    num(p.xy / p.n)
}

pub fn covariance_s(ev: &Eval, args: &[Expr]) -> FnResult {
    let p = Pairs::new(ev, &args[0], &args[1])?;
    if p.n < 2.0 {
        return Err(ErrorKind::Div0);
    }
    num(p.xy / (p.n - 1.0))
}

// The functions of a line are given the y values first.

pub fn slope(ev: &Eval, args: &[Expr]) -> FnResult {
    num(Pairs::new(ev, &args[1], &args[0])?.slope()?)
}

pub fn intercept(ev: &Eval, args: &[Expr]) -> FnResult {
    let p = Pairs::new(ev, &args[1], &args[0])?;
    num(p.mean_y - p.slope()? * p.mean_x)
}

pub fn forecast(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.number(&args[0])?;
    let p = Pairs::new(ev, &args[2], &args[1])?;
    num(p.mean_y + p.slope()? * (x - p.mean_x))
}

pub fn steyx(ev: &Eval, args: &[Expr]) -> FnResult {
    let p = Pairs::new(ev, &args[1], &args[0])?;
    if p.n < 3.0 {
        return Err(ErrorKind::Div0);
    }
    let left = p.yy - p.xy * p.slope()?;
    num((left.max(0.0) / (p.n - 2.0)).sqrt())
}

fn sum_pairs(ev: &Eval, args: &[Expr], f: fn(f64, f64) -> f64) -> FnResult {
    let mut sum = 0.0;
    for_each_pair(ev, &args[0], &args[1], &mut |x, y, times| {
        sum += f(x, y) * times;
    })?;
    num(sum)
}

pub fn sumxmy2(ev: &Eval, args: &[Expr]) -> FnResult {
    sum_pairs(ev, args, |x, y| (x - y) * (x - y))
}

pub fn sumx2my2(ev: &Eval, args: &[Expr]) -> FnResult {
    sum_pairs(ev, args, |x, y| x * x - y * y)
}

pub fn sumx2py2(ev: &Eval, args: &[Expr]) -> FnResult {
    sum_pairs(ev, args, |x, y| x * x + y * y)
}

/// The numbers of one argument; text and booleans are left out.
fn plain_numbers(ev: &Eval, e: &Expr) -> Result<Vec<f64>, ErrorKind> {
    let mut out = Vec::new();
    ev.for_each(std::slice::from_ref(e), &mut |v, from| {
        match v {
            Value::Number(n) => out.push(n),
            Value::Error(k) => return Err(k),
            Value::Text(_) if from == From::Typed => return Err(ErrorKind::Value),
            _ => {}
        }
        Ok(())
    })?;
    Ok(out)
}

/// How many numbers lie up to each limit and past the one before, and past
/// the last one.
pub fn frequency(ev: &Eval, args: &[Expr]) -> FnResult {
    let data = plain_numbers(ev, &args[0])?;
    let mut limits = plain_numbers(ev, &args[1])?;
    if limits.is_empty() {
        limits.push(0.0);
    }
    let mut order: Vec<usize> = (0..limits.len()).collect();
    order.sort_by(|a, b| limits[*a].total_cmp(&limits[*b]));
    // The last count is for numbers past every limit.
    let mut counts = vec![0u32; limits.len() + 1];
    for x in data {
        let i = order.partition_point(|i| limits[*i] < x);
        counts[order.get(i).copied().unwrap_or(limits.len())] += 1;
    }
    let array = Array::full(ev, (counts.len() as u32, 1), &mut |r, _| {
        Ok(Value::Number(f64::from(counts[r as usize])))
    })?;
    Ok(array.operand())
}

/// A matrix as rows of numbers; anything else in it is an error.
fn matrix(ev: &Eval, e: &Expr) -> Result<Vec<Vec<f64>>, ErrorKind> {
    let v = View::new(ev, e)?;
    let (rows, cols) = v.size();
    let count = u64::from(rows) * u64::from(cols);
    if count > MAX_ARRAY {
        return Err(ErrorKind::Num);
    }
    ev.charge(count)?;
    let cell = |r, c| match v.get(ev, r, c) {
        Value::Number(n) => Ok(n),
        Value::Error(k) => Err(k),
        _ => Err(ErrorKind::Value),
    };
    (0..rows)
        .map(|r| (0..cols).map(|c| cell(r, c)).collect())
        .collect()
}

fn from_matrix(ev: &Eval, m: &[Vec<f64>]) -> FnResult {
    let size = (m.len() as u32, m[0].len() as u32);
    let array = Array::full(ev, size, &mut |r, c| {
        Ok(crate::eval::number_value(m[r as usize][c as usize]))
    })?;
    Ok(array.operand())
}

pub fn mmult(ev: &Eval, args: &[Expr]) -> FnResult {
    let (a, b) = (matrix(ev, &args[0])?, matrix(ev, &args[1])?);
    if a[0].len() != b.len() {
        return Err(ErrorKind::Value);
    }
    let cols = b[0].len();
    ev.charge((a.len() * b.len() * cols) as u64)?;
    let product: Vec<Vec<f64>> = a
        .iter()
        .map(|row| {
            let mut sums = vec![0.0; cols];
            for (x, other) in row.iter().zip(&b) {
                sums.iter_mut().zip(other).for_each(|(s, y)| *s += x * y);
            }
            sums
        })
        .collect();
    from_matrix(ev, &product)
}

/// Eliminates below and above the diagonal of a square matrix, doing the
/// same to `other`. Returns the determinant, 0 if there is no inverse.
fn eliminate(m: &mut [Vec<f64>], other: &mut [Vec<f64>]) -> f64 {
    let n = m.len();
    let mut determinant = 1.0;
    for i in 0..n {
        let size = |r: &usize| m[*r][i].abs();
        let best = (i..n).max_by(|a, b| size(a).total_cmp(&size(b)));
        let pivot = best.unwrap_or(i);
        let p = m[pivot][i];
        if p == 0.0 {
            return 0.0;
        }
        if pivot != i {
            m.swap(pivot, i);
            other.swap(pivot, i);
            determinant = -determinant;
        }
        determinant *= p;
        let (row, own) = (m[i].clone(), other[i].clone());
        for r in 0..n {
            if r == i {
                continue;
            }
            let factor = m[r][i] / p;
            if factor != 0.0 {
                m[r].iter_mut()
                    .zip(&row)
                    .for_each(|(x, y)| *x -= factor * y);
                let changed = other[r].iter_mut().zip(&own);
                changed.for_each(|(x, y)| *x -= factor * y);
            }
        }
    }
    for i in 0..n {
        let p = m[i][i];
        other[i].iter_mut().for_each(|x| *x /= p);
    }
    determinant
}

fn square(ev: &Eval, e: &Expr) -> Result<Vec<Vec<f64>>, ErrorKind> {
    let m = matrix(ev, e)?;
    if m.len() != m[0].len() || m.len() > MAX_ORDER {
        return Err(ErrorKind::Value);
    }
    ev.charge((m.len() * m.len() * m.len()) as u64)?;
    Ok(m)
}

pub fn mdeterm(ev: &Eval, args: &[Expr]) -> FnResult {
    let mut m = square(ev, &args[0])?;
    let mut nothing = vec![Vec::new(); m.len()];
    num(eliminate(&mut m, &mut nothing))
}

pub fn minverse(ev: &Eval, args: &[Expr]) -> FnResult {
    let mut m = square(ev, &args[0])?;
    let n = m.len();
    let unit = |r: usize| (0..n).map(|c| f64::from(u8::from(r == c))).collect();
    let mut inverse: Vec<Vec<f64>> = (0..n).map(unit).collect();
    if eliminate(&mut m, &mut inverse) == 0.0 {
        return Err(ErrorKind::Num);
    }
    from_matrix(ev, &inverse)
}
