//! The normal distribution.

use std::f64::consts::{PI, SQRT_2};

use super::{FnResult, num};
use crate::ast::Expr;
use crate::eval::Eval;
use crate::value::ErrorKind;

pub(super) fn density(z: f64) -> f64 {
    (-z * z / 2.0).exp() / (SQRT_2 * PI.sqrt())
}

/// The part of the distribution below `z`, exact to the last digits also far
/// out, where it is tiny.
pub(super) fn below(z: f64) -> f64 {
    if z.abs() < 2.5 {
        // z + z³/3 + z⁵/15 + z⁷/105 + …
        let (mut term, mut sum, mut k) = (z, z, 1.0);
        while term.abs() > sum.abs() * 1e-17 {
            k += 2.0;
            term *= z * z / k;
            sum += term;
        }
        return 0.5 + density(z) * sum;
    }
    if z > 0.0 {
        return 1.0 - below(-z);
    }
    // 1/(x + 1/(x + 2/(x + 3/(x + …)))), from the inside out.
    let x = -z;
    let fraction = (1..=120).rev().fold(x, |f, k| x + f64::from(k) / f);
    density(x) / fraction
}

/// The value with the part `p` of the distribution below it.
pub(super) fn quantile(p: f64) -> f64 {
    if p > 0.5 {
        return -quantile(1.0 - p);
    }
    // Abramowitz and Stegun 26.2.23, good to three digits, then Newton.
    let t = (-2.0 * p.ln()).sqrt();
    let top = 2.515517 + t * (0.802853 + t * 0.010328);
    let bottom = 1.0 + t * (1.432788 + t * (0.189269 + t * 0.001308));
    let mut z = top / bottom - t;
    for _ in 0..6 {
        let slope = density(z);
        if slope == 0.0 {
            break;
        }
        // Halley's step, which also counts how the slope changes.
        let step = (below(z) - p) / slope;
        z -= step / (1.0 + z * step / 2.0);
    }
    z
}

fn spread(ev: &Eval, args: &[Expr]) -> Result<(f64, f64, f64), ErrorKind> {
    let x = ev.number(&args[0])?;
    let mean = ev.number(&args[1])?;
    let deviation = ev.number(&args[2])?;
    if deviation <= 0.0 {
        return Err(ErrorKind::Num);
    }
    Ok((x, mean, deviation))
}

pub fn norm_dist(ev: &Eval, args: &[Expr]) -> FnResult {
    let (x, mean, deviation) = spread(ev, args)?;
    let z = (x - mean) / deviation;
    num(if ev.boolean(&args[3])? {
        below(z)
    } else {
        density(z) / deviation
    })
}

pub fn norm_s_dist(ev: &Eval, args: &[Expr]) -> FnResult {
    let z = ev.number(&args[0])?;
    num(if ev.opt_bool(args.get(1), true)? {
        below(z)
    } else {
        density(z)
    })
}

fn inverse(p: f64) -> Result<f64, ErrorKind> {
    if p > 0.0 && p < 1.0 {
        Ok(quantile(p))
    } else {
        Err(ErrorKind::Num)
    }
}

pub fn norm_inv(ev: &Eval, args: &[Expr]) -> FnResult {
    let (p, mean, deviation) = spread(ev, args)?;
    num(mean + deviation * inverse(p)?)
}

pub fn norm_s_inv(ev: &Eval, args: &[Expr]) -> FnResult {
    num(inverse(ev.number(&args[0])?)?)
}

pub fn standardize(ev: &Eval, args: &[Expr]) -> FnResult {
    let (x, mean, deviation) = spread(ev, args)?;
    num((x - mean) / deviation)
}
