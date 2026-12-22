//! Powers, logarithms and angles; whole numbers and the ways to write them.

use super::{FnResult, num, val};
use crate::ast::Expr;
use crate::coerce::{check_text, to_number};
use crate::eval::{Eval, From};
use crate::value::{ErrorKind, Value};

/// Largest whole number Excel's integer functions take, 2^53.
const MAX_WHOLE: f64 = 9_007_199_254_740_992.0;
/// Angles from here on give `#NUM!`, 2^27.
const MAX_ANGLE: f64 = 134_217_728.0;

fn one(ev: &Eval, args: &[Expr], f: impl Fn(f64) -> f64) -> FnResult {
    // What is outside the domain of `f` gives NaN, which becomes #NUM!.
    num(f(ev.number(&args[0])?))
}

pub fn pi(_: &Eval, _: &[Expr]) -> FnResult {
    num(std::f64::consts::PI)
}

pub fn exp(ev: &Eval, args: &[Expr]) -> FnResult {
    one(ev, args, f64::exp)
}

pub fn ln(ev: &Eval, args: &[Expr]) -> FnResult {
    one(ev, args, f64::ln)
}

pub fn log10(ev: &Eval, args: &[Expr]) -> FnResult {
    one(ev, args, f64::log10)
}

pub fn log(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.number(&args[0])?;
    let base = ev.opt_number(args.get(1), 10.0)?;
    if x <= 0.0 || base <= 0.0 {
        return Err(ErrorKind::Num);
    }
    if base == 1.0 {
        return Err(ErrorKind::Div0);
    }
    num(if base == 10.0 {
        x.log10()
    } else if base == 2.0 {
        x.log2()
    } else {
        x.ln() / base.ln()
    })
}

fn of_angle(ev: &Eval, args: &[Expr], f: fn(f64) -> f64) -> FnResult {
    one(
        ev,
        args,
        |x| {
            if x.abs() < MAX_ANGLE { f(x) } else { f64::NAN }
        },
    )
}

pub fn sin(ev: &Eval, args: &[Expr]) -> FnResult {
    of_angle(ev, args, f64::sin)
}

pub fn cos(ev: &Eval, args: &[Expr]) -> FnResult {
    of_angle(ev, args, f64::cos)
}

pub fn tan(ev: &Eval, args: &[Expr]) -> FnResult {
    of_angle(ev, args, f64::tan)
}

pub fn asin(ev: &Eval, args: &[Expr]) -> FnResult {
    one(ev, args, f64::asin)
}

pub fn acos(ev: &Eval, args: &[Expr]) -> FnResult {
    one(ev, args, f64::acos)
}

pub fn atan(ev: &Eval, args: &[Expr]) -> FnResult {
    one(ev, args, f64::atan)
}

pub fn atan2(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.number(&args[0])?;
    let y = ev.number(&args[1])?;
    if x == 0.0 && y == 0.0 {
        return Err(ErrorKind::Div0);
    }
    num(y.atan2(x))
}

pub fn sinh(ev: &Eval, args: &[Expr]) -> FnResult {
    one(ev, args, f64::sinh)
}

pub fn cosh(ev: &Eval, args: &[Expr]) -> FnResult {
    one(ev, args, f64::cosh)
}

pub fn tanh(ev: &Eval, args: &[Expr]) -> FnResult {
    one(ev, args, f64::tanh)
}

pub fn degrees(ev: &Eval, args: &[Expr]) -> FnResult {
    one(ev, args, f64::to_degrees)
}

pub fn radians(ev: &Eval, args: &[Expr]) -> FnResult {
    one(ev, args, f64::to_radians)
}

/// The next even number away from zero.
fn to_even(x: f64) -> f64 {
    ((x.abs() / 2.0).ceil() * 2.0).copysign(x) + 0.0
}

pub fn even(ev: &Eval, args: &[Expr]) -> FnResult {
    one(ev, args, to_even)
}

