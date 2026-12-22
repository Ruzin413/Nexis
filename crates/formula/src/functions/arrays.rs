//! Functions that return arrays: FILTER, SORT, UNIQUE and their kin.

use std::cmp::Ordering;
use std::collections::HashMap;

use super::{FnResult, val};
use crate::array::{Array, MAX_ARRAY, View};
use crate::ast::Expr;
use crate::coerce::{compare, fold_char, round15, to_bool, to_number};
use crate::eval::Eval;
use crate::value::{ErrorKind, MAX_COLS, MAX_ROWS, Value};

/// `{1,2;3,4}`: the number of columns, then the values.
pub fn constant(ev: &Eval, args: &[Expr]) -> FnResult {
    let cols = ev.number(&args[0])?;
    let values = &args[1..];
    if cols < 1.0 || !values.len().is_multiple_of(cols as usize) {
        return Err(ErrorKind::Value);
    }
    let cols = cols as usize;
    let size = ((values.len() / cols) as u32, cols as u32);
    Ok(Array::full(ev, size, &mut |r, c| {
        Ok(ev.value(&values[r as usize * cols + c as usize]))
    })?
    .operand())
}

/// A whole-number argument; `None` when absent or left empty.
fn count(ev: &Eval, e: Option<&Expr>) -> Result<Option<f64>, ErrorKind> {
    match e {
        None | Some(Expr::Missing) => Ok(None),
        Some(e) => Ok(Some(ev.number(e)?.trunc())),
    }
}

pub fn sequence(ev: &Eval, args: &[Expr]) -> FnResult {
    let rows = count(ev, args.first())?.unwrap_or(1.0);
    let cols = count(ev, args.get(1))?.unwrap_or(1.0);
    let number = |e: Option<&Expr>| match e {
        None | Some(Expr::Missing) => Ok(1.0),
        Some(e) => ev.number(e),
    };
    let start = number(args.get(2))?;
    let step = number(args.get(3))?;
    if rows < 0.0 || cols < 0.0 || rows > f64::from(MAX_ROWS) || cols > f64::from(MAX_COLS) {
        return Err(ErrorKind::Value);
    }
    let size = (rows as u32, cols as u32);
    Ok(Array::full(ev, size, &mut |r, c| {
        let i = f64::from(r) * f64::from(size.1) + f64::from(c);
        Ok(crate::eval::number_value(start + i * step))
    })?
    .operand())
}

/// Length along the axis that is worked on, and how much of it differs.
fn axis(v: &View, by_row: bool) -> (u32, u32) {
    let (rows, cols) = v.size();
    let (r, c) = v.distinct();
    if by_row { (rows, r) } else { (cols, c) }
}

pub fn filter(ev: &Eval, args: &[Expr]) -> FnResult {
    let data = View::new(ev, &args[0])?;
    let keep = View::new(ev, &args[1])?;
    let by_row = keep.cols() == 1 && (keep.rows() == data.rows() || keep.rows() == 1);
    if !by_row && (keep.rows() != 1 || keep.cols() != data.cols()) {
        return Err(ErrorKind::Value);
    }
    let (len, distinct) = axis(&data, by_row);
    let distinct = distinct.max(axis(&keep, by_row).1).min(len);
    let mut lines = Vec::new();
    let mut total = 0;
    ev.charge(u64::from(distinct) + 1)?;
    for i in 0..(distinct + 1).min(len) {
        let v = if by_row {
            keep.broadcast(ev, i, 0)
        } else {
            keep.broadcast(ev, 0, i)
        };
        let yes = match v {
            Value::Text(_) => return Err(ErrorKind::Value),
            v => to_bool(&v)?,
        };
        if yes {
            lines.push(i);
            // The last line stands for all the equal ones after it.
            total += if i == distinct { len - distinct } else { 1 };
        }
    }
    if lines.is_empty() {
        return match args.get(2) {
            None | Some(Expr::Missing) => Err(ErrorKind::Calc),
            Some(e) => Ok(ev.operand(e)),
        };
    }
    Ok(data.pick(ev, by_row, &lines, total)?.operand())
}

