//! The rarer functions of numbers: other angles, factorials, bits, and
//! numbers written with other digits.

use super::{Def, FnResult, MANY, addin, new, num, val, whole};
use crate::ast::Expr;
use crate::coerce::to_number;
use crate::eval::{Eval, From};
use crate::value::{ErrorKind, Value};

pub(super) static DEFS: &[Def] = &[
    new("SEC", 1, 1, sec),
    new("CSC", 1, 1, csc),
    new("COT", 1, 1, cot),
    new("SECH", 1, 1, sech),
    new("CSCH", 1, 1, csch),
    new("COTH", 1, 1, coth),
    new("ACOT", 1, 1, acot),
    new("ACOTH", 1, 1, acoth),
    new("ASINH", 1, 1, asinh),
    new("ACOSH", 1, 1, acosh),
    new("ATANH", 1, 1, atanh),
    addin("SQRTPI", 1, 1, "1", sqrtpi),
    addin("FACTDOUBLE", 1, 1, "1", factdouble),
    whole("MULTINOMIAL", 1, MANY, multinomial),
    addin("SERIESSUM", 4, 4, "111.", seriessum),
    new("PERMUTATIONA", 2, 2, permutationa),
    new("CEILING.PRECISE", 1, 2, ceiling_precise),
    new("ISO.CEILING", 1, 2, ceiling_precise),
    new("FLOOR.PRECISE", 1, 2, floor_precise),
    new("BITAND", 2, 2, bitand),
    new("BITOR", 2, 2, bitor),
    new("BITXOR", 2, 2, bitxor),
    new("BITLSHIFT", 2, 2, bitlshift),
    new("BITRSHIFT", 2, 2, bitrshift),
    addin("DELTA", 1, 2, "1", delta),
    addin("GESTEP", 1, 2, "1", gestep),
    addin("BIN2DEC", 1, 1, "1", bin2dec),
    addin("BIN2HEX", 1, 2, "1", bin2hex),
    addin("BIN2OCT", 1, 2, "1", bin2oct),
    addin("DEC2BIN", 1, 2, "1", dec2bin),
    addin("DEC2HEX", 1, 2, "1", dec2hex),
    addin("DEC2OCT", 1, 2, "1", dec2oct),
    addin("HEX2BIN", 1, 2, "1", hex2bin),
    addin("HEX2DEC", 1, 1, "1", hex2dec),
    addin("HEX2OCT", 1, 2, "1", hex2oct),
    addin("OCT2BIN", 1, 2, "1", oct2bin),
    addin("OCT2DEC", 1, 1, "1", oct2dec),
    addin("OCT2HEX", 1, 2, "1", oct2hex),
];

/// Angles from here on give `#NUM!`, 2^27.
const MAX_ANGLE: f64 = 134_217_728.0;

fn angle(ev: &Eval, args: &[Expr]) -> Result<f64, ErrorKind> {
    let x = ev.number(&args[0])?;
    if x.abs() < MAX_ANGLE {
        Ok(x)
    } else {
        Err(ErrorKind::Num)
    }
}

/// 1 divided by something that can be 0.
fn inverse(x: f64) -> FnResult {
    if x == 0.0 {
        return Err(ErrorKind::Div0);
    }
    num(1.0 / x)
}

fn sec(ev: &Eval, args: &[Expr]) -> FnResult {
    inverse(angle(ev, args)?.cos())
}

fn csc(ev: &Eval, args: &[Expr]) -> FnResult {
    inverse(angle(ev, args)?.sin())
}

fn cot(ev: &Eval, args: &[Expr]) -> FnResult {
    inverse(angle(ev, args)?.tan())
}

fn sech(ev: &Eval, args: &[Expr]) -> FnResult {
    num(1.0 / ev.number(&args[0])?.cosh())
}

fn csch(ev: &Eval, args: &[Expr]) -> FnResult {
    inverse(ev.number(&args[0])?.sinh())
}

fn coth(ev: &Eval, args: &[Expr]) -> FnResult {
    inverse(ev.number(&args[0])?.tanh())
}

fn acot(ev: &Eval, args: &[Expr]) -> FnResult {
    num(std::f64::consts::FRAC_PI_2 - ev.number(&args[0])?.atan())
}

fn acoth(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.number(&args[0])?;
    if x.abs() <= 1.0 {
        return Err(ErrorKind::Num);
    }
    num((1.0 / x).atanh())
}

fn asinh(ev: &Eval, args: &[Expr]) -> FnResult {
    num(ev.number(&args[0])?.asinh())
}

fn acosh(ev: &Eval, args: &[Expr]) -> FnResult {
    num(ev.number(&args[0])?.acosh())
}

fn atanh(ev: &Eval, args: &[Expr]) -> FnResult {
    num(ev.number(&args[0])?.atanh())
}

