//! VLOOKUP, HLOOKUP, XLOOKUP, INDEX and MATCH.

use std::cmp::Ordering;

use super::text::{folded, wildcard_match, wildcard_pattern};
use super::{FnResult, branch, num, val};
use crate::ast::Expr;
use crate::coerce::{compare, num_cmp, text_eq};
use crate::eval::{Eval, Operand};
use crate::value::{Area, ErrorKind, Value};

/// A lookup table: a reference, or a single typed-in value.
enum Grid {
    Area(Area),
    Single(Value),
}

impl Grid {
    fn new(ev: &Eval, e: &Expr) -> Result<Grid, ErrorKind> {
        match ev.eval(e) {
            Operand::Ref(a) => Ok(Grid::Area(a)),
            Operand::Value(Value::Error(k)) => Err(k),
            Operand::Value(v) => Ok(Grid::Single(v)),
        }
    }

    fn rows(&self) -> u32 {
        match self {
            Grid::Area(a) => a.rows(),
            Grid::Single(_) => 1,
        }
    }

    fn cols(&self) -> u32 {
        match self {
            Grid::Area(a) => a.cols(),
            Grid::Single(_) => 1,
        }
    }

    /// Rows and columns worth reading; the rest is blank.
    fn extent(&self, ev: &Eval) -> (u32, u32) {
        match self {
            Grid::Area(a) => ev.extent(a),
            Grid::Single(_) => (1, 1),
        }
    }

    fn get(&self, ev: &Eval, r: u32, c: u32) -> Value {
        match self {
            Grid::Area(a) => ev.cell(a.at(r, c)),
            Grid::Single(v) => v.clone(),
        }
    }

    /// The sub-grid of one row (`row` > 0) or all rows, likewise for columns.
    fn slice(&self, row: Option<u32>, col: Option<u32>) -> Operand {
        match self {
            Grid::Area(a) => {
                let (first_row, last_row) = row.map_or((a.first_row, a.last_row), |r| {
                    (a.first_row + r, a.first_row + r)
                });
                let (first_col, last_col) = col.map_or((a.first_col, a.last_col), |c| {
                    (a.first_col + c, a.first_col + c)
                });
                Operand::Ref(Area {
                    sheet: a.sheet,
                    first_row,
                    first_col,
                    last_row,
                    last_col,
                })
            }
            Grid::Single(v) => Operand::Value(v.clone()),
        }
    }
}

fn same_type(a: &Value, b: &Value) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

fn has_wildcards(s: &str) -> bool {
    s.contains(['*', '?', '~'])
}

