//! Array values, and views that let functions read a value, a range or an
//! array the same way.

use std::rc::Rc;

use crate::eval::{Eval, Operand};
use crate::value::{Area, ErrorKind, Value};

/// Most values one array may store.
pub(crate) const MAX_ARRAY: u64 = 1 << 22;

/// A rectangle of values, as an array formula returns it.
///
/// Arrays built from whole columns mostly repeat one row, so rows past the
/// stored ones equal the last stored row, and likewise for columns.
#[derive(Clone, Debug, PartialEq)]
pub struct Array {
    rows: u32,
    cols: u32,
    stored_rows: u32,
    stored_cols: u32,
    data: Vec<Value>,
}

impl Array {
    pub fn rows(&self) -> u32 {
        self.rows
    }

    pub fn cols(&self) -> u32 {
        self.cols
    }

    /// The value at a zero-based position, `None` outside the array.
    pub fn get(&self, row: u32, col: u32) -> Option<&Value> {
        if row >= self.rows || col >= self.cols {
            return None;
        }
        let r = row.min(self.stored_rows - 1) as usize;
        let c = col.min(self.stored_cols - 1) as usize;
        self.data.get(r * self.stored_cols as usize + c)
    }

    /// The array as cells show it: a blank is 0.
    pub(crate) fn shown(mut self) -> Self {
        for v in &mut self.data {
            if *v == Value::Blank {
                *v = Value::Number(0.0);
            }
        }
        self
    }

    /// An array of one value.
    pub(crate) fn single(v: Value) -> Self {
        Array {
            rows: 1,
            cols: 1,
            stored_rows: 1,
            stored_cols: 1,
            data: vec![v],
        }
    }

    /// An array of `rows * cols` values, row by row.
    pub(crate) fn from_values(rows: u32, cols: u32, data: Vec<Value>) -> Self {
        debug_assert_eq!(data.len() as u64, u64::from(rows) * u64::from(cols));
        Array {
            rows,
            cols,
            stored_rows: rows,
            stored_cols: cols,
            data,
        }
    }

    /// Fills an array of which the first `stored` rows and columns differ.
    pub(crate) fn build(
        ev: &Eval,
        (rows, cols): (u32, u32),
        stored: (u32, u32),
        f: &mut dyn FnMut(u32, u32) -> Result<Value, ErrorKind>,
    ) -> Result<Self, ErrorKind> {
        if rows == 0 || cols == 0 {
            return Err(ErrorKind::Calc);
        }
        let stored_rows = stored.0.clamp(1, rows);
        let stored_cols = stored.1.clamp(1, cols);
        let count = u64::from(stored_rows) * u64::from(stored_cols);
        if count > MAX_ARRAY {
            return Err(ErrorKind::Num);
        }
        ev.charge(count)?;
        let mut data = Vec::with_capacity(count as usize);
        for r in 0..stored_rows {
            for c in 0..stored_cols {
                let v = f(r, c)?;
                if let Value::Text(t) = &v {
                    ev.charge_text(t.len())?;
                }
                data.push(v);
            }
        }
        Ok(Array {
            rows,
            cols,
            stored_rows,
            stored_cols,
            data,
        })
    }

    pub(crate) fn full(
        ev: &Eval,
        size: (u32, u32),
        f: &mut dyn FnMut(u32, u32) -> Result<Value, ErrorKind>,
    ) -> Result<Self, ErrorKind> {
        Self::build(ev, size, size, f)
    }

    pub(crate) fn operand(self) -> Operand {
        Operand::Array(Rc::new(self))
    }
}

/// Reads an operand by row and column.
#[derive(Clone)]
pub(crate) enum View {
    One(Value),
    /// A range and how many of its rows and columns hold anything.
    Area(Area, (u32, u32)),
    Array(Rc<Array>),
}

impl View {
    /// Evaluates an argument that may be an array; an error in place of the
    /// whole argument is an error of the function.
    pub fn new(ev: &Eval, e: &crate::ast::Expr) -> Result<View, ErrorKind> {
        match View::of(ev, ev.operand(e)) {
            View::One(Value::Error(k)) => Err(k),
            v => Ok(v),
        }
    }

    pub fn of(ev: &Eval, op: Operand) -> View {
        match op {
            Operand::Value(v) => View::One(v),
            Operand::Ref(a) => {
                let used = ev.extent(&a);
                View::Area(a, used)
            }
            Operand::Array(a) => View::Array(a),
            Operand::Lambda(_) => View::One(Value::Error(ErrorKind::Calc)),
        }
    }

    pub fn rows(&self) -> u32 {
        self.size().0
    }

    pub fn cols(&self) -> u32 {
        self.size().1
    }

    pub fn size(&self) -> (u32, u32) {
        match self {
            View::One(_) => (1, 1),
            View::Area(a, _) => (a.rows(), a.cols()),
            View::Array(a) => (a.rows, a.cols),
        }
    }

    /// How many leading rows and columns can differ from the last one.
    pub fn distinct(&self) -> (u32, u32) {
        let axis = |stored: u32, len: u32| if stored < len { stored - 1 } else { len };
        match self {
            View::One(_) => (1, 1),
            View::Area(_, used) => *used,
            View::Array(a) => (axis(a.stored_rows, a.rows), axis(a.stored_cols, a.cols)),
        }
    }

    /// Rows and columns worth searching in a lookup: past them, a range is
    /// blank. An array is searched to the end of what it stores.
    pub fn extent(&self) -> (u32, u32) {
        match self {
            View::One(_) => (1, 1),
            View::Area(_, used) => *used,
            View::Array(a) => (a.stored_rows, a.stored_cols),
        }
    }