/// A number for the functions that came from an add-in: no booleans.
pub(super) fn strict(ev: &Eval, e: &Expr) -> Result<f64, ErrorKind> {
    strict_value(ev, &ev.value(e))
}

fn strict_value(ev: &Eval, v: &Value) -> Result<f64, ErrorKind> {
    match v {
        Value::Bool(_) => Err(ErrorKind::Value),
        v => to_number(v, ev.date1904()),
    }
}

pub(super) fn opt_strict(ev: &Eval, e: Option<&Expr>, default: f64) -> Result<f64, ErrorKind> {
    e.map_or(Ok(default), |e| strict(ev, e))
}

fn sqrtpi(ev: &Eval, args: &[Expr]) -> FnResult {
    num((strict(ev, &args[0])? * std::f64::consts::PI).sqrt())
}

fn factdouble(ev: &Eval, args: &[Expr]) -> FnResult {
    let n = strict(ev, &args[0])?.trunc();
    if !(-1.0..=300.0).contains(&n) {
        return Err(ErrorKind::Num);
    }
    let steps = std::iter::successors(Some(n), |x| Some(x - 2.0));
    num(steps.take_while(|x| *x > 1.0).product())
}

fn multinomial(ev: &Eval, args: &[Expr]) -> FnResult {
    let (mut sum, mut result) = (0.0f64, 1.0f64);
    ev.for_each(args, &mut |v, from| {
        let n = match (&v, from) {
            (Value::Blank, From::Cell) => return Ok(()),
            (v, _) => strict_value(ev, v)?.trunc(),
        };
        if n < 0.0 {
            return Err(ErrorKind::Num);
        }
        // So many ways to choose the new ones among all so far.
        // Excel works with the factorial of the sum, which ends at 170.
        if sum + n > 170.0 {
            return Err(ErrorKind::Num);
        }
        for i in 1..=(n as u32) {
            sum += 1.0;
            result = result * sum / f64::from(i);
        }
        Ok(())
    })?;
    num(result.round())
}

fn seriessum(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = strict(ev, &args[0])?;
    let n = strict(ev, &args[1])?;
    let m = strict(ev, &args[2])?;
    let (mut sum, mut i) = (0.0, 0.0);
    ev.for_each(&args[3..], &mut |v, _| {
        let c = strict_value(ev, &v)?;
        sum += c * crate::eval::power(x, n + i * m)?;
        i += 1.0;
        Ok(())
    })?;
    num(sum)
}

fn permutationa(ev: &Eval, args: &[Expr]) -> FnResult {
    let n = ev.number(&args[0])?.trunc();
    let k = ev.number(&args[1])?.trunc();
    if n < 0.0 || k < 0.0 {
        return Err(ErrorKind::Num);
    }
    num(n.powf(k))
}

fn to_multiple(ev: &Eval, args: &[Expr], round: fn(f64) -> f64) -> FnResult {
    let x = ev.number(&args[0])?;
    let step = ev.opt_number(args.get(1), 1.0)?.abs();
    if step == 0.0 {
        return num(0.0);
    }
    // 4.35 / 0.05 is a hair above 87.
    let times = crate::coerce::round15(x / step);
    num(round(times) * step + 0.0)
}

fn ceiling_precise(ev: &Eval, args: &[Expr]) -> FnResult {
    to_multiple(ev, args, f64::ceil)
}

fn floor_precise(ev: &Eval, args: &[Expr]) -> FnResult {
    to_multiple(ev, args, f64::floor)
}

/// 2^48: bit functions take numbers below it.
const BIT_LIMIT: f64 = 281_474_976_710_656.0;

fn bits(ev: &Eval, e: &Expr) -> Result<u64, ErrorKind> {
    let x = ev.number(e)?;
    if !(0.0..BIT_LIMIT).contains(&x) || x.fract() != 0.0 {
        return Err(ErrorKind::Num);
    }
    Ok(x as u64)
}

fn bitand(ev: &Eval, args: &[Expr]) -> FnResult {
    num((bits(ev, &args[0])? & bits(ev, &args[1])?) as f64)
}

fn bitor(ev: &Eval, args: &[Expr]) -> FnResult {
    num((bits(ev, &args[0])? | bits(ev, &args[1])?) as f64)
}

fn bitxor(ev: &Eval, args: &[Expr]) -> FnResult {
    num((bits(ev, &args[0])? ^ bits(ev, &args[1])?) as f64)
}

fn shift(ev: &Eval, args: &[Expr], left: bool) -> FnResult {
    let x = bits(ev, &args[0])?;
    let by = ev.number(&args[1])?.trunc();
    if x == 0 {
        return num(0.0);
    }
    if by.abs() > 53.0 {
        return Err(ErrorKind::Num);
    }
    let by = if left { by } else { -by };
    if by < 0.0 {
        return num((x >> (-by) as u32) as f64);
    }
    // As in Excel, where everything is pushed out then.
    if by >= 52.0 {
        return num(0.0);
    }
    let shifted = x as f64 * by.exp2();
    match shifted < BIT_LIMIT {
        true => num(shifted),
        false if left => Err(ErrorKind::Num),
        false => num(0.0),
    }
}

