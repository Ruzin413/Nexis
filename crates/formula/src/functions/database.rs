//! DSUM and its kin: totals of the rows of a list that meet the conditions
//! written in other cells. Advanced Filter reads conditions the same way.

use super::criteria::Criterion;
use super::stats::variance;
use super::{Def, FnResult, num, whole};
use crate::ast::Expr;
use crate::coerce::{text_eq, to_bool, to_text};
use crate::eval::{CellSource, Eval, EvalContext, NoFormulas, Operand, State};
use crate::parser::parse;
use crate::value::{Area, CellAddr, ErrorKind, Value};

pub(super) static DEFS: &[Def] = &[
    whole("DSUM", 3, 3, dsum),
    whole("DCOUNT", 3, 3, dcount),
    whole("DCOUNTA", 3, 3, dcounta),
    whole("DAVERAGE", 3, 3, daverage),
    whole("DGET", 3, 3, dget),
    whole("DMAX", 3, 3, dmax),
    whole("DMIN", 3, 3, dmin),
    whole("DPRODUCT", 3, 3, dproduct),
    whole("DSTDEV", 3, 3, dstdev),
    whole("DSTDEVP", 3, 3, dstdevp),
    whole("DVAR", 3, 3, dvar),
    whole("DVARP", 3, 3, dvarp),
];

/// Rows of conditions one criteria range can have.
const MOST_ROWS: u32 = 10_000;

enum Test {
    /// The cell in this column of the list.
    Cell(u32, Criterion),
    /// A plain value under a heading that the list has not.
    Same(bool),
    /// A formula written for the first row of the list.
    Formula(CellAddr, Expr),
}

/// Conditions of which one row has to hold, with all that is in it.
struct Conditions(Vec<Vec<Test>>);

fn heading(ev: &Eval, list: &Area, title: &Value) -> Option<u32> {
    let title = to_text(title).ok().filter(|t| !t.is_empty())?;
    let cols = ev.extent(list).1;
    (0..cols).find(|c| {
        let cell = ev.cell(list.at(0, *c));
        cell != Value::Blank && to_text(&cell).is_ok_and(|t| text_eq(&t, &title))
    })
}

impl Conditions {
    fn read(ev: &Eval, list: &Area, criteria: &Area) -> Result<Self, ErrorKind> {
        if criteria.rows() < 2 {
            return Err(ErrorKind::Value);
        }
        let (rows, cols) = ev.extent(criteria);
        // Blank rows past the used part hold for every row.
        let open = criteria.rows() > rows.max(1);
        let rows = rows.min(MOST_ROWS);
        ev.charge(u64::from(rows) * u64::from(cols))?;
        let heads: Vec<Option<u32>> = (0..cols)
            .map(|c| heading(ev, list, &ev.cell(criteria.at(0, c))))
            .collect();
        let mut out = Vec::new();
        for r in 1..rows {
            let mut tests = Vec::new();
            for (c, head) in (0..cols).zip(&heads) {
                let at = criteria.at(r, c);
                let value = ev.cell(at);
                if value == Value::Blank {
                    continue;
                }
                if let Some(head) = head {
                    let criterion = Criterion::in_cell(&value, ev.date1904());
                    tests.push(Test::Cell(*head, criterion));
                    continue;
                }
                let formula = ev.src.formula_text(at);
                let formula = formula.or_else(|| ev.state.formulas.text(at));
                tests.push(match formula.and_then(|f| parse(&f).ok()) {
                    Some(expr) => Test::Formula(at, expr),
                    None => Test::Same(to_bool(&value).unwrap_or(false)),
                });
            }
            out.push(tests);
        }
        if open || out.is_empty() {
            out.push(Vec::new());
        }
        if out.iter().any(Vec::is_empty) {
            out = vec![Vec::new()];
        }
        Ok(Conditions(out))
    }

    fn hold(&self, ev: &Eval, list: &Area, row: u32) -> bool {
        self.0.iter().any(|tests| {
            tests.iter().all(|t| match t {
                Test::Cell(col, criterion) => criterion.matches(&ev.cell(list.at(row, *col))),
                Test::Same(yes) => *yes,
                Test::Formula(at, expr) => {
                    // As a name does, the formula moves with the row.
                    let ctx = EvalContext {
                        cell: CellAddr::new(at.sheet, row - 1, 0),
                        ..*ev.ctx
                    };
                    let moved = Eval {
                        ctx: &ctx,
                        in_name: true,
                        array: false,
                        slots: &[],
                        env: &None,
                        ..*ev
                    };
                    to_bool(&moved.value(expr)).unwrap_or(false)
                }
            })
        })
    }

    /// Calls `found` with each row that meets the conditions, counted from
    /// the heading.
    fn each(
        &self,
        ev: &Eval,
        list: &Area,
        found: &mut dyn FnMut(u32) -> Result<(), ErrorKind>,
    ) -> Result<(), ErrorKind> {
        let rows = ev.extent(list).0;
        let tests: usize = self.0.iter().map(Vec::len).sum();
        for row in 1..rows {
            ev.charge(tests as u64 + 1)?;
            if self.hold(ev, list, row) {
                found(row)?;
            }
        }
        Ok(())
    }
}