pub fn odd(ev: &Eval, args: &[Expr]) -> FnResult {
    one(ev, args, |x| {
        if x == 0.0 {
            return 1.0;
        }
        let size = (((x.abs() - 1.0) / 2.0).ceil() * 2.0 + 1.0).max(1.0);
        size.copysign(x)
    })
}

/// A number for the functions that came from an add-in: no booleans, and a
/// blank only where `blank` is given.
fn strict(ev: &Eval, v: &Value, blank: Option<f64>) -> Result<f64, ErrorKind> {
    match v {
        Value::Bool(_) => Err(ErrorKind::Value),
        Value::Blank => blank.ok_or(ErrorKind::Value),
        v => to_number(v, ev.date1904()),
    }
}

fn is_even(ev: &Eval, args: &[Expr]) -> Result<bool, ErrorKind> {
    let x = strict(ev, &ev.value(&args[0]), Some(0.0))?;
    Ok(x.trunc() % 2.0 == 0.0)
}

pub fn iseven(ev: &Eval, args: &[Expr]) -> FnResult {
    val(is_even(ev, args)?)
}

pub fn isodd(ev: &Eval, args: &[Expr]) -> FnResult {
    val(!is_even(ev, args)?)
}

pub fn quotient(ev: &Eval, args: &[Expr]) -> FnResult {
    let a = strict(ev, &ev.value(&args[0]), Some(0.0))?;
    let b = strict(ev, &ev.value(&args[1]), Some(0.0))?;
    if b == 0.0 {
        return Err(ErrorKind::Div0);
    }
    num((a / b).trunc() + 0.0)
}

pub fn sumsq(ev: &Eval, args: &[Expr]) -> FnResult {
    num(ev.numbers(args)?.iter().map(|x| x * x).sum())
}

fn factorial(n: f64) -> f64 {
    if n > 170.0 {
        return f64::INFINITY;
    }
    (2..=n as u32).map(f64::from).product()
}

pub fn fact(ev: &Eval, args: &[Expr]) -> FnResult {
    one(ev, args, |x| {
        if x.trunc() < 0.0 {
            f64::NAN
        } else {
            factorial(x.trunc())
        }
    })
}

/// Ways to choose `k` of `n`, both whole and not negative.
fn choose(n: f64, k: f64) -> FnResult {
    if k > n {
        return Err(ErrorKind::Num);
    }
    let k = k.min(n - k);
    let mut r = 1.0;
    // Doubles at least every other step, so it ends within the loop or
    // passes the largest number.
    let mut i = 1.0;
    while i <= k {
        r = r * (n - k + i) / i;
        if r > f64::MAX / 4.0 {
            return Err(ErrorKind::Num);
        }
        i += 1.0;
        if i > 1e6 {
            return Err(ErrorKind::Num);
        }
    }
    num(if r < MAX_WHOLE { r.round() } else { r })
}

fn counts(ev: &Eval, args: &[Expr]) -> Result<(f64, f64), ErrorKind> {
    let n = ev.number(&args[0])?.trunc();
    let k = ev.number(&args[1])?.trunc();
    if n < 0.0 || k < 0.0 {
        return Err(ErrorKind::Num);
    }
    Ok((n, k))
}

pub fn combin(ev: &Eval, args: &[Expr]) -> FnResult {
    let (n, k) = counts(ev, args)?;
    choose(n, k)
}

pub fn combina(ev: &Eval, args: &[Expr]) -> FnResult {
    let (n, k) = counts(ev, args)?;
    if n == 0.0 && k == 0.0 {
        return num(1.0);
    }
    choose(n + k - 1.0, k)
}

pub fn permut(ev: &Eval, args: &[Expr]) -> FnResult {
    let (n, k) = counts(ev, args)?;
    if k > n {
        return Err(ErrorKind::Num);
    }
    let mut r = 1.0;
    let mut i = 0.0;
    // Every factor but the last is at least 2.
    while i < k {
        r *= n - i;
        if !f64::is_finite(r) {
            return Err(ErrorKind::Num);
        }
        i += 1.0;
    }
    num(r)
}