fn bitlshift(ev: &Eval, args: &[Expr]) -> FnResult {
    shift(ev, args, true)
}

fn bitrshift(ev: &Eval, args: &[Expr]) -> FnResult {
    shift(ev, args, false)
}

fn delta(ev: &Eval, args: &[Expr]) -> FnResult {
    let same = strict(ev, &args[0])? == opt_strict(ev, args.get(1), 0.0)?;
    num(f64::from(u8::from(same)))
}

fn gestep(ev: &Eval, args: &[Expr]) -> FnResult {
    let over = strict(ev, &args[0])? >= opt_strict(ev, args.get(1), 0.0)?;
    num(f64::from(u8::from(over)))
}

/// Numbers here have ten digits; the first tells the sign.
const DIGITS: usize = 10;

/// Reads a number written with digits of `radix`.
fn read(ev: &Eval, e: &Expr, radix: u32) -> Result<i64, ErrorKind> {
    let text = match ev.value(e) {
        Value::Bool(_) => return Err(ErrorKind::Value),
        v => crate::coerce::to_text(&v)?,
    };
    if text.is_empty() {
        return Ok(0);
    }
    if text.len() > DIGITS || !text.chars().all(|c| c.is_digit(radix)) {
        return Err(ErrorKind::Num);
    }
    let n = i64::from_str_radix(&text, radix).map_err(|_| ErrorKind::Num)?;
    let full = i64::from(radix).pow(DIGITS as u32);
    Ok(if n >= full / 2 { n - full } else { n })
}

/// Writes a number with digits of `radix`, at least `places` of them.
fn write(ev: &Eval, n: i64, radix: u32, places: Option<&Expr>) -> FnResult {
    let full = i64::from(radix).pow(DIGITS as u32);
    if !(-full / 2..full / 2).contains(&n) {
        return Err(ErrorKind::Num);
    }
    let mut rest = if n < 0 { n + full } else { n };
    let mut out = Vec::new();
    while rest > 0 || out.is_empty() {
        let digit = char::from_digit((rest % i64::from(radix)) as u32, radix);
        out.extend(digit.map(|d| d.to_ascii_uppercase()));
        rest /= i64::from(radix);
    }
    if let Some(places) = places {
        let places = strict(ev, places)?.trunc();
        // Without a sign the number of digits is fixed.
        if n >= 0 {
            if places < out.len() as f64 || places > DIGITS as f64 || places <= 0.0 {
                return Err(ErrorKind::Num);
            }
            out.resize(places as usize, '0');
        }
    }
    val(out.into_iter().rev().collect::<String>())
}

fn convert(ev: &Eval, args: &[Expr], from: u32, to: u32) -> FnResult {
    write(ev, read(ev, &args[0], from)?, to, args.get(1))
}

fn from_decimal(ev: &Eval, args: &[Expr], to: u32) -> FnResult {
    let n = strict(ev, &args[0])?.trunc();
    if n.abs() > 1e15 {
        return Err(ErrorKind::Num);
    }
    write(ev, n as i64, to, args.get(1))
}

fn bin2dec(ev: &Eval, args: &[Expr]) -> FnResult {
    num(read(ev, &args[0], 2)? as f64)
}

fn bin2hex(ev: &Eval, args: &[Expr]) -> FnResult {
    convert(ev, args, 2, 16)
}

fn bin2oct(ev: &Eval, args: &[Expr]) -> FnResult {
    convert(ev, args, 2, 8)
}

fn dec2bin(ev: &Eval, args: &[Expr]) -> FnResult {
    from_decimal(ev, args, 2)
}

fn dec2hex(ev: &Eval, args: &[Expr]) -> FnResult {
    from_decimal(ev, args, 16)
}

fn dec2oct(ev: &Eval, args: &[Expr]) -> FnResult {
    from_decimal(ev, args, 8)
}

fn hex2bin(ev: &Eval, args: &[Expr]) -> FnResult {
    convert(ev, args, 16, 2)
}

fn hex2dec(ev: &Eval, args: &[Expr]) -> FnResult {
    num(read(ev, &args[0], 16)? as f64)
}

fn hex2oct(ev: &Eval, args: &[Expr]) -> FnResult {
    convert(ev, args, 16, 8)
}

fn oct2bin(ev: &Eval, args: &[Expr]) -> FnResult {
    convert(ev, args, 8, 2)
}

fn oct2dec(ev: &Eval, args: &[Expr]) -> FnResult {
    num(read(ev, &args[0], 8)? as f64)
}

fn oct2hex(ev: &Eval, args: &[Expr]) -> FnResult {
    convert(ev, args, 8, 16)
}
