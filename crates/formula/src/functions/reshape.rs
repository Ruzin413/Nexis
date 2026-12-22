//! Functions that take arrays apart and lay them out anew: CHOOSECOLS,
//! TOCOL, WRAPROWS, EXPAND and their kin.

use super::{Def, FnResult, many, num};
use crate::array::{Array, MAX_ARRAY, View};
use crate::ast::Expr;
use crate::eval::{Eval, Operand};
use crate::value::{ErrorKind, MAX_COLS, MAX_ROWS, Value};

pub(super) static DEFS: &[Def] = &[
    many("CHOOSECOLS", 2, super::MANY, choosecols),
    many("CHOOSEROWS", 2, super::MANY, chooserows),
    many("TOCOL", 1, 3, tocol),
    many("TOROW", 1, 3, torow),
    many("WRAPROWS", 2, 3, wraprows),
    many("WRAPCOLS", 2, 3, wrapcols),
    many("EXPAND", 2, 4, expand),
    many("MUNIT", 1, 1, munit),
];

fn choose(ev: &Eval, args: &[Expr], by_row: bool) -> FnResult {
    let data = View::new(ev, &args[0])?;
    let len = if by_row { data.rows() } else { data.cols() };
    let mut lines = Vec::new();
    ev.for_each(&args[1..], &mut |v, _| {
        let i = crate::coerce::to_number(&v, ev.date1904())?.trunc();
        let i = if i < 0.0 { i + f64::from(len) } else { i - 1.0 };
        if !(0.0..f64::from(len)).contains(&i) || lines.len() >= MAX_ROWS as usize {
            return Err(ErrorKind::Value);
        }
        lines.push(i as u32);
        Ok(())
    })?;
    let total = lines.len() as u32;
    if total > if by_row { MAX_ROWS } else { MAX_COLS } {
        return Err(ErrorKind::Value);
    }
    Ok(data.pick(ev, by_row, &lines, total)?.operand())
}

fn choosecols(ev: &Eval, args: &[Expr]) -> FnResult {
    choose(ev, args, false)
}

fn chooserows(ev: &Eval, args: &[Expr]) -> FnResult {
    choose(ev, args, true)
}

/// All values of an array in one line, row after row or column after column.
fn line(ev: &Eval, args: &[Expr]) -> Result<Vec<Value>, ErrorKind> {
    let data = View::new(ev, &args[0])?;
    let ignore = ev.opt_number(args.get(1), 0.0)?.trunc();
    if !(0.0..=3.0).contains(&ignore) {
        return Err(ErrorKind::Value);
    }
    let ignore = ignore as u32;
    let by_column = ev.opt_bool(args.get(2), false)?;
    let (rows, cols) = data.size();
    // Without blanks only the used part counts.
    let (rows, cols) = match (&data, ignore) {
        (View::Area(_, used), 1 | 3) => *used,
        _ => (rows, cols),
    };
    let count = u64::from(rows) * u64::from(cols);
    if count > MAX_ARRAY {
        return Err(ErrorKind::Num);
    }
    ev.charge(count)?;
    let mut out = Vec::with_capacity(count as usize);
    let (outer, inner) = if by_column {
        (cols, rows)
    } else {
        (rows, cols)
    };
    for a in 0..outer {
        for b in 0..inner {
            let (r, c) = if by_column { (b, a) } else { (a, b) };
            let v = data.get(ev, r, c);
            let skip = match v {
                Value::Blank => ignore % 2 == 1,
                Value::Error(_) => ignore >= 2,
                _ => false,
            };
            if !skip {
                out.push(v);
            }
        }
    }
    Ok(out)
}

fn tocol(ev: &Eval, args: &[Expr]) -> FnResult {
    let v = line(ev, args)?;
    if v.len() > MAX_ROWS as usize {
        return Err(ErrorKind::Num);
    }
    let size = (v.len() as u32, 1);
    Ok(Array::full(ev, size, &mut |r, _| Ok(v[r as usize].clone()))?.operand())
}

