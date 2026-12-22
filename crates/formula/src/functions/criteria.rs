//! SUMIF, COUNTIF, AVERAGEIF, SUMIFS, COUNTIFS, AVERAGEIFS, MAXIFS and MINIFS.

use std::cmp::Ordering;

use super::text::{Pat, folded, wildcard_match, wildcard_pattern};
use super::{FnResult, num};
use crate::ast::Expr;
use crate::coerce::{num_cmp, parse_number, text_cmp};
use crate::eval::{Eval, Operand};
use crate::value::{Area, ErrorKind, MAX_COLS, MAX_ROWS, Value};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

enum Target {
    /// `""` matches blanks and empty text; `"="` and `"<>"` (strict) take
    /// only blanks as empty.
    Empty {
        strict: bool,
    },
    Number(f64),
    Bool(bool),
    Error(ErrorKind),
    Text(String, Vec<Pat>),
}

struct Criterion {
    op: Op,
    target: Target,
    date1904: bool,
}

impl Criterion {
    fn new(v: &Value, date1904: bool) -> Self {
        let (op, target) = match v {
            Value::Number(n) => (Op::Eq, Target::Number(*n)),
            Value::Blank => (Op::Eq, Target::Number(0.0)),
            Value::Bool(b) => (Op::Eq, Target::Bool(*b)),
            Value::Error(k) => (Op::Eq, Target::Error(*k)),
            Value::Text(s) => {
                let (op, rest) = [
                    ("<=", Op::Le),
                    (">=", Op::Ge),
                    ("<>", Op::Ne),
                    ("<", Op::Lt),
                    (">", Op::Gt),
                    ("=", Op::Eq),
                ]
                .into_iter()
                .find_map(|(p, op)| s.strip_prefix(p).map(|r| (op, r)))
                .unwrap_or((Op::Eq, s.as_str()));
                let target = if rest.is_empty() && matches!(op, Op::Eq | Op::Ne) {
                    Target::Empty {
                        strict: rest.len() < s.len(),
                    }
                } else if let Some(n) = parse_number(rest, date1904) {
                    Target::Number(n)
                } else if rest.eq_ignore_ascii_case("TRUE") || rest.eq_ignore_ascii_case("FALSE") {
                    Target::Bool(rest.eq_ignore_ascii_case("TRUE"))
                } else if let Some(k) = ErrorKind::from_literal(rest) {
                    Target::Error(k)
                } else {
                    Target::Text(rest.to_string(), wildcard_pattern(rest))
                };
                (op, target)
            }
        };
        Criterion {
            op,
            target,
            date1904,
        }
    }

    fn matches(&self, cell: &Value) -> bool {
        let ord: Option<Ordering> = match (&self.target, cell) {
            (Target::Empty { strict }, _) => {
                let empty = match cell {
                    Value::Blank => true,
                    Value::Text(t) => t.is_empty() && !strict,
                    _ => false,
                };
                return empty == (self.op == Op::Eq);
            }
            (Target::Number(n), Value::Number(c)) => Some(num_cmp(*c, *n)),
            (Target::Number(n), Value::Text(t)) if matches!(self.op, Op::Eq | Op::Ne) => {
                parse_number(t, self.date1904).map(|c| num_cmp(c, *n))
            }
            (Target::Bool(b), Value::Bool(c)) => Some(c.cmp(b)),
            (Target::Error(k), Value::Error(c)) => Some(if c == k {
                Ordering::Equal
            } else {
                Ordering::Less
            }),
            (Target::Text(_, pattern), Value::Text(t)) if matches!(self.op, Op::Eq | Op::Ne) => {
                Some(if wildcard_match(pattern, &folded(t)) {
                    Ordering::Equal
                } else {
                    Ordering::Less
                })
            }
            (Target::Text(s, _), Value::Text(t)) => Some(text_cmp(t, s)),
            _ => None,
        };
        match (self.op, ord) {
            (Op::Ne, None) => true,
            (_, None) => false,
            (Op::Eq, Some(o)) => o.is_eq(),
            (Op::Ne, Some(o)) => o.is_ne(),
            (Op::Lt, Some(o)) => o.is_lt(),
            (Op::Le, Some(o)) => o.is_le(),
            (Op::Gt, Some(o)) => o.is_gt(),
            (Op::Ge, Some(o)) => o.is_ge(),
        }
    }
}

fn area_arg(ev: &Eval, e: &Expr) -> Result<Area, ErrorKind> {
    match ev.operand(e) {
        Operand::Ref(a) => Ok(a),
        Operand::Value(Value::Error(k)) => Err(k),
        _ => Err(ErrorKind::Value),
    }
}

/// An area of the given size starting at `a`'s top-left cell, as SUMIF
/// does with a sum range of a different size.
pub(crate) fn resized(a: Area, rows: u32, cols: u32) -> Area {
    Area {
        last_row: (a.first_row + rows - 1).min(MAX_ROWS - 1),
        last_col: (a.first_col + cols - 1).min(MAX_COLS - 1),
        ..a
    }
}

