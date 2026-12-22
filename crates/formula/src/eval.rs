//! Evaluation of a formula against cell values supplied by the caller.
//!
//! Semantics follow Excel without dynamic arrays: a multi-cell reference used
//! where one value is expected is reduced by implicit intersection with the
//! formula's row or column, as Excel's `@` operator does.

use crate::array::{Array, for_each_position};
use crate::ast::{BinaryOp, Expr, Reference, UnaryOp};
use crate::coerce::{check_text, compare, to_bool, to_number, to_text};
use crate::date::DateTime;
use crate::functions;
use crate::value::{Area, CellAddr, ErrorKind, MAX_COLS, MAX_ROWS, Value};

/// Read access to cell values, implemented by the caller.
pub trait CellSource {
    /// The current value of a cell; formula cells give their last result.
    fn value(&self, addr: CellAddr) -> Value;

    /// Finds a sheet by name, ignoring case.
    fn sheet_index(&self, name: &str) -> Option<u32>;

    /// Rows and columns past which every cell of the sheet is blank. Lets
    /// functions stop scanning a whole column early.
    fn used_extent(&self, _sheet: u32) -> (u32, u32) {
        (MAX_ROWS, MAX_COLS)
    }

    /// True if the row is hidden: SUBTOTAL 101 to 111 leave it out.
    fn row_hidden(&self, _sheet: u32, _row: u32) -> bool {
        false
    }
}

/// Where a formula sits and the settings it is evaluated with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EvalContext {
    /// The cell holding the formula: its sheet resolves unqualified
    /// references and its position drives implicit intersection.
    pub cell: CellAddr,
    /// The time TODAY and NOW return.
    pub now: DateTime,
    /// True for the 1904 date system.
    pub date1904: bool,
}

/// Evaluates a formula to the value its cell shows.
pub fn evaluate(expr: &Expr, source: &dyn CellSource, ctx: &EvalContext) -> Value {
    evaluate_cell(expr, source, ctx, &|_| false)
}

/// Like [`evaluate`], given which cells hold a formula with SUBTOTAL.
pub(crate) fn evaluate_cell(
    expr: &Expr,
    source: &dyn CellSource,
    ctx: &EvalContext,
    is_subtotal: &dyn Fn(CellAddr) -> bool,
) -> Value {
    let ev = Eval {
        src: source,
        ctx,
        is_subtotal,
        array: false,
        slots: &[],
    };
    match ev.value(expr) {
        Value::Blank => Value::Number(0.0),
        v => v,
    }
}

/// A function argument after evaluation: a plain value or a reference.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Operand {
    Value(Value),
    Ref(Area),
}

pub(crate) fn number_value(n: f64) -> Value {
    if n.is_finite() {
        Value::Number(n)
    } else {
        Value::Error(ErrorKind::Num)
    }
}