    /// The value at a position inside the view.
    pub fn get(&self, ev: &Eval, r: u32, c: u32) -> Value {
        match self {
            View::One(v) => v.clone(),
            View::Area(a, used) => {
                if r >= used.0 || c >= used.1 {
                    return Value::Blank;
                }
                ev.src.value(a.at(r, c))
            }
            View::Array(a) => a.get(r, c).cloned().unwrap_or(Value::Error(ErrorKind::NA)),
        }
    }

    /// The value for a position in a larger array: a single row or column
    /// repeats, and past the end there is `#N/A`.
    pub fn broadcast(&self, ev: &Eval, r: u32, c: u32) -> Value {
        let (rows, cols) = self.size();
        let r = if rows == 1 { 0 } else { r };
        let c = if cols == 1 { 0 } else { c };
        if r >= rows || c >= cols {
            return Value::Error(ErrorKind::NA);
        }
        self.get(ev, r, c)
    }

    /// Some rows (or columns) of the view, in the given order. The result is
    /// `total` long; past `lines` the last one repeats.
    pub fn pick(
        &self,
        ev: &Eval,
        by_row: bool,
        lines: &[u32],
        total: u32,
    ) -> Result<Array, ErrorKind> {
        let count = lines.len() as u32;
        let (rows, cols) = self.size();
        let (stored_rows, stored_cols) = self.stored();
        if by_row {
            Array::build(ev, (total, cols), (count, stored_cols), &mut |r, c| {
                Ok(self.get(ev, lines[r as usize], c))
            })
        } else {
            Array::build(ev, (rows, total), (stored_rows, count), &mut |r, c| {
                Ok(self.get(ev, r, lines[c as usize]))
            })
        }
    }

    /// Rows and columns to store for a copy of the view.
    pub fn stored(&self) -> (u32, u32) {
        let (rows, cols) = self.size();
        let (r, c) = self.distinct();
        (r.saturating_add(1).min(rows), c.saturating_add(1).min(cols))
    }

    pub fn to_array(&self, ev: &Eval) -> Result<Array, ErrorKind> {
        match self {
            View::Array(a) => Ok(a.as_ref().clone()),
            v => Array::build(ev, v.size(), v.stored(), &mut |r, c| Ok(v.get(ev, r, c))),
        }
    }

    /// A rectangle of the view: a range stays a range.
    pub fn part(
        &self,
        ev: &Eval,
        (row, col): (u32, u32),
        (rows, cols): (u32, u32),
    ) -> Result<Operand, ErrorKind> {
        match self {
            View::One(v) => Ok(Operand::Value(v.clone())),
            View::Area(a, _) => Ok(Operand::Ref(Area {
                sheet: a.sheet,
                first_row: a.first_row + row,
                first_col: a.first_col + col,
                last_row: a.first_row + row + rows - 1,
                last_col: a.first_col + col + cols - 1,
            })),
            View::Array(a) => {
                if rows == 1 && cols == 1 {
                    return Ok(Operand::Value(self.get(ev, row, col)));
                }
                let stored = (
                    a.stored_rows.saturating_sub(row),
                    a.stored_cols.saturating_sub(col),
                );
                Ok(Array::build(ev, (rows, cols), stored, &mut |r, c| {
                    Ok(self.get(ev, row + r, col + c))
                })?
                .operand())
            }
        }
    }
}

/// The size of an array that views are combined into, and how many of its
/// rows and columns differ.
pub(crate) fn common_size(views: &[View]) -> ((u32, u32), (u32, u32)) {
    let (mut rows, mut cols) = (1, 1);
    for v in views {
        rows = rows.max(v.rows());
        cols = cols.max(v.cols());
    }
    let axis = |len: u32, distinct: u32, total: u32| {
        if len == 1 {
            0
        } else if len < total {
            len
        } else {
            distinct
        }
    };
    let (mut r, mut c) = (0, 0);
    for v in views {
        let d = v.distinct();
        r = r.max(axis(v.rows(), d.0, rows));
        c = c.max(axis(v.cols(), d.1, cols));
    }
    ((rows, cols), (r, c))
}

/// Combines views position by position.
pub(crate) fn combine(
    ev: &Eval,
    views: &[View],
    f: &mut dyn FnMut(u32, u32) -> Result<Value, ErrorKind>,
) -> Result<Array, ErrorKind> {
    let (size, distinct) = common_size(views);
    let stored = (distinct.0.saturating_add(1), distinct.1.saturating_add(1));
    Array::build(ev, size, stored, f)
}

/// Visits each position of an array once, equal ones at the end together with
/// how often they repeat.
pub(crate) fn for_each_position(
    ev: &Eval,
    (rows, cols): (u32, u32),
    distinct: (u32, u32),
    f: &mut dyn FnMut(u32, u32, u64) -> Result<(), ErrorKind>,
) -> Result<(), ErrorKind> {
    let axis = |used: u32, len: u32| {
        let used = used.min(len);
        let rest = (len > used).then(|| (len - 1, u64::from(len - used)));
        (0..used).map(|i| (i, 1)).chain(rest)
    };
    ev.charge((u64::from(distinct.0) + 1) * (u64::from(distinct.1) + 1))?;
    for (r, times_r) in axis(distinct.0, rows) {
        for (c, times_c) in axis(distinct.1, cols) {
            f(r, c, times_r * times_c)?;
        }
    }
    Ok(())
}