/// The whole numbers GCD and LCM are given.
fn whole_numbers(ev: &Eval, args: &[Expr]) -> Result<Vec<f64>, ErrorKind> {
    let mut out = Vec::new();
    ev.for_each(args, &mut |v, from| {
        // A lone blank cell is refused, blanks in a longer range are not.
        if v == Value::Blank && from == From::Cell && args.len() + out.len() > 1 {
            return Ok(());
        }
        let x = strict(ev, &v, None)?.trunc();
        if !(0.0..=MAX_WHOLE).contains(&x) {
            return Err(ErrorKind::Num);
        }
        out.push(x);
        Ok(())
    })?;
    Ok(out)
}

fn common_divisor(mut a: f64, mut b: f64) -> f64 {
    while b != 0.0 {
        (a, b) = (b, a % b);
    }
    a
}

pub fn gcd(ev: &Eval, args: &[Expr]) -> FnResult {
    let v = whole_numbers(ev, args)?;
    num(v.into_iter().fold(0.0, common_divisor))
}

pub fn lcm(ev: &Eval, args: &[Expr]) -> FnResult {
    let mut r = 1.0;
    for x in whole_numbers(ev, args)? {
        if x == 0.0 {
            return num(0.0);
        }
        r *= x / common_divisor(r, x);
        if r > MAX_WHOLE {
            return Err(ErrorKind::Num);
        }
    }
    num(r)
}

/// Letters and pairs with their value, largest first, and the form from which
/// on Excel uses the pair: 0 is classic, 4 the shortest.
const ROMAN: [(u32, &str, u32); 25] = [
    (1000, "M", 0),
    (999, "IM", 4),
    (995, "VM", 3),
    (990, "XM", 2),
    (950, "LM", 1),
    (900, "CM", 0),
    (500, "D", 0),
    (499, "ID", 4),
    (495, "VD", 3),
    (490, "XD", 2),
    (450, "LD", 1),
    (400, "CD", 0),
    (100, "C", 0),
    (99, "IC", 2),
    (95, "VC", 1),
    (90, "XC", 0),
    (50, "L", 0),
    (49, "IL", 2),
    (45, "VL", 1),
    (40, "XL", 0),
    (10, "X", 0),
    (9, "IX", 0),
    (5, "V", 0),
    (4, "IV", 0),
    (1, "I", 0),
];

pub fn roman(ev: &Eval, args: &[Expr]) -> FnResult {
    let n = ev.number(&args[0])?.trunc();
    let form = match args.get(1).map(|e| ev.value(e)) {
        None | Some(Value::Bool(true)) => 0.0,
        Some(Value::Bool(false)) => 4.0,
        Some(v) => to_number(&v, ev.date1904())?.trunc(),
    };
    if !(0.0..4000.0).contains(&n) || !(0.0..=4.0).contains(&form) {
        return Err(ErrorKind::Value);
    }
    let (mut n, form) = (n as u32, form as u32);
    let mut out = String::new();
    for (value, letters, from_form) in ROMAN {
        while from_form <= form && n >= value {
            out.push_str(letters);
            n -= value;
        }
    }
    val(out)
}

pub fn arabic(ev: &Eval, args: &[Expr]) -> FnResult {
    let text = ev.text(&args[0])?;
    let text = text.trim();
    if text.len() > 255 {
        return Err(ErrorKind::Value);
    }
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1.0, rest),
        None => (1.0, text),
    };
    let (mut sum, mut largest) = (0.0, 0.0);
    for c in digits.chars().rev() {
        let value = match c.to_ascii_uppercase() {
            'I' => 1.0,
            'V' => 5.0,
            'X' => 10.0,
            'L' => 50.0,
            'C' => 100.0,
            'D' => 500.0,
            'M' => 1000.0,
            _ => return Err(ErrorKind::Value),
        };
        if value < largest {
            sum -= value;
        } else {
            sum += value;
            largest = value;
        }
    }
    num(sign * sum + 0.0)
}