/// `a^b` with Excel's rules: `0^0` is `#NUM!` and odd roots of negatives work.
pub(crate) fn power(a: f64, b: f64) -> Result<f64, ErrorKind> {
    if a == 0.0 && b == 0.0 {
        return Err(ErrorKind::Num);
    }
    if a == 0.0 && b < 0.0 {
        return Err(ErrorKind::Div0);
    }
    let r = if a < 0.0 && b.fract() != 0.0 {
        let inverse = 1.0 / b;
        let odd = inverse.round();
        if (inverse - odd).abs() < 1e-10 && odd % 2.0 != 0.0 {
            -(-a).powf(b)
        } else {
            return Err(ErrorKind::Num);
        }
    } else {
        a.powf(b)
    };
    if r.is_finite() {
        Ok(r)
    } else {
        Err(ErrorKind::Num)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Eval<'a> {
    pub src: &'a dyn CellSource,
    pub ctx: &'a EvalContext,
    /// Cells SUBTOTAL skips because they are subtotals themselves.
    pub is_subtotal: &'a dyn Fn(CellAddr) -> bool,
    /// Inside SUMPRODUCT, where operators work on whole ranges.
    pub array: bool,
    /// Values standing in for [`Eval::placeholder`] arguments.
    pub slots: &'a [Operand],
}

/// Starts the name of a placeholder; no name in a formula can hold it.
const PLACEHOLDER: char = '\0';

/// Most times a repeated blank result is handed to a function.
const MAX_REPEATS: u64 = 1 << 22;

impl Eval<'_> {
    /// An argument that evaluates to `slots[i]`.
    pub fn placeholder(i: usize) -> Expr {
        Expr::Name(format!("{PLACEHOLDER}{i}"))
    }

    fn slot(&self, name: &str) -> Option<Operand> {
        let i: usize = name.strip_prefix(PLACEHOLDER)?.parse().ok()?;
        self.slots.get(i).cloned()
    }

    pub fn date1904(&self) -> bool {
        self.ctx.date1904
    }

    pub fn resolve(&self, r: &Reference) -> Result<Area, ErrorKind> {
        r.area(self.ctx.cell.sheet, &|name| self.src.sheet_index(name))
            .ok_or(ErrorKind::Ref)
    }

    pub fn eval(&self, e: &Expr) -> Operand {
        let v = match e {
            Expr::Number(n) => Value::Number(*n),
            Expr::Text(s) => Value::Text(s.clone()),
            Expr::Bool(b) => Value::Bool(*b),
            Expr::Error(k) => Value::Error(*k),
            Expr::Missing => Value::Blank,
            Expr::Name(name) => match self.slot(name) {
                Some(op) => return op,
                None => Value::Error(ErrorKind::Name),
            },
            Expr::Ref(r) => match self.resolve(r) {
                Ok(area) => return Operand::Ref(area),
                Err(k) => Value::Error(k),
            },
            Expr::Paren(inner) | Expr::Unary(UnaryOp::Plus, inner) => return self.eval(inner),
            Expr::Unary(UnaryOp::Minus, inner) => match self.number(inner) {
                Ok(n) => number_value(-n),
                Err(k) => Value::Error(k),
            },
            Expr::Percent(inner) => match self.number(inner) {
                Ok(n) => number_value(n / 100.0),
                Err(k) => Value::Error(k),
            },
            Expr::Binary { first, rest } => {
                let mut acc = self.value(first);
                for (op, rhs) in rest {
                    let r = self.value(rhs);
                    acc = self.binary(*op, acc, r);
                }
                acc
            }
            Expr::Range(a, b) => match (self.eval(a), self.eval(b)) {
                (Operand::Ref(x), Operand::Ref(y)) if x.sheet == y.sheet => {
                    return Operand::Ref(Area {
                        sheet: x.sheet,
                        first_row: x.first_row.min(y.first_row),
                        first_col: x.first_col.min(y.first_col),
                        last_row: x.last_row.max(y.last_row),
                        last_col: x.last_col.max(y.last_col),
                    });
                }
                (Operand::Value(Value::Error(k)), _) | (_, Operand::Value(Value::Error(k))) => {
                    Value::Error(k)
                }
                _ => Value::Error(ErrorKind::Value),
            },
            Expr::Call { name, args } => return functions::call(self, name, args),
        };
        Operand::Value(v)
    }

    pub fn binary(&self, op: BinaryOp, l: Value, r: Value) -> Value {
        if let Value::Error(k) = l {
            return Value::Error(k);
        }
        if let Value::Error(k) = r {
            return Value::Error(k);
        }
        let numbers = || -> Result<(f64, f64), ErrorKind> {
            Ok((
                to_number(&l, self.date1904())?,
                to_number(&r, self.date1904())?,
            ))
        };
        let arith = |f: fn(f64, f64) -> Result<f64, ErrorKind>| match numbers()
            .and_then(|(a, b)| f(a, b))
        {
            Ok(n) => number_value(n),
            Err(k) => Value::Error(k),
        };
        match op {
            BinaryOp::Add => arith(|a, b| Ok(a + b)),
            BinaryOp::Sub => arith(|a, b| Ok(a - b)),
            BinaryOp::Mul => arith(|a, b| Ok(a * b)),
            BinaryOp::Div => arith(|a, b| {
                if b == 0.0 {
                    Err(ErrorKind::Div0)
                } else {
                    Ok(a / b)
                }
            }),
            BinaryOp::Pow => arith(power),
            BinaryOp::Concat => {
                match to_text(&l)
                    .and_then(|a| Ok(a + &to_text(&r)?))
                    .and_then(check_text)
                {
                    Ok(s) => Value::Text(s),
                    Err(k) => Value::Error(k),
                }
            }
            _ => {
                let ord = compare(&l, &r);
                Value::Bool(match op {
                    BinaryOp::Eq => ord.is_eq(),
                    BinaryOp::Ne => ord.is_ne(),
                    BinaryOp::Lt => ord.is_lt(),
                    BinaryOp::Le => ord.is_le(),
                    BinaryOp::Gt => ord.is_gt(),
                    _ => ord.is_ge(),
                })
            }
        }
    }

    /// Reduces a reference to one value by implicit intersection.
    pub fn deref(&self, op: Operand) -> Value {
        match op {
            Operand::Value(v) => v,
            Operand::Ref(a) => {
                let pick = |first: u32, last: u32, own: u32| {
                    if first == last {
                        Some(first)
                    } else if (first..=last).contains(&own) {
                        Some(own)
                    } else {
                        None
                    }
                };
                let cell = self.ctx.cell;
                match (
                    pick(a.first_row, a.last_row, cell.row),
                    pick(a.first_col, a.last_col, cell.col),
                ) {
                    (Some(row), Some(col)) => self.src.value(CellAddr {
                        sheet: a.sheet,
                        row,
                        col,
                    }),
                    _ => Value::Error(ErrorKind::Value),
                }
            }
        }
    }

    pub fn value(&self, e: &Expr) -> Value {
        self.deref(self.eval(e))
    }

    pub fn number(&self, e: &Expr) -> Result<f64, ErrorKind> {
        to_number(&self.value(e), self.date1904())
    }

    pub fn text(&self, e: &Expr) -> Result<String, ErrorKind> {
        to_text(&self.value(e))
    }

    pub fn boolean(&self, e: &Expr) -> Result<bool, ErrorKind> {
        to_bool(&self.value(e))
    }

    /// An optional number: `default` when absent, 0 when left empty.
    pub fn opt_number(&self, e: Option<&Expr>, default: f64) -> Result<f64, ErrorKind> {
        e.map_or(Ok(default), |e| self.number(e))
    }

    /// An optional flag: `default` when absent, FALSE when left empty.
    pub fn opt_bool(&self, e: Option<&Expr>, default: bool) -> Result<bool, ErrorKind> {
        e.map_or(Ok(default), |e| self.boolean(e))
    }

    /// Rows and columns of an area worth reading; the rest is blank.
    pub fn extent(&self, a: &Area) -> (u32, u32) {
        let (rows, cols) = self.src.used_extent(a.sheet);
        (
            a.rows().min(rows.saturating_sub(a.first_row)),
            a.cols().min(cols.saturating_sub(a.first_col)),
        )
    }

    pub fn cell(&self, addr: CellAddr) -> Value {
        if addr.row >= MAX_ROWS || addr.col >= MAX_COLS {
            return Value::Blank;
        }
        self.src.value(addr)
    }

    pub fn for_each_cell(
        &self,
        a: &Area,
        f: &mut dyn FnMut(Value) -> Result<(), ErrorKind>,
    ) -> Result<(), ErrorKind> {
        let (rows, cols) = self.extent(a);
        for r in 0..rows {
            for c in 0..cols {
                f(self.src.value(a.at(r, c)))?;
            }
        }
        Ok(())
    }

    /// Visits every value in the arguments, flagging those read from a
    /// reference: Excel treats text and booleans differently there.
    pub fn for_each(
        &self,
        args: &[Expr],
        f: &mut dyn FnMut(Value, bool) -> Result<(), ErrorKind>,
    ) -> Result<(), ErrorKind> {
        for a in args {
            if self.array {
                match Array::new(self, a)? {
                    Array::One(v) => f(v, false)?,
                    Array::Area(area) => self.for_each_cell(&area, &mut |v| f(v, true))?,
                    array => {
                        let array = [array];
                        for_each_position(self, &array, &mut |r, c, times| {
                            if times > MAX_REPEATS {
                                return Err(ErrorKind::Num);
                            }
                            let v = array[0].get(self, r, c);
                            (0..times).try_for_each(|_| f(v.clone(), true))
                        })?;
                    }
                }
                continue;
            }
            match self.eval(a) {
                Operand::Value(v) => f(v, false)?,
                Operand::Ref(area) => self.for_each_cell(&area, &mut |v| f(v, true))?,
            }
        }
        Ok(())
    }

    /// Numbers for SUM-like functions. Typed-in text and booleans are
    /// converted; in references only numbers count. Errors propagate.
    pub fn numbers(&self, args: &[Expr]) -> Result<Vec<f64>, ErrorKind> {
        let mut out = Vec::new();
        self.for_each(args, &mut |v, in_ref| {
            match v {
                Value::Number(n) => out.push(n),
                Value::Error(k) => return Err(k),
                _ if in_ref => {}
                other => out.push(to_number(&other, self.date1904())?),
            }
            Ok(())
        })?;
        Ok(out)
    }
}
