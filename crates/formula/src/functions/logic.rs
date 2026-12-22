use super::{FnResult, branch, val};
use crate::ast::Expr;
use crate::coerce::{compare, to_bool};
use crate::eval::{Eval, From, Operand};
use crate::value::{ErrorKind, Value};

pub fn if_(ev: &Eval, args: &[Expr]) -> FnResult {
    if ev.boolean(&args[0])? {
        branch(ev, &args[1])
    } else {
        match args.get(2) {
            Some(e) => branch(ev, e),
            None => val(false),
        }
    }
}

pub fn ifs(ev: &Eval, args: &[Expr]) -> FnResult {
    if !args.len().is_multiple_of(2) {
        return Err(ErrorKind::Value);
    }
    for pair in args.chunks(2) {
        if ev.boolean(&pair[0])? {
            return branch(ev, &pair[1]);
        }
    }
    Err(ErrorKind::NA)
}

fn if_error_kind(ev: &Eval, args: &[Expr], catches: fn(ErrorKind) -> bool) -> FnResult {
    let op = ev.eval(&args[0]);
    let v = ev.deref(op.clone());
    match v {
        Value::Error(k) if catches(k) => branch(ev, &args[1]),
        _ if op.is_many() && ev.array => Ok(op),
        _ => Ok(Operand::Value(v)),
    }
}

pub fn iferror(ev: &Eval, args: &[Expr]) -> FnResult {
    if_error_kind(ev, args, |_| true)
}

pub fn ifna(ev: &Eval, args: &[Expr]) -> FnResult {
    if_error_kind(ev, args, |k| k == ErrorKind::NA)
}

fn fold_logical(ev: &Eval, args: &[Expr], and: bool) -> FnResult {
    let mut seen = false;
    let mut acc = and;
    ev.for_each(args, &mut |v, from| {
        let b = match v {
            Value::Bool(b) => b,
            Value::Number(n) => n != 0.0,
            Value::Error(k) => return Err(k),
            _ if from != From::Typed => return Ok(()),
            Value::Blank => false,
            Value::Text(t) if t.eq_ignore_ascii_case("TRUE") => true,
            Value::Text(t) if t.eq_ignore_ascii_case("FALSE") => false,
            Value::Text(_) => return Err(ErrorKind::Value),
        };
        seen = true;
        acc = if and { acc && b } else { acc || b };
        Ok(())
    })?;
    if seen {
        val(acc)
    } else {
        Err(ErrorKind::Value)
    }
}

pub fn and(ev: &Eval, args: &[Expr]) -> FnResult {
    fold_logical(ev, args, true)
}

pub fn or(ev: &Eval, args: &[Expr]) -> FnResult {
    fold_logical(ev, args, false)
}

/// TRUE if an odd number of the values are.
pub fn xor(ev: &Eval, args: &[Expr]) -> FnResult {
    let mut found = None;
    ev.for_each(args, &mut |v, from| {
        let is = match v {
            Value::Error(k) => return Err(k),
            Value::Blank | Value::Text(_) if from != From::Typed => return Ok(()),
            v => to_bool(&v)?,
        };
        found = Some(found.unwrap_or(false) != is);
        Ok(())
    })?;
    val(found.ok_or(ErrorKind::Value)?)
}

pub fn not(ev: &Eval, args: &[Expr]) -> FnResult {
    val(!ev.boolean(&args[0])?)
}

pub fn switch(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.value(&args[0]);
    if let Value::Error(k) = x {
        return Err(k);
    }
    let cases = &args[1..];
    let mut i = 0;
    while i + 1 < cases.len() {
        let v = ev.value(&cases[i]);
        if let Value::Error(k) = v {
            return Err(k);
        }
        if compare(&x, &v).is_eq() {
            return branch(ev, &cases[i + 1]);
        }
        i += 2;
    }
    match cases.get(i) {
        Some(default) => branch(ev, default),
        None => Err(ErrorKind::NA),
    }
}

pub fn true_(_: &Eval, _: &[Expr]) -> FnResult {
    val(true)
}

pub fn false_(_: &Eval, _: &[Expr]) -> FnResult {
    val(false)
}