/// Calls `on_match` with each offset where every criterion holds. Returns
/// how many matching cells lie past the used extent, all of them blank.
fn scan(
    ev: &Eval,
    tests: &[(Area, Criterion)],
    extra: Option<&Area>,
    on_match: &mut dyn FnMut(u32, u32) -> Result<(), ErrorKind>,
) -> Result<u64, ErrorKind> {
    let (rows, cols) = (tests[0].0.rows(), tests[0].0.cols());
    let (mut scan_rows, mut scan_cols) = (0, 0);
    for a in tests.iter().map(|t| &t.0).chain(extra) {
        let (r, c) = ev.extent(a);
        scan_rows = scan_rows.max(r);
        scan_cols = scan_cols.max(c);
    }
    let (scan_rows, scan_cols) = (scan_rows.min(rows), scan_cols.min(cols));
    ev.charge(u64::from(scan_rows) * u64::from(scan_cols) * tests.len() as u64)?;
    for r in 0..scan_rows {
        for c in 0..scan_cols {
            if tests
                .iter()
                .all(|(a, crit)| crit.matches(&ev.cell(a.at(r, c))))
            {
                on_match(r, c)?;
            }
        }
    }
    let beyond = u64::from(rows) * u64::from(cols) - u64::from(scan_rows) * u64::from(scan_cols);
    let blank_matches = tests.iter().all(|(_, crit)| crit.matches(&Value::Blank));
    Ok(if blank_matches { beyond } else { 0 })
}

fn criteria_pairs(ev: &Eval, args: &[Expr]) -> Result<Vec<(Area, Criterion)>, ErrorKind> {
    if args.is_empty() || !args.len().is_multiple_of(2) {
        return Err(ErrorKind::Value);
    }
    let mut out: Vec<(Area, Criterion)> = Vec::new();
    for pair in args.chunks(2) {
        let area = area_arg(ev, &pair[0])?;
        if let Some((first, _)) = out.first()
            && (first.rows(), first.cols()) != (area.rows(), area.cols())
        {
            return Err(ErrorKind::Value);
        }
        out.push((area, Criterion::new(&ev.value(&pair[1]), ev.date1904())));
    }
    Ok(out)
}

/// Calls `f` with each number in `values` where the tests hold.
fn numbers_where(
    ev: &Eval,
    tests: &[(Area, Criterion)],
    values: &Area,
    f: &mut dyn FnMut(f64),
) -> Result<(), ErrorKind> {
    scan(ev, tests, Some(values), &mut |r, c| {
        match ev.cell(values.at(r, c)) {
            Value::Number(n) => f(n),
            Value::Error(k) => return Err(k),
            _ => {}
        }
        Ok(())
    })?;
    Ok(())
}

fn sum_where(
    ev: &Eval,
    tests: &[(Area, Criterion)],
    values: &Area,
) -> Result<(f64, u64), ErrorKind> {
    let (mut sum, mut count) = (0.0, 0);
    numbers_where(ev, tests, values, &mut |n| {
        sum += n;
        count += 1;
    })?;
    Ok((sum, count))
}

fn single_test(ev: &Eval, args: &[Expr]) -> Result<(Vec<(Area, Criterion)>, Area), ErrorKind> {
    let range = area_arg(ev, &args[0])?;
    let crit = Criterion::new(&ev.value(&args[1]), ev.date1904());
    let values = match args.get(2) {
        Some(e) if *e != Expr::Missing => resized(area_arg(ev, e)?, range.rows(), range.cols()),
        _ => range,
    };
    Ok((vec![(range, crit)], values))
}

pub fn sumif(ev: &Eval, args: &[Expr]) -> FnResult {
    let (tests, values) = single_test(ev, args)?;
    num(sum_where(ev, &tests, &values)?.0)
}

fn average_where(ev: &Eval, tests: &[(Area, Criterion)], values: &Area) -> FnResult {
    let (sum, count) = sum_where(ev, tests, values)?;
    if count == 0 {
        return Err(ErrorKind::Div0);
    }
    num(sum / count as f64)
}

pub fn averageif(ev: &Eval, args: &[Expr]) -> FnResult {
    let (tests, values) = single_test(ev, args)?;
    average_where(ev, &tests, &values)
}

/// The arguments of SUMIFS and its kin: values, then ranges with criteria.
fn many_tests(ev: &Eval, args: &[Expr]) -> Result<(Vec<(Area, Criterion)>, Area), ErrorKind> {
    let values = area_arg(ev, &args[0])?;
    let tests = criteria_pairs(ev, &args[1..])?;
    if (values.rows(), values.cols()) != (tests[0].0.rows(), tests[0].0.cols()) {
        return Err(ErrorKind::Value);
    }
    Ok((tests, values))
}

pub fn sumifs(ev: &Eval, args: &[Expr]) -> FnResult {
    let (tests, values) = many_tests(ev, args)?;
    num(sum_where(ev, &tests, &values)?.0)
}

pub fn averageifs(ev: &Eval, args: &[Expr]) -> FnResult {
    let (tests, values) = many_tests(ev, args)?;
    average_where(ev, &tests, &values)
}

fn extreme(ev: &Eval, args: &[Expr], pick: fn(f64, f64) -> f64) -> FnResult {
    let (tests, values) = many_tests(ev, args)?;
    let mut best = None;
    numbers_where(ev, &tests, &values, &mut |n| {
        best = Some(best.map_or(n, |b| pick(b, n)));
    })?;
    num(best.unwrap_or(0.0))
}

pub fn maxifs(ev: &Eval, args: &[Expr]) -> FnResult {
    extreme(ev, args, f64::max)
}

pub fn minifs(ev: &Eval, args: &[Expr]) -> FnResult {
    extreme(ev, args, f64::min)
}

pub fn countif(ev: &Eval, args: &[Expr]) -> FnResult {
    countifs(ev, args)
}

pub fn countifs(ev: &Eval, args: &[Expr]) -> FnResult {
    let tests = criteria_pairs(ev, args)?;
    let mut n = 0u64;
    let beyond = scan(ev, &tests, None, &mut |_, _| {
        n += 1;
        Ok(())
    })?;
    num((n + beyond) as f64)
}