/// The rows of `list` that meet the conditions in `criteria`, both with a row
/// of headings. Rows are counted from the heading, which is 0.
pub fn rows_that_meet(
    list: Area,
    criteria: Area,
    source: &dyn CellSource,
    ctx: &EvalContext,
) -> Result<Vec<u32>, ErrorKind> {
    let state = State::new(&NoFormulas, None);
    let ev = Eval::new(source, ctx, &state, false);
    let conditions = Conditions::read(&ev, &list, &criteria)?;
    let mut out = Vec::new();
    conditions.each(&ev, &list, &mut |row| {
        out.push(row);
        Ok(())
    })?;
    Ok(out)
}

fn area(ev: &Eval, e: &Expr) -> Result<Area, ErrorKind> {
    match ev.operand(e) {
        Operand::Ref(a) => Ok(a),
        Operand::Value(Value::Error(k)) => Err(k),
        _ => Err(ErrorKind::Value),
    }
}

/// The values of the field in the rows that count, and how many rows do.
fn values(ev: &Eval, args: &[Expr]) -> Result<(Vec<Value>, u32), ErrorKind> {
    let list = area(ev, &args[0])?;
    let field = match &args[1] {
        Expr::Missing => None,
        e => match ev.value(e) {
            Value::Error(k) => return Err(k),
            Value::Blank => None,
            Value::Number(n) if n >= 1.0 && n.trunc() <= f64::from(list.cols()) => {
                Some(n as u32 - 1)
            }
            v @ Value::Text(_) => Some(heading(ev, &list, &v).ok_or(ErrorKind::Value)?),
            _ => return Err(ErrorKind::Value),
        },
    };
    let conditions = Conditions::read(ev, &list, &area(ev, &args[2])?)?;
    let (mut out, mut rows) = (Vec::new(), 0);
    conditions.each(ev, &list, &mut |row| {
        rows += 1;
        if let Some(col) = field {
            match ev.cell(list.at(row, col)) {
                Value::Blank => {}
                v => out.push(v),
            }
        }
        Ok(())
    })?;
    match (field, rows) {
        // Only a count can do without a field.
        (None, _) => Ok((Vec::new(), rows)),
        _ => Ok((out, rows)),
    }
}

fn numbers(ev: &Eval, args: &[Expr]) -> Result<Vec<f64>, ErrorKind> {
    if matches!(args[1], Expr::Missing) {
        return Err(ErrorKind::Value);
    }
    let mut out = Vec::new();
    for v in values(ev, args)?.0 {
        match v {
            Value::Number(n) => out.push(n),
            Value::Error(k) => return Err(k),
            _ => {}
        }
    }
    Ok(out)
}

fn dsum(ev: &Eval, args: &[Expr]) -> FnResult {
    num(numbers(ev, args)?.iter().sum())
}

fn dcount(ev: &Eval, args: &[Expr]) -> FnResult {
    let (values, rows) = values(ev, args)?;
    if matches!(args[1], Expr::Missing) {
        return num(f64::from(rows));
    }
    let numbers = values.iter().filter(|v| matches!(v, Value::Number(_)));
    num(numbers.count() as f64)
}

fn dcounta(ev: &Eval, args: &[Expr]) -> FnResult {
    let (values, rows) = values(ev, args)?;
    num(match args[1] {
        Expr::Missing => f64::from(rows),
        _ => values.len() as f64,
    })
}

fn daverage(ev: &Eval, args: &[Expr]) -> FnResult {
    let v = numbers(ev, args)?;
    if v.is_empty() {
        return Err(ErrorKind::Div0);
    }
    num(v.iter().sum::<f64>() / v.len() as f64)
}

fn dget(ev: &Eval, args: &[Expr]) -> FnResult {
    let (mut values, rows) = values(ev, args)?;
    match (rows, values.pop()) {
        (0, _) | (1, None) => Err(ErrorKind::Value),
        (1, Some(v)) => Ok(Operand::Value(v)),
        _ => Err(ErrorKind::Num),
    }
}

fn dmax(ev: &Eval, args: &[Expr]) -> FnResult {
    let v = numbers(ev, args)?;
    num(v.into_iter().reduce(f64::max).unwrap_or(0.0))
}

fn dmin(ev: &Eval, args: &[Expr]) -> FnResult {
    let v = numbers(ev, args)?;
    num(v.into_iter().reduce(f64::min).unwrap_or(0.0))
}

fn dproduct(ev: &Eval, args: &[Expr]) -> FnResult {
    let v = numbers(ev, args)?;
    num(v.into_iter().reduce(|a, b| a * b).unwrap_or(0.0))
}

fn dvar(ev: &Eval, args: &[Expr]) -> FnResult {
    num(variance(&numbers(ev, args)?, true)?)
}

fn dvarp(ev: &Eval, args: &[Expr]) -> FnResult {
    num(variance(&numbers(ev, args)?, false)?)
}

fn dstdev(ev: &Eval, args: &[Expr]) -> FnResult {
    num(variance(&numbers(ev, args)?, true)?.sqrt())
}

fn dstdevp(ev: &Eval, args: &[Expr]) -> FnResult {
    num(variance(&numbers(ev, args)?, false)?.sqrt())
}
