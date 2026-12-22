use super::{FnResult, num};
use crate::array::{View, common_size, for_each_position};
use crate::ast::Expr;
use crate::coerce::round15;
use crate::eval::{Eval, Operand};
use crate::value::{ErrorKind, Value};

pub fn sum(ev: &Eval, args: &[Expr]) -> FnResult {
    let mut sum = 0.0;
    if let [one] = args {
        let op = ev.operand(one);
        if let Operand::Ref(area) = &op
            && let Some(sum) = ev.shared_sum(area)
        {
            return num(sum?);
        }
        let slots = [op];
        let ev = Eval {
            slots: &slots,
            ..*ev
        };
        ev.for_each_number(&[Eval::placeholder(0)], &mut |n| sum += n)?;
    } else {
        ev.for_each_number(args, &mut |n| sum += n)?;
    }
    num(sum)
}

pub fn product(ev: &Eval, args: &[Expr]) -> FnResult {
    let v = ev.numbers(args)?;
    num(if v.is_empty() {
        0.0
    } else {
        v.iter().product()
    })
}

pub fn sumproduct(ev: &Eval, args: &[Expr]) -> FnResult {
    let views = args
        .iter()
        .map(|a| View::new(ev, a))
        .collect::<Result<Vec<_>, _>>()?;
    if views.iter().any(|v| v.size() != views[0].size()) {
        return Err(ErrorKind::Value);
    }
    let (size, distinct) = common_size(&views);
    let mut sum = 0.0;
    for_each_position(ev, size, distinct, &mut |r, c, times| {
        let mut product = times as f64;
        for v in &views {
            product *= match v.get(ev, r, c) {
                Value::Number(n) => n,
                Value::Error(k) => return Err(k),
                _ => 0.0,
            };
        }
        sum += product;
        Ok(())
    })?;
    num(sum)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Rounding {
    HalfAway,
    Away,
    Toward,
}

/// Rounds on the 15-significant-digit decimal form, so `ROUND(2.15,1)` is 2.2
/// although 2.15 is stored as 2.1499999…
pub(super) fn round_decimal(x: f64, digits: i32, mode: Rounding) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let s = format!("{:.14e}", x.abs());
    let (mantissa, exp) = s.split_once('e').unwrap_or((&s, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let ds: Vec<u64> = mantissa
        .bytes()
        .filter(u8::is_ascii_digit)
        .map(|b| u64::from(b - b'0'))
        .collect();
    let keep = exp + 1 + digits;
    if keep >= ds.len() as i32 {
        return x;
    }
    let (mut n, up) = if keep < 0 {
        (0, mode == Rounding::Away)
    } else {
        let k = keep as usize;
        let n = ds[..k].iter().fold(0, |n, d| n * 10 + d);
        let rest = &ds[k..];
        let up = match mode {
            Rounding::HalfAway => rest[0] >= 5,
            Rounding::Away => rest.iter().any(|d| *d != 0),
            Rounding::Toward => false,
        };
        (n, up)
    };
    if up {
        n += 1;
    }
    let r = if digits >= 0 {
        n as f64 / 10f64.powi(digits)
    } else {
        n as f64 * 10f64.powi(-digits)
    };
    if x < 0.0 { -r } else { r }
}

fn round_with(ev: &Eval, args: &[Expr], mode: Rounding) -> FnResult {
    let x = ev.number(&args[0])?;
    let digits = ev.number(&args[1])?.trunc().clamp(-400.0, 400.0) as i32;
    num(round_decimal(x, digits, mode))
}

pub fn round(ev: &Eval, args: &[Expr]) -> FnResult {
    round_with(ev, args, Rounding::HalfAway)
}

pub fn roundup(ev: &Eval, args: &[Expr]) -> FnResult {
    round_with(ev, args, Rounding::Away)
}

pub fn rounddown(ev: &Eval, args: &[Expr]) -> FnResult {
    round_with(ev, args, Rounding::Toward)
}

pub fn int(ev: &Eval, args: &[Expr]) -> FnResult {
    num(ev.number(&args[0])?.floor())
}

pub fn modulo(ev: &Eval, args: &[Expr]) -> FnResult {
    let n = ev.number(&args[0])?;
    let d = ev.number(&args[1])?;
    if d == 0.0 {
        return Err(ErrorKind::Div0);
    }
    num(n - d * (n / d).floor())
}

pub fn abs(ev: &Eval, args: &[Expr]) -> FnResult {
    num(ev.number(&args[0])?.abs())
}

pub fn sqrt(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.number(&args[0])?;
    if x < 0.0 {
        return Err(ErrorKind::Num);
    }
    num(x.sqrt())
}

pub fn power(ev: &Eval, args: &[Expr]) -> FnResult {
    let a = ev.number(&args[0])?;
    let b = ev.number(&args[1])?;
    num(crate::eval::power(a, b)?)
}

pub fn sign(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.number(&args[0])?;
    num(if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    })
}

pub fn mround(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.number(&args[0])?;
    let multiple = ev.number(&args[1])?;
    if x == 0.0 || multiple == 0.0 {
        return num(0.0);
    }
    if (x < 0.0) != (multiple < 0.0) {
        return Err(ErrorKind::Num);
    }
    num((x / multiple).round() * multiple)
}

/// Rounds `x / step` on its 15-digit form, so 4.2 is 6 steps of 0.7 although
/// the division gives 6.000000000000001.
fn whole_steps(x: f64, step: f64, round: fn(f64) -> f64) -> FnResult {
    if x > 0.0 && step < 0.0 {
        return Err(ErrorKind::Num);
    }
    num(round(round15(x / step)) * step + 0.0)
}

pub fn ceiling(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.number(&args[0])?;
    let step = ev.number(&args[1])?;
    if x == 0.0 || step == 0.0 {
        return num(0.0);
    }
    whole_steps(x, step, f64::ceil)
}

pub fn floor(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.number(&args[0])?;
    let step = ev.number(&args[1])?;
    if x == 0.0 {
        return num(0.0);
    }
    if step == 0.0 {
        return Err(ErrorKind::Div0);
    }
    whole_steps(x, step, f64::floor)
}

pub fn trunc(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.number(&args[0])?;
    let digits = ev.opt_number(args.get(1), 0.0)?.trunc();
    let digits = digits.clamp(-400.0, 400.0) as i32;
    num(round_decimal(x, digits, Rounding::Toward))
}

/// CEILING.MATH and FLOOR.MATH: up or down on the number line, and with a
/// mode other than 0 the other way for negative numbers.
fn to_multiple(ev: &Eval, args: &[Expr], up: bool) -> FnResult {
    let x = ev.number(&args[0])?;
    let step = ev.opt_number(args.get(1), 1.0)?.abs();
    let mode = ev.opt_number(args.get(2), 0.0)?;
    if x == 0.0 || step == 0.0 {
        return num(0.0);
    }
    let up = up != (x < 0.0 && mode != 0.0);
    whole_steps(x, step, if up { f64::ceil } else { f64::floor })
}

pub fn ceiling_math(ev: &Eval, args: &[Expr]) -> FnResult {
    to_multiple(ev, args, true)
}

pub fn floor_math(ev: &Eval, args: &[Expr]) -> FnResult {
    to_multiple(ev, args, false)
}