fn radix(ev: &Eval, e: &Expr) -> Result<u32, ErrorKind> {
    let r = ev.number(e)?.trunc();
    if (2.0..=36.0).contains(&r) {
        Ok(r as u32)
    } else {
        Err(ErrorKind::Num)
    }
}

pub fn base(ev: &Eval, args: &[Expr]) -> FnResult {
    let n = ev.number(&args[0])?.trunc();
    let radix = radix(ev, &args[1])?;
    let width = ev.opt_number(args.get(2), 0.0)?.trunc();
    if !(0.0..=MAX_WHOLE).contains(&n) || !(0.0..=255.0).contains(&width) {
        return Err(ErrorKind::Num);
    }
    let mut left = n as u64;
    let mut digits = Vec::new();
    while left > 0 || digits.is_empty() {
        let digit = (left % u64::from(radix)) as u32;
        digits.push(char::from_digit(digit, radix).unwrap_or('0'));
        left /= u64::from(radix);
    }
    while digits.len() < width as usize {
        digits.push('0');
    }
    let text: String = digits.iter().rev().collect();
    val(text.to_ascii_uppercase())
}

pub fn decimal(ev: &Eval, args: &[Expr]) -> FnResult {
    let text = check_text(ev.text(&args[0])?)?;
    let radix = radix(ev, &args[1])?;
    let text = text.trim_start_matches(' ').to_ascii_lowercase();
    if text.len() > 255 {
        return Err(ErrorKind::Value);
    }
    let digits = match radix {
        16 => text.strip_prefix("0x").or_else(|| text.strip_prefix('x')),
        2 => text.strip_prefix("0b").or_else(|| text.strip_prefix('b')),
        _ => None,
    };
    let digits = digits.unwrap_or(&text);
    let digits = match radix {
        16 => digits.strip_suffix('h').unwrap_or(digits),
        2 => digits.strip_suffix('b').unwrap_or(digits),
        _ => digits,
    };
    let mut n = 0.0;
    for c in digits.chars() {
        let d = c.to_digit(radix).ok_or(ErrorKind::Num)?;
        n = n * f64::from(radix) + f64::from(d);
    }
    num(n)
}

/// A random number from 0 up to but not 1.
fn random() -> f64 {
    use std::hash::{BuildHasher, RandomState};
    // Every `RandomState` has its own key, started from the system's random
    // numbers; the hash spreads it over all bits.
    let bits = RandomState::new().hash_one(0u64) >> 11;
    bits as f64 / MAX_WHOLE
}

/// A random whole number between two others.
fn random_whole(low: f64, high: f64) -> f64 {
    (low + (random() * (high - low + 1.0)).floor()).min(high)
}

pub fn rand(_: &Eval, _: &[Expr]) -> FnResult {
    num(random())
}

pub fn randbetween(ev: &Eval, args: &[Expr]) -> FnResult {
    let low = ev.number(&args[0])?.ceil();
    let high = ev.number(&args[1])?.floor();
    if low > high {
        return Err(ErrorKind::Num);
    }
    num(random_whole(low, high))
}

pub fn randarray(ev: &Eval, args: &[Expr]) -> FnResult {
    let size = |i: usize, limit: u32| {
        let n = ev.opt_number(args.get(i), 1.0)?.trunc();
        if n < 0.0 || n > f64::from(limit) {
            return Err(ErrorKind::Value);
        }
        Ok(n as u32)
    };
    let rows = size(0, crate::value::MAX_ROWS)?;
    let cols = size(1, crate::value::MAX_COLS)?;
    let low = ev.opt_number(args.get(2), 0.0)?;
    let high = ev.opt_number(args.get(3), 1.0)?;
    let whole = ev.opt_bool(args.get(4), false)?;
    if low > high || whole && (low.fract() != 0.0 || high.fract() != 0.0) {
        return Err(ErrorKind::Value);
    }
    let array = crate::array::Array::full(ev, (rows, cols), &mut |_, _| {
        Ok(Value::Number(if whole {
            random_whole(low, high)
        } else {
            low + random() * (high - low)
        }))
    })?;
    Ok(array.operand())
}
