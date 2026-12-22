//! LET, LAMBDA and the functions that take a LAMBDA.

use std::rc::Rc;

use super::{FnResult, find};
use crate::array::{Array, View, common_size};
use crate::ast::Expr;
use crate::coerce::text_eq;
use crate::eval::{Binding, Env, Eval, Lambda, Operand, variable_name};
use crate::value::{Area, ErrorKind, MAX_COLS, MAX_ROWS, Value};

/// The name a variable is given, which must not look like a reference.
fn variable(e: &Expr) -> Result<Rc<str>, ErrorKind> {
    match e {
        Expr::Name(n) if !n.contains('!') => Ok(variable_name(n).into()),
        _ => Err(ErrorKind::Value),
    }
}

fn bind(env: Env, name: Rc<str>, value: Operand) -> Env {
    Some(Rc::new(Binding {
        name,
        value,
        parent: env,
    }))
}

pub fn let_(ev: &Eval, args: &[Expr]) -> FnResult {
    if args.len().is_multiple_of(2) {
        return Err(ErrorKind::Value);
    }
    let (last, pairs) = args.split_last().ok_or(ErrorKind::Value)?;
    let mut env = ev.env.clone();
    let mut names: Vec<Rc<str>> = Vec::with_capacity(pairs.len() / 2);
    for pair in pairs.chunks(2) {
        let name = variable(&pair[0])?;
        if names.iter().any(|n| text_eq(n, &name)) {
            return Err(ErrorKind::Value);
        }
        names.push(name.clone());
        let value = Eval { env: &env, ..*ev }.operand(&pair[1]);
        env = bind(env, name, value);
    }
    Ok(Eval { env: &env, ..*ev }.eval(last))
}

fn parts(e: &Expr) -> u64 {
    1 + match e {
        Expr::Paren(x) | Expr::Unary(_, x) | Expr::Percent(x) => parts(x),
        Expr::Binary { first, rest } => {
            parts(first) + rest.iter().map(|(_, x)| parts(x)).sum::<u64>()
        }
        Expr::Range(a, b) => parts(a) + parts(b),
        Expr::Call { args, .. } => args.iter().map(parts).sum(),
        _ => 0,
    }
}

pub fn lambda(ev: &Eval, args: &[Expr]) -> FnResult {
    let (body, params) = args.split_last().ok_or(ErrorKind::Value)?;
    if params.len() > 253 {
        return Err(ErrorKind::Value);
    }
    let params = params.iter().map(variable).collect::<Result<Vec<_>, _>>()?;
    // The body is copied, so a function outlives the text it is written in.
    ev.charge(parts(body))?;
    Ok(Operand::Lambda(Rc::new(Lambda {
        params,
        body: body.clone(),
        env: ev.env.clone(),
        in_name: ev.in_name,
    })))
}

fn apply(ev: &Eval, f: &Lambda, args: Vec<Operand>) -> FnResult {
    if args.len() != f.params.len() {
        return Err(ErrorKind::Value);
    }
    let mut env = f.env.clone();
    for (name, value) in f.params.iter().zip(args) {
        env = bind(env, name.clone(), value);
    }
    let result = Eval {
        array: true,
        slots: &[],
        env: &env,
        in_name: f.in_name,
        ..*ev
    }
    .eval(&f.body);
    match result {
        Operand::Value(Value::Error(k)) => Err(k),
        op => Ok(op),
    }
}

/// Calls a function with arguments as written.
pub fn call(ev: &Eval, f: &Lambda, args: &[Expr]) -> FnResult {
    if args.len() != f.params.len() {
        return Err(ErrorKind::Value);
    }
    apply(ev, f, args.iter().map(|a| ev.operand(a)).collect())
}

/// `LAMBDA(x,x+1)(5)`.
pub fn apply_call(ev: &Eval, args: &[Expr]) -> FnResult {
    match ev.operand(&args[0]) {
        Operand::Lambda(f) => call(ev, &f, &args[1..]),
        Operand::Value(Value::Error(k)) => Err(k),
        _ => Err(ErrorKind::Ref),
    }
}

/// The function argument of MAP and its kin. The bare name of a built-in
/// function, as in `BYROW(A1:C9,SUM)`, stands for a LAMBDA that calls it.
fn function(ev: &Eval, e: &Expr, params: usize) -> Result<Rc<Lambda>, ErrorKind> {
    if let Expr::Name(n) = e
        && ev.variable(n).is_none()
        && find(n).is_some()
    {
        let names: Vec<Rc<str>> = (0..params).map(|i| format!("p{i}_").into()).collect();
        return Ok(Rc::new(Lambda {
            body: Expr::Call {
                name: n.to_ascii_uppercase(),
                args: names.iter().map(|n| Expr::Name(n.to_string())).collect(),
            },
            params: names,
            env: None,
            in_name: false,
        }));
    }
    match ev.operand(e) {
        Operand::Lambda(f) if f.params.len() == params => Ok(f),
        Operand::Value(Value::Error(k)) => Err(k),
        _ => Err(ErrorKind::Value),
    }
}