/// The order SORT uses: numbers, text, booleans, errors, and blanks last
/// even when descending.
fn sort_order(a: &Value, b: &Value, descending: bool) -> Ordering {
    let rank = |v: &Value| match v {
        Value::Number(_) => 0,
        Value::Text(_) => 1,
        Value::Bool(_) => 2,
        Value::Error(_) => 3,
        Value::Blank => 4,
    };
    let order = match (a, b) {
        (Value::Blank, _) | (_, Value::Blank) => return rank(a).cmp(&rank(b)),
        (Value::Error(_), Value::Error(_)) => Ordering::Equal,
        // Not `compare`: near-equal numbers would make the order inconsistent.
        (Value::Number(x), Value::Number(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        _ => rank(a).cmp(&rank(b)).then_with(|| compare(a, b)),
    };
    if descending { order.reverse() } else { order }
}

/// Sorts the lines of `data` by columns of keys, each with its direction.
fn sort_by(ev: &Eval, data: &View, by_row: bool, keys: &[(View, u32, bool)]) -> FnResult {
    let (len, mut distinct) = axis(data, by_row);
    for (v, _, _) in keys {
        distinct = distinct.max(axis(v, by_row).1);
    }
    let get = |(v, line, _): &(View, u32, bool), i: u32| {
        if by_row {
            v.get(ev, i, *line)
        } else {
            v.get(ev, *line, i)
        }
    };
    // Blank lines after the used part stay last without being sorted.
    if distinct < len && keys.iter().any(|k| get(k, distinct) != Value::Blank) {
        distinct = len;
    }
    let distinct = distinct.min(len);
    ev.charge(u64::from(distinct) * (keys.len() as u64 + 20))?;
    if u64::from(distinct) * keys.len() as u64 > MAX_ARRAY {
        return Err(ErrorKind::Num);
    }
    let width = keys.len();
    let mut values = Vec::with_capacity(distinct as usize * width);
    for i in 0..distinct {
        for k in keys {
            values.push(get(k, i));
        }
    }
    let mut lines: Vec<u32> = (0..distinct).collect();
    lines.sort_by(|a, b| {
        let row = |i: u32| &values[i as usize * width..][..width];
        let pairs = row(*a).iter().zip(row(*b)).zip(keys);
        pairs
            .map(|((x, y), k)| sort_order(x, y, k.2))
            .find(|o| o.is_ne())
            .unwrap_or(Ordering::Equal)
    });
    if distinct < len {
        lines.push(distinct);
    }
    Ok(data.pick(ev, by_row, &lines, len)?.operand())
}

fn descending(v: &Value, date1904: bool) -> Result<bool, ErrorKind> {
    match to_number(v, date1904)? {
        1.0 => Ok(false),
        -1.0 => Ok(true),
        _ => Err(ErrorKind::Value),
    }
}

/// The numbers of an argument that may be a single value or an array.
fn list(ev: &Eval, e: Option<&Expr>) -> Result<Vec<Value>, ErrorKind> {
    let mut out = Vec::new();
    if let Some(e) = e.filter(|e| **e != Expr::Missing) {
        ev.for_each(std::slice::from_ref(e), &mut |v, _| {
            out.push(v);
            if out.len() > MAX_COLS as usize {
                return Err(ErrorKind::Value);
            }
            Ok(())
        })?;
    }
    if out.is_empty() {
        out.push(Value::Number(1.0));
    }
    Ok(out)
}

pub fn sort(ev: &Eval, args: &[Expr]) -> FnResult {
    let data = View::new(ev, &args[0])?;
    let indexes = list(ev, args.get(1))?;
    let orders = list(ev, args.get(2))?;
    let by_row = !ev.opt_bool(args.get(3), false)?;
    if orders.len() != 1 && orders.len() != indexes.len() {
        return Err(ErrorKind::Value);
    }
    let width = if by_row { data.cols() } else { data.rows() };
    let mut keys = Vec::with_capacity(indexes.len());
    for (i, index) in indexes.iter().enumerate() {
        let index = to_number(index, ev.date1904())?.trunc();
        if !(1.0..=f64::from(width)).contains(&index) {
            return Err(ErrorKind::Value);
        }
        let order = orders.get(i).unwrap_or(&orders[0]);
        keys.push((
            data.clone(),
            index as u32 - 1,
            descending(order, ev.date1904())?,
        ));
    }
    sort_by(ev, &data, by_row, &keys)
}

pub fn sortby(ev: &Eval, args: &[Expr]) -> FnResult {
    let data = View::new(ev, &args[0])?;
    let mut keys = Vec::new();
    let mut by_row = None;
    for pair in args[1..].chunks(2) {
        let key = View::new(ev, &pair[0])?;
        let down = key.cols() == 1 && key.rows() == data.rows();
        let across = key.rows() == 1 && key.cols() == data.cols();
        let axis = *by_row.get_or_insert(down);
        if !(if axis { down } else { across }) {
            return Err(ErrorKind::Value);
        }
        let order = match pair.get(1) {
            None | Some(Expr::Missing) => Value::Number(1.0),
            Some(e) => ev.value(e),
        };
        keys.push((key, 0, descending(&order, ev.date1904())?));
    }
    sort_by(ev, &data, by_row.unwrap_or(true), &keys)
}

/// Adds a value to the key of a line, so equal lines have equal keys: text
/// ignores case and numbers agree to 15 digits.
fn push_key(key: &mut Vec<u8>, v: &Value) {
    match v {
        Value::Blank => key.push(0),
        Value::Number(n) => {
            key.push(1);
            key.extend((round15(*n) + 0.0).to_bits().to_le_bytes());
        }
        Value::Text(t) => {
            key.push(2);
            let folded: String = t.chars().map(fold_char).collect();
            key.extend((folded.len() as u64).to_le_bytes());
            key.extend(folded.as_bytes());
        }
        Value::Bool(b) => key.extend([3, u8::from(*b)]),
        Value::Error(k) => key.extend([4, *k as u8]),
    }
}

pub fn unique(ev: &Eval, args: &[Expr]) -> FnResult {
    let data = View::new(ev, &args[0])?;
    let by_row = !ev.opt_bool(args.get(1), false)?;
    let once = ev.opt_bool(args.get(2), false)?;
    let (len, distinct) = axis(&data, by_row);
    let (rows, cols) = data.stored();
    let width = if by_row { cols } else { rows };
    ev.charge(u64::from(distinct + 1) * u64::from(width))?;
    // Each different line with where it is first and how often it occurs.
    let mut seen: HashMap<Vec<u8>, usize> = HashMap::new();
    let mut found: Vec<(u32, u32)> = Vec::new();
    for i in 0..(distinct + 1).min(len) {
        let mut key = Vec::new();
        for j in 0..width {
            let v = if by_row {
                data.get(ev, i, j)
            } else {
                data.get(ev, j, i)
            };
            push_key(&mut key, &v);
        }
        ev.charge_text(key.len())?;
        let times = if i == distinct { len - distinct } else { 1 };
        let at = *seen.entry(key).or_insert_with(|| {
            found.push((i, 0));
            found.len() - 1
        });
        found[at].1 += times;
    }
    let lines: Vec<u32> = found
        .iter()
        .filter(|(_, times)| !once || *times == 1)
        .map(|(i, _)| *i)
        .collect();
    if lines.is_empty() {
        return Err(ErrorKind::Calc);
    }
    Ok(data.pick(ev, by_row, &lines, lines.len() as u32)?.operand())
}

pub fn transpose(ev: &Eval, args: &[Expr]) -> FnResult {
    let data = View::new(ev, &args[0])?;
    if let View::One(v) = data {
        return val(v);
    }
    let ((rows, cols), (r, c)) = (data.size(), data.stored());
    Ok(Array::build(ev, (cols, rows), (c, r), &mut |r, c| Ok(data.get(ev, c, r)))?.operand())
}

fn stack(ev: &Eval, args: &[Expr], down: bool) -> FnResult {
    let mut parts = Vec::with_capacity(args.len());
    let (mut length, mut width) = (0u64, 0);
    for a in args {
        // An error among the parts is a value like any other.
        let v = View::of(ev, ev.operand(a));
        let (rows, cols) = v.size();
        let (l, w) = if down { (rows, cols) } else { (cols, rows) };
        length += u64::from(l);
        width = width.max(w);
        parts.push(v);
    }
    let limit = if down { MAX_ROWS } else { MAX_COLS };
    if length > u64::from(limit) {
        return Err(ErrorKind::Num);
    }
    // Which part each line comes from, and where it starts there.
    let mut lines = Vec::with_capacity(length as usize);
    for (i, v) in parts.iter().enumerate() {
        let l = if down { v.rows() } else { v.cols() };
        lines.extend((0..l).map(|at| (i, at)));
    }
    let length = length as u32;
    let get = |line: u32, across: u32| {
        let (part, at) = lines[line as usize];
        let v = &parts[part];
        let (r, c) = if down { (at, across) } else { (across, at) };
        Ok(if r < v.rows() && c < v.cols() {
            v.get(ev, r, c)
        } else {
            Value::Error(ErrorKind::NA)
        })
    };
    let array = if down {
        Array::full(ev, (length, width), &mut |r, c| get(r, c))?
    } else {
        Array::full(ev, (width, length), &mut |r, c| get(c, r))?
    };
    Ok(array.operand())
}

pub fn vstack(ev: &Eval, args: &[Expr]) -> FnResult {
    stack(ev, args, true)
}

pub fn hstack(ev: &Eval, args: &[Expr]) -> FnResult {
    stack(ev, args, false)
}

fn part_of(ev: &Eval, args: &[Expr], drop: bool) -> FnResult {
    let data = View::new(ev, &args[0])?;
    let (rows, cols) = data.size();
    // Where the kept lines start and how many there are.
    let range = |n: Option<f64>, len: u32| {
        let Some(n) = n else { return (0, len) };
        let size = n.abs().min(f64::from(len)) as u32;
        match (drop, n < 0.0) {
            (false, false) => (0, size),
            (false, true) => (len - size, size),
            (true, false) => (size, len - size),
            (true, true) => (0, len - size),
        }
    };
    let (row, rows) = range(count(ev, args.get(1))?, rows);
    let (col, cols) = range(count(ev, args.get(2))?, cols);
    if rows == 0 || cols == 0 {
        return Err(ErrorKind::Calc);
    }
    data.part(ev, (row, col), (rows, cols))
}

pub fn take(ev: &Eval, args: &[Expr]) -> FnResult {
    part_of(ev, args, false)
}

pub fn drop_(ev: &Eval, args: &[Expr]) -> FnResult {
    part_of(ev, args, true)
}