fn torow(ev: &Eval, args: &[Expr]) -> FnResult {
    let v = line(ev, args)?;
    if v.len() > MAX_COLS as usize {
        return Err(ErrorKind::Num);
    }
    let size = (1, v.len() as u32);
    Ok(Array::full(ev, size, &mut |_, c| Ok(v[c as usize].clone()))?.operand())
}

fn wrap(ev: &Eval, args: &[Expr], in_rows: bool) -> FnResult {
    let data = View::new(ev, &args[0])?;
    let (rows, cols) = data.size();
    if rows != 1 && cols != 1 {
        return Err(ErrorKind::Value);
    }
    let len = rows.max(cols);
    let width = ev.number(&args[1])?.trunc();
    if width < 1.0 {
        return Err(ErrorKind::Num);
    }
    let width = width.min(f64::from(len)) as u32;
    let pad = pad(ev, args.get(2));
    let lines = len.div_ceil(width);
    let size = if in_rows {
        (lines, width)
    } else {
        (width, lines)
    };
    if size.0 > MAX_ROWS || size.1 > MAX_COLS {
        return Err(ErrorKind::Num);
    }
    Ok(Array::full(ev, size, &mut |r, c| {
        let i = if in_rows {
            r * width + c
        } else {
            c * width + r
        };
        Ok(match i < len {
            true if rows == 1 => data.get(ev, 0, i),
            true => data.get(ev, i, 0),
            false => pad.clone(),
        })
    })?
    .operand())
}

/// What stands where an array has no value: `#N/A` unless given.
fn pad(ev: &Eval, e: Option<&Expr>) -> Value {
    match e {
        None | Some(Expr::Missing) => Value::Error(ErrorKind::NA),
        Some(e) => ev.value(e),
    }
}

fn wraprows(ev: &Eval, args: &[Expr]) -> FnResult {
    wrap(ev, args, true)
}

fn wrapcols(ev: &Eval, args: &[Expr]) -> FnResult {
    wrap(ev, args, false)
}

fn expand(ev: &Eval, args: &[Expr]) -> FnResult {
    let data = View::new(ev, &args[0])?;
    let (rows, cols) = data.size();
    let size = |e: Option<&Expr>, own: u32, most: u32| match e {
        None | Some(Expr::Missing) => Ok(own),
        Some(e) => {
            let n = ev.number(e)?.trunc();
            match n >= f64::from(own) && n <= f64::from(most) {
                true => Ok(n as u32),
                false if n > f64::from(most) => Err(ErrorKind::Num),
                false => Err(ErrorKind::Value),
            }
        }
    };
    let new = (
        size(args.get(1), rows, MAX_ROWS)?,
        size(args.get(2), cols, MAX_COLS)?,
    );
    let pad = pad(ev, args.get(3));
    let stored = (
        if new.0 > rows { rows + 1 } else { rows },
        if new.1 > cols { cols + 1 } else { cols },
    );
    Ok(Array::build(ev, new, stored, &mut |r, c| {
        Ok(match r < rows && c < cols {
            true => data.get(ev, r, c),
            false => pad.clone(),
        })
    })?
    .operand())
}

fn munit(ev: &Eval, args: &[Expr]) -> FnResult {
    let one = |v: Value| -> Result<u32, ErrorKind> {
        let n = crate::coerce::to_number(&v, ev.date1904())?.trunc();
        match n >= 1.0 && n <= f64::from(MAX_COLS) {
            true => Ok(n as u32),
            false => Err(ErrorKind::Value),
        }
    };
    let n = match ev.operand(&args[0]) {
        op @ Operand::Array(_) => one(ev.deref(op))?,
        _ => one(ev.value(&args[0]))?,
    };
    if n == 1 {
        return num(1.0);
    }
    Ok(Array::full(ev, (n, n), &mut |r, c| {
        Ok(Value::Number(f64::from(u8::from(r == c))))
    })?
    .operand())
}