/// Calls a function whose result must be one value.
fn one(ev: &Eval, f: &Lambda, args: Vec<Operand>) -> Result<Value, ErrorKind> {
    Ok(match apply(ev, f, args) {
        Err(k) => Value::Error(k),
        Ok(op) if op.is_many() || matches!(op, Operand::Lambda(_)) => Value::Error(ErrorKind::Calc),
        Ok(op) => ev.deref(op),
    })
}

/// One position of a view, as a reference if the view is a range.
fn element(ev: &Eval, v: &View, r: u32, c: u32) -> Operand {
    match v {
        View::Area(a, _) if r < a.rows() && c < a.cols() => Operand::Ref(Area::cell(a.at(r, c))),
        v => Operand::Value(v.get(ev, r, c)),
    }
}

pub fn map(ev: &Eval, args: &[Expr]) -> FnResult {
    let (last, arrays) = args.split_last().ok_or(ErrorKind::Value)?;
    let f = function(ev, last, arrays.len())?;
    let views = arrays
        .iter()
        .map(|a| View::new(ev, a))
        .collect::<Result<Vec<_>, _>>()?;
    let (size, _) = common_size(&views);
    Ok(Array::full(ev, size, &mut |r, c| {
        let values = views
            .iter()
            .map(|v| {
                let r = if v.rows() == 1 { 0 } else { r };
                let c = if v.cols() == 1 { 0 } else { c };
                element(ev, v, r, c)
            })
            .collect();
        one(ev, &f, values)
    })?
    .operand())
}

pub fn reduce(ev: &Eval, args: &[Expr]) -> FnResult {
    let data = View::new(ev, &args[1])?;
    let f = function(ev, &args[2], 2)?;
    let mut acc = match &args[0] {
        Expr::Missing => None,
        e => Some(ev.operand(e)),
    };
    let (rows, cols) = data.size();
    for r in 0..rows {
        for c in 0..cols {
            let v = element(ev, &data, r, c);
            acc = Some(match acc {
                None => v,
                Some(acc) => match apply(ev, &f, vec![acc, v]) {
                    // Functions in functions could nest without a limit.
                    Ok(Operand::Lambda(_)) => return Err(ErrorKind::Calc),
                    Ok(op) => op,
                    Err(k) => Operand::Value(Value::Error(k)),
                },
            });
            ev.charge(1)?;
        }
    }
    acc.ok_or(ErrorKind::Calc)
}

pub fn scan(ev: &Eval, args: &[Expr]) -> FnResult {
    let data = View::new(ev, &args[1])?;
    let f = function(ev, &args[2], 2)?;
    let mut acc = match &args[0] {
        Expr::Missing => None,
        e => Some(ev.value(e)),
    };
    Ok(Array::full(ev, data.size(), &mut |r, c| {
        let v = element(ev, &data, r, c);
        let next = match acc.take() {
            None => ev.deref(v),
            Some(acc) => one(ev, &f, vec![Operand::Value(acc), v])?,
        };
        acc = Some(next.clone());
        Ok(next)
    })?
    .operand())
}

pub fn makearray(ev: &Eval, args: &[Expr]) -> FnResult {
    let rows = ev.number(&args[0])?.trunc();
    let cols = ev.number(&args[1])?.trunc();
    if !(1.0..=f64::from(MAX_ROWS)).contains(&rows) || !(1.0..=f64::from(MAX_COLS)).contains(&cols)
    {
        return Err(ErrorKind::Value);
    }
    let f = function(ev, &args[2], 2)?;
    let number = |i: u32| Operand::Value(Value::Number(f64::from(i) + 1.0));
    Ok(Array::full(ev, (rows as u32, cols as u32), &mut |r, c| {
        one(ev, &f, vec![number(r), number(c)])
    })?
    .operand())
}

fn by_line(ev: &Eval, args: &[Expr], by_row: bool) -> FnResult {
    let data = View::new(ev, &args[0])?;
    let f = function(ev, &args[1], 1)?;
    let (rows, cols) = data.size();
    let size = if by_row { (rows, 1) } else { (1, cols) };
    Ok(Array::full(ev, size, &mut |r, c| {
        let line = if by_row { (1, cols) } else { (rows, 1) };
        let line = data.part(ev, (r, c), line)?;
        one(ev, &f, vec![line])
    })?
    .operand())
}

pub fn byrow(ev: &Eval, args: &[Expr]) -> FnResult {
    by_line(ev, args, true)
}

pub fn bycol(ev: &Eval, args: &[Expr]) -> FnResult {
    by_line(ev, args, false)
}
