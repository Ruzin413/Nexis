//! Element-by-element evaluation of the arguments of SUMPRODUCT, such as
//! `(A1:A9="x")*B1:B9`, and of functions called inside them.

use crate::ast::{BinaryOp, Expr, RefTarget, UnaryOp};
use crate::coerce::to_number;
use crate::eval::{Eval, Operand, number_value};
use crate::functions;
use crate::value::{Area, ErrorKind, Value};

/// Most cells one array expression may span once blank cells past the used
/// part of the sheet are counted together.
const MAX_CELLS: u64 = 1 << 26;
/// Most cell reads by functions that scan a range for each element, as in
/// `1/COUNTIF(A1:A9,A1:A9)`.
const MAX_READS: u64 = 500_000_000;

/// An array expression. Parts that give a single value are evaluated once.
pub(crate) enum Array<'e> {
    One(Value),
    Area(Area),
    Minus(Box<Array<'e>>),
    Percent(Box<Array<'e>>),
    Binary {
        first: Box<Array<'e>>,
        rest: Vec<(BinaryOp, Array<'e>)>,
    },
    Call {
        name: &'e str,
        /// The arguments, with placeholders for the values in `args`.
        exprs: Vec<Expr>,
        args: Vec<Arg<'e>>,
    },
}

pub(crate) enum Arg<'e> {
    Whole(Operand),
    Each(Array<'e>),
}

/// True if the expression gives several values when evaluated as an array.
fn is_array(e: &Expr) -> bool {
    match e {
        Expr::Ref(r) => match r.target {
            RefTarget::Cell(_) | RefTarget::Invalid => false,
            RefTarget::Area(a, b) => (a.row, a.col) != (b.row, b.col),
            RefTarget::Columns(..) | RefTarget::Rows(..) => true,
        },
        Expr::Range(..) => true,
        Expr::Paren(x) | Expr::Unary(_, x) | Expr::Percent(x) => is_array(x),
        Expr::Binary { first, rest } => is_array(first) || rest.iter().any(|(_, x)| is_array(x)),
        Expr::Call { name, args } => {
            functions::may_return_area(name)
                || args
                    .iter()
                    .enumerate()
                    .any(|(i, a)| functions::takes_one_value(name, i) && is_array(a))
        }
        _ => false,
    }
}

impl<'e> Array<'e> {
    pub fn new(ev: &Eval, e: &'e Expr) -> Result<Self, ErrorKind> {
        if !is_array(e) {
            return Ok(Self::from_operand(ev.eval(e)));
        }
        Ok(match e {
            Expr::Paren(x) | Expr::Unary(UnaryOp::Plus, x) => Self::new(ev, x)?,
            Expr::Unary(UnaryOp::Minus, x) => Array::Minus(Box::new(Self::new(ev, x)?)),
            Expr::Percent(x) => Array::Percent(Box::new(Self::new(ev, x)?)),
            Expr::Binary { first, rest } => Array::Binary {
                first: Box::new(Self::new(ev, first)?),
                rest: rest
                    .iter()
                    .map(|(op, x)| Ok((*op, Self::new(ev, x)?)))
                    .collect::<Result<_, ErrorKind>>()?,
            },
            Expr::Call { name, args } if !functions::may_return_area(name) => {
                let mut exprs = Vec::with_capacity(args.len());
                let mut parts = Vec::with_capacity(args.len());
                let mut reads = 0u64;
                for (i, a) in args.iter().enumerate() {
                    if *a == Expr::Missing {
                        exprs.push(Expr::Missing);
                        continue;
                    }
                    exprs.push(Eval::placeholder(parts.len()));
                    parts.push(if functions::takes_one_value(name, i) {
                        Arg::Each(Self::new(ev, a)?)
                    } else {
                        let whole = ev.eval(a);
                        if let Operand::Ref(area) = &whole {
                            let (r, c) = ev.extent(area);
                            reads += u64::from(r) * u64::from(c);
                        }
                        Arg::Whole(whole)
                    });
                }
                let call = Array::Call {
                    name,
                    exprs,
                    args: parts,
                };
                let (rows, cols) = call.extent(ev);
                if (u64::from(rows) + 1) * (u64::from(cols) + 1) * reads > MAX_READS {
                    return Err(ErrorKind::Num);
                }
                call
            }
            e => Self::from_operand(ev.eval(e)),
        })
    }

    fn from_operand(op: Operand) -> Self {
        match op {
            Operand::Value(v) => Array::One(v),
            Operand::Ref(a) => Array::Area(a),
        }
    }

    /// Combines a size over every area in the expression.
    fn largest(&self, size: &dyn Fn(&Area) -> (u32, u32)) -> (u32, u32) {
        let max = |a: (u32, u32), b: (u32, u32)| (a.0.max(b.0), a.1.max(b.1));
        match self {
            Array::One(_) => (0, 0),
            Array::Area(a) => size(a),
            Array::Minus(x) | Array::Percent(x) => x.largest(size),
            Array::Binary { first, rest } => rest
                .iter()
                .fold(first.largest(size), |m, (_, x)| max(m, x.largest(size))),
            Array::Call { args, .. } => args.iter().fold((0, 0), |m, a| match a {
                Arg::Each(x) => max(m, x.largest(size)),
                Arg::Whole(_) => m,
            }),
        }
    }

    /// Rows and columns; a single row or column repeats along the other axis.
    pub fn shape(&self) -> (u32, u32) {
        let (r, c) = self.largest(&|a| (a.rows(), a.cols()));
        (r.max(1), c.max(1))
    }

    /// Rows and columns that can hold anything but blank cells.
    pub fn extent(&self, ev: &Eval) -> (u32, u32) {
        let (rows, cols) = self.shape();
        let (r, c) = self.largest(&|a| ev.extent(a));
        (r.min(rows), c.min(cols))
    }

    pub fn get(&self, ev: &Eval, r: u32, c: u32) -> Value {
        match self {
            Array::One(v) => v.clone(),
            Array::Area(a) => {
                let r = if a.rows() == 1 { 0 } else { r };
                let c = if a.cols() == 1 { 0 } else { c };
                if r >= a.rows() || c >= a.cols() {
                    return Value::Error(ErrorKind::NA);
                }
                ev.cell(a.at(r, c))
            }
            Array::Minus(x) => match to_number(&x.get(ev, r, c), ev.date1904()) {
                Ok(n) => number_value(-n),
                Err(k) => Value::Error(k),
            },
            Array::Percent(x) => match to_number(&x.get(ev, r, c), ev.date1904()) {
                Ok(n) => number_value(n / 100.0),
                Err(k) => Value::Error(k),
            },
            Array::Binary { first, rest } => {
                rest.iter().fold(first.get(ev, r, c), |acc, (op, x)| {
                    ev.binary(*op, acc, x.get(ev, r, c))
                })
            }
            Array::Call { name, exprs, args } => {
                let slots: Vec<Operand> = args
                    .iter()
                    .map(|a| match a {
                        Arg::Whole(op) => op.clone(),
                        Arg::Each(x) => Operand::Value(x.get(ev, r, c)),
                    })
                    .collect();
                let inner = Eval {
                    slots: &slots,
                    ..*ev
                };
                inner.deref(functions::call(&inner, name, exprs))
            }
        }
    }
}

/// Visits every element position of arrays of one shape. Positions past the
/// used part of the sheet are visited once, with how often they repeat.
pub(crate) fn for_each_position(
    ev: &Eval,
    arrays: &[Array],
    f: &mut dyn FnMut(u32, u32, u64) -> Result<(), ErrorKind>,
) -> Result<(), ErrorKind> {
    let (mut rows, mut cols, mut used_rows, mut used_cols) = (1, 1, 0, 0);
    for a in arrays {
        let (r, c) = a.shape();
        let (ur, uc) = a.extent(ev);
        (rows, cols) = (r.max(rows), c.max(cols));
        (used_rows, used_cols) = (ur.max(used_rows), uc.max(used_cols));
    }
    if (u64::from(used_rows) + 1) * (u64::from(used_cols) + 1) > MAX_CELLS {
        return Err(ErrorKind::Num);
    }
    let axis = |used: u32, len: u32| {
        let rest = (len > used).then(|| (len - 1, u64::from(len - used)));
        (0..used).map(|i| (i, 1)).chain(rest)
    };
    for (r, times_r) in axis(used_rows, rows) {
        for (c, times_c) in axis(used_cols, cols) {
            f(r, c, times_r * times_c)?;
        }
    }
    Ok(())
}
