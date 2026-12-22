use super::{FnResult, val};
use crate::ast::Expr;
use crate::eval::Eval;
use crate::value::{ErrorKind, Value};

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

pub fn na(_: &Eval, _: &[Expr]) -> FnResult {
    Err(ErrorKind::NA)
}
