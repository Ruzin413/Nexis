use super::{FnResult, num, val};
use crate::array::{Array, View, combine};
use crate::ast::Expr;
use crate::eval::{Eval, Operand};
use crate::value::{Area, CellAddr, ErrorKind, Value, column_name};

pub fn isblank(ev: &Eval, args: &[Expr]) -> FnResult {
    val(matches!(ev.value(&args[0]), Value::Blank))
}

pub fn isnumber(ev: &Eval, args: &[Expr]) -> FnResult {
    val(matches!(ev.value(&args[0]), Value::Number(_)))
}

pub fn istext(ev: &Eval, args: &[Expr]) -> FnResult {
    val(matches!(ev.value(&args[0]), Value::Text(_)))
}

pub fn iserror(ev: &Eval, args: &[Expr]) -> FnResult {
    val(matches!(ev.value(&args[0]), Value::Error(_)))
}

pub fn iserr(ev: &Eval, args: &[Expr]) -> FnResult {
    val(matches!(ev.value(&args[0]), Value::Error(k) if k != ErrorKind::NA))
}

pub fn isna(ev: &Eval, args: &[Expr]) -> FnResult {
    val(ev.value(&args[0]) == Value::Error(ErrorKind::NA))
}

pub fn islogical(ev: &Eval, args: &[Expr]) -> FnResult {
    val(matches!(ev.value(&args[0]), Value::Bool(_)))
}

pub fn isnontext(ev: &Eval, args: &[Expr]) -> FnResult {
    val(!matches!(ev.value(&args[0]), Value::Text(_)))
}

pub fn isref(ev: &Eval, args: &[Expr]) -> FnResult {
    val(matches!(ev.operand(&args[0]), Operand::Ref(_)))
}

/// The first value of a range; an array stays whole.
fn first(ev: &Eval, e: &Expr) -> Operand {
    match ev.operand(e) {
        Operand::Ref(a) => Operand::Value(ev.cell(a.at(0, 0))),
        op => op,
    }
}

/// N and T keep one kind of value and replace the others.
fn keep(ev: &Eval, e: &Expr, f: &dyn Fn(Value) -> Value) -> FnResult {
    let v = [View::of(ev, first(ev, e))];
    if let View::One(v) = &v[0] {
        return Ok(Operand::Value(f(v.clone())));
    }
    let array = combine(ev, &v, &mut |r, c| Ok(f(v[0].get(ev, r, c))))?;
    Ok(array.operand())
}

pub fn n(ev: &Eval, args: &[Expr]) -> FnResult {
    keep(ev, &args[0], &|v| match v {
        Value::Number(_) | Value::Error(_) => v,
        Value::Bool(true) => Value::Number(1.0),
        _ => Value::Number(0.0),
    })
}

pub fn t(ev: &Eval, args: &[Expr]) -> FnResult {
    keep(ev, &args[0], &|v| match v {
        Value::Text(_) | Value::Error(_) => v,
        _ => Value::Text(String::new()),
    })
}

pub fn error_type(ev: &Eval, args: &[Expr]) -> FnResult {
    let Value::Error(k) = ev.value(&args[0]) else {
        return Err(ErrorKind::NA);
    };
    num(match k {
        ErrorKind::Null => 1.0,
        ErrorKind::Div0 => 2.0,
        ErrorKind::Value => 3.0,
        ErrorKind::Ref => 4.0,
        ErrorKind::Name => 5.0,
        ErrorKind::Num => 6.0,
        ErrorKind::NA => 7.0,
        ErrorKind::GettingData => 8.0,
        ErrorKind::Spill => 9.0,
        ErrorKind::Calc => 14.0,
    })
}

pub fn type_(ev: &Eval, args: &[Expr]) -> FnResult {
    let op = ev.operand(&args[0]);
    num(if op.is_many() {
        64.0
    } else {
        match first(ev, &args[0]) {
            Operand::Lambda(_) => 128.0,
            Operand::Value(Value::Text(_)) => 2.0,
            Operand::Value(Value::Bool(_)) => 4.0,
            Operand::Value(Value::Error(_)) => 16.0,
            _ => 1.0,
        }
    })
}

pub fn na(_: &Eval, _: &[Expr]) -> FnResult {
    Err(ErrorKind::NA)
}

/// The cells an argument refers to; anything but a reference is an error.
fn reference(ev: &Eval, e: &Expr) -> Result<Area, ErrorKind> {
    match ev.operand(e) {
        Operand::Ref(a) => Ok(a),
        Operand::Value(Value::Error(k)) => Err(k),
        _ => Err(ErrorKind::Value),
    }
}

/// Asks something about the formula of each cell of a range, or only of the
/// first where one value is wanted.
fn ask(ev: &Eval, e: &Expr, f: &dyn Fn(Option<String>) -> Value) -> FnResult {
    let area = reference(ev, e)?;
    let one = |c: CellAddr| {
        let text = ev.src.formula_text(c);
        f(text.or_else(|| ev.state.formulas.text(c)))
    };
    if !ev.array || area.count() == 1 {
        return Ok(Operand::Value(one(area.at(0, 0))));
    }
    let size = (area.rows(), area.cols());
    let array = Array::full(ev, size, &mut |r, c| Ok(one(area.at(r, c))))?;
    Ok(array.operand())
}

pub fn isformula(ev: &Eval, args: &[Expr]) -> FnResult {
    ask(ev, &args[0], &|text| Value::Bool(text.is_some()))
}

pub fn formulatext(ev: &Eval, args: &[Expr]) -> FnResult {
    ask(ev, &args[0], &|text| {
        text.map_or(Value::Error(ErrorKind::NA), Value::Text)
    })
}

/// True if CELL needs only the position of the reference for this answer.
pub(crate) fn cell_uses_position(kind: &str) -> bool {
    let kinds = ["address", "col", "row"];
    kinds.iter().any(|k| k.eq_ignore_ascii_case(kind))
}

/// CELL for what the engine knows; formats, widths and file names are not
/// among it and give `#N/A`.
pub fn cell(ev: &Eval, args: &[Expr]) -> FnResult {
    let kind = ev.text(&args[0])?.to_lowercase();
    let at = match args.get(1) {
        Some(e) => reference(ev, e)?.at(0, 0),
        None => ev.ctx.cell,
    };
    match kind.as_str() {
        "address" => val(format!("${}${}", column_name(at.col), at.row + 1)),
        "col" => num(f64::from(at.col) + 1.0),
        "row" => num(f64::from(at.row) + 1.0),
        "contents" => Ok(Operand::Value(ev.cell(at))),
        "type" => val(match ev.cell(at) {
            Value::Blank => "b",
            Value::Text(_) => "l",
            _ => "v",
        }),
        "color" | "filename" | "format" | "parentheses" | "prefix" | "protect" | "width" => {
            Err(ErrorKind::NA)
        }
        _ => Err(ErrorKind::Value),
    }
}

pub fn info(ev: &Eval, args: &[Expr]) -> FnResult {
    match ev.text(&args[0])?.to_lowercase().as_str() {
        "recalc" => val("Automatic"),
        "system" => val("pcdos"),
        "directory" | "numfile" | "origin" | "osversion" | "release" => Err(ErrorKind::NA),
        _ => Err(ErrorKind::Value),
    }
}