/// Exact lookup equality: same type, text ignoring case, optional wildcards.
fn lookup_eq(needle: &Value, cell: &Value, wildcards: bool) -> bool {
    match (needle, cell) {
        (Value::Number(a), Value::Number(b)) => num_cmp(*a, *b).is_eq(),
        (Value::Text(a), Value::Text(b)) if wildcards && has_wildcards(a) => {
            wildcard_match(&wildcard_pattern(a), &folded(b))
        }
        (Value::Text(a), Value::Text(b)) => text_eq(a, b),
        (Value::Bool(a), Value::Bool(b)) => a == b,
        _ => false,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Exact {
        wildcards: bool,
    },
    /// Largest value not above the needle, assuming ascending order.
    SortedAsc,
    /// Smallest value not below the needle, assuming descending order.
    SortedDesc,
}

fn needle(ev: &Eval, e: &Expr) -> Result<Value, ErrorKind> {
    match ev.value(e) {
        Value::Error(k) => Err(k),
        v => Ok(v),
    }
}

/// Index of the match among `n` cells. A sorted search stops at the first
/// cell of the needle's type that is past it.
fn search(n: u32, cell: &dyn Fn(u32) -> Value, needle: &Value, mode: Mode) -> Option<u32> {
    let mut best = None;
    for i in 0..n {
        let v = cell(i);
        match mode {
            Mode::Exact { wildcards } => {
                if lookup_eq(needle, &v, wildcards) {
                    return Some(i);
                }
            }
            Mode::SortedAsc | Mode::SortedDesc => {
                if !same_type(&v, needle) {
                    continue;
                }
                let past = if mode == Mode::SortedAsc {
                    Ordering::Greater
                } else {
                    Ordering::Less
                };
                if compare(&v, needle) == past {
                    break;
                }
                best = Some(i);
            }
        }
    }
    best
}

fn table_lookup(ev: &Eval, args: &[Expr], vertical: bool) -> FnResult {
    let needle = needle(ev, &args[0])?;
    let grid = Grid::new(ev, &args[1])?;
    let index = ev.number(&args[2])?.trunc();
    let width = if vertical { grid.cols() } else { grid.rows() };
    if index < 1.0 {
        return Err(ErrorKind::Value);
    }
    if index > f64::from(width) {
        return Err(ErrorKind::Ref);
    }
    let index = index as u32 - 1;
    let mode = if ev.opt_bool(args.get(3), true)? {
        Mode::SortedAsc
    } else {
        Mode::Exact { wildcards: true }
    };
    let (rows, cols) = grid.extent(ev);
    let found = if vertical {
        search(rows, &|i| grid.get(ev, i, 0), &needle, mode)
    } else {
        search(cols, &|i| grid.get(ev, 0, i), &needle, mode)
    };
    let i = found.ok_or(ErrorKind::NA)?;
    val(if vertical {
        grid.get(ev, i, index)
    } else {
        grid.get(ev, index, i)
    })
}

pub fn vlookup(ev: &Eval, args: &[Expr]) -> FnResult {
    table_lookup(ev, args, true)
}

pub fn hlookup(ev: &Eval, args: &[Expr]) -> FnResult {
    table_lookup(ev, args, false)
}

pub fn match_(ev: &Eval, args: &[Expr]) -> FnResult {
    let needle = needle(ev, &args[0])?;
    let grid = Grid::new(ev, &args[1])?;
    let kind = ev.opt_number(args.get(2), 1.0)?;
    let mode = if kind > 0.0 {
        Mode::SortedAsc
    } else if kind < 0.0 {
        Mode::SortedDesc
    } else {
        Mode::Exact { wildcards: true }
    };
    let (rows, cols) = grid.extent(ev);
    let found = if grid.cols() == 1 {
        search(rows, &|i| grid.get(ev, i, 0), &needle, mode)
    } else if grid.rows() == 1 {
        search(cols, &|i| grid.get(ev, 0, i), &needle, mode)
    } else {
        None
    };
    num(f64::from(found.ok_or(ErrorKind::NA)? + 1))
}

pub fn index(ev: &Eval, args: &[Expr]) -> FnResult {
    let grid = Grid::new(ev, &args[0])?;
    if let Some(area) = args.get(3)
        && ev.number(area)?.trunc() != 1.0
    {
        return Err(ErrorKind::Ref);
    }
    let first = ev.number(&args[1])?.trunc();
    let (row, col) = match args.get(2) {
        None if grid.rows() == 1 && grid.cols() > 1 => (1.0, first),
        None => (first, 0.0),
        Some(e) => (first, ev.number(e)?.trunc()),
    };
    if row < 0.0 || col < 0.0 {
        return Err(ErrorKind::Value);
    }
    if row > f64::from(grid.rows()) || col > f64::from(grid.cols()) {
        return Err(ErrorKind::Ref);
    }
    let pick = |n: f64| (n > 0.0).then(|| n as u32 - 1);
    Ok(grid.slice(pick(row), pick(col)))
}

pub fn xlookup(ev: &Eval, args: &[Expr]) -> FnResult {
    let needle = needle(ev, &args[0])?;
    let keys = Grid::new(ev, &args[1])?;
    let results = Grid::new(ev, &args[2])?;
    let vertical = keys.cols() == 1;
    if !vertical && keys.rows() != 1 {
        return Err(ErrorKind::Value);
    }
    let length = if vertical { keys.rows() } else { keys.cols() };
    if length
        != if vertical {
            results.rows()
        } else {
            results.cols()
        }
    {
        return Err(ErrorKind::Value);
    }
    let match_mode = ev.opt_number(args.get(4), 0.0)?.trunc();
    let search_mode = ev.opt_number(args.get(5), 1.0)?.trunc();
    if ![-1.0, 0.0, 1.0, 2.0].contains(&match_mode)
        || ![-2.0, -1.0, 1.0, 2.0].contains(&search_mode)
    {
        return Err(ErrorKind::Value);
    }
    let (rows, cols) = keys.extent(ev);
    let scanned = if vertical { rows } else { cols };
    let key = |i: u32| {
        if vertical {
            keys.get(ev, i, 0)
        } else {
            keys.get(ev, 0, i)
        }
    };
    let order: Box<dyn Iterator<Item = u32>> = if search_mode > 0.0 {
        Box::new(0..scanned)
    } else {
        Box::new((0..scanned).rev())
    };
    let mut best: Option<(u32, Value)> = None;
    let mut found = None;
    for i in order {
        let v = key(i);
        if lookup_eq(&needle, &v, match_mode == 2.0) {
            found = Some(i);
            break;
        }
        if match_mode == 0.0 || match_mode == 2.0 || !same_type(&v, &needle) {
            continue;
        }
        let wanted = if match_mode < 0.0 {
            Ordering::Less
        } else {
            Ordering::Greater
        };
        if compare(&v, &needle) != wanted {
            continue;
        }
        let better = best
            .as_ref()
            .is_none_or(|(_, b)| compare(&v, b) == wanted.reverse());
        if better {
            best = Some((i, v));
        }
    }
    match found.or(best.map(|(i, _)| i)) {
        Some(i) => Ok(if vertical {
            results.slice(Some(i), None)
        } else {
            results.slice(None, Some(i))
        }),
        None => match args.get(3) {
            Some(e) if *e != Expr::Missing => branch(ev, e),
            _ => Err(ErrorKind::NA),
        },
    }
}
