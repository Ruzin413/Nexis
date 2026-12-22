//! Distributions other than the normal one, and the tests made with them.

use super::normal::{below as normal_below, density as normal_density, quantile as normal_inverse};
use super::special::{beta_parts, erf, erfc, gamma, gamma_parts, ln_beta, ln_gamma, reached};
use super::stats::variance;
use super::{Def, FnResult, MANY, addin, many, new, num, some, whole};
use crate::array::{Array, View};
use crate::ast::Expr;
use crate::eval::Eval;
use crate::value::{ErrorKind, Value};

pub(super) static DEFS: &[Def] = &[
    addin("ERF", 1, 2, "1", erf_between),
    new("ERF.PRECISE", 1, 1, erf_between),
    addin("ERFC", 1, 1, "1", erfc_from),
    new("ERFC.PRECISE", 1, 1, erfc_from),
    new("GAMMA", 1, 1, gamma_of),
    new("GAMMALN", 1, 1, gammaln),
    new("GAMMALN.PRECISE", 1, 1, gammaln),
    new("GAUSS", 1, 1, gauss),
    new("PHI", 1, 1, phi),
    new("FISHER", 1, 1, fisher),
    new("FISHERINV", 1, 1, fisherinv),
    new("BETA.DIST", 4, 6, beta_dist),
    new("BETADIST", 3, 5, betadist),
    new("BETA.INV", 3, 5, beta_inv),
    new("BETAINV", 3, 5, beta_inv),
    new("BINOM.DIST", 4, 4, binom_dist),
    new("BINOMDIST", 4, 4, binom_dist),
    new("BINOM.DIST.RANGE", 3, 4, binom_range),
    new("BINOM.INV", 3, 3, binom_inv),
    new("CRITBINOM", 3, 3, binom_inv),
    new("NEGBINOM.DIST", 4, 4, negbinom_dist),
    new("NEGBINOMDIST", 3, 3, negbinom_dist),
    new("HYPGEOM.DIST", 5, 5, hypgeom_dist),
    new("HYPGEOMDIST", 4, 4, hypgeom_dist),
    new("POISSON.DIST", 3, 3, poisson),
    new("POISSON", 3, 3, poisson),
    new("EXPON.DIST", 3, 3, expon),
    new("EXPONDIST", 3, 3, expon),
    new("WEIBULL.DIST", 4, 4, weibull),
    new("WEIBULL", 4, 4, weibull),
    new("GAMMA.DIST", 4, 4, gamma_dist),
    new("GAMMADIST", 4, 4, gamma_dist),
    new("GAMMA.INV", 3, 3, gamma_inv),
    new("GAMMAINV", 3, 3, gamma_inv),
    new("LOGNORM.DIST", 4, 4, lognorm_dist),
    new("LOGNORMDIST", 3, 3, lognorm_dist),
    new("LOGNORM.INV", 3, 3, lognorm_inv),
    new("LOGINV", 3, 3, lognorm_inv),
    new("CHISQ.DIST", 3, 3, chisq_dist),
    new("CHISQ.DIST.RT", 2, 2, chisq_right),
    new("CHIDIST", 2, 2, chisq_right),
    new("CHISQ.INV", 2, 2, chisq_inv),
    new("CHISQ.INV.RT", 2, 2, chisq_inv_right),
    new("CHIINV", 2, 2, chisq_inv_right),
    new("T.DIST", 3, 3, t_dist),
    new("T.DIST.RT", 2, 2, t_right),
    new("T.DIST.2T", 2, 2, t_both),
    new("TDIST", 3, 3, tdist),
    new("T.INV", 2, 2, t_inv),
    new("T.INV.2T", 2, 2, t_inv_both),
    new("TINV", 2, 2, t_inv_both),
    new("F.DIST", 4, 4, f_dist),
    new("F.DIST.RT", 3, 3, f_right),
    new("FDIST", 3, 3, f_right),
    new("F.INV", 3, 3, f_inv),
    new("F.INV.RT", 3, 3, f_inv_right),
    new("FINV", 3, 3, f_inv_right),
    new("CONFIDENCE", 3, 3, confidence),
    new("CONFIDENCE.NORM", 3, 3, confidence),
    new("CONFIDENCE.T", 3, 3, confidence_t),
    whole("CHISQ.TEST", 2, 2, chisq_test),
    whole("CHITEST", 2, 2, chisq_test),
    whole("F.TEST", 2, 2, f_test),
    whole("FTEST", 2, 2, f_test),
    some("T.TEST", 4, 4, "..1", t_test),
    some("TTEST", 4, 4, "..1", t_test),
    some("Z.TEST", 2, 3, ".1", z_test),
    some("ZTEST", 2, 3, ".1", z_test),
    some("PROB", 3, 4, "..1", prob),
    whole("SKEW", 1, MANY, skew),
    whole("SKEW.P", 1, MANY, skew_p),
    whole("KURT", 1, MANY, kurt),
    many("MODE.MULT", 1, MANY, mode_mult),
];

/// Most steps a sum over whole numbers takes.
const MOST_STEPS: f64 = 1e6;

fn check(yes: bool) -> Result<(), ErrorKind> {
    if yes { Ok(()) } else { Err(ErrorKind::Num) }
}

/// The part below for a true last argument, otherwise the density.
fn either(ev: &Eval, e: Option<&Expr>, below: impl Fn() -> f64, at: impl Fn() -> f64) -> FnResult {
    num(if ev.opt_bool(e, false)? {
        below()
    } else {
        at()
    })
}

fn erf_between(ev: &Eval, args: &[Expr]) -> FnResult {
    let low = super::more_math::strict(ev, &args[0])?;
    let Some(high) = args.get(1) else {
        return num(erf(low));
    };
    let high = super::more_math::strict(ev, high)?;
    num(match low > 0.0 && high > 0.0 {
        true => erfc(low) - erfc(high),
        false => erf(high) - erf(low),
    })
}

fn erfc_from(ev: &Eval, args: &[Expr]) -> FnResult {
    num(erfc(super::more_math::strict(ev, &args[0])?))
}

fn gamma_of(ev: &Eval, args: &[Expr]) -> FnResult {
    num(gamma(ev.number(&args[0])?))
}

fn gammaln(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.number(&args[0])?;
    check(x > 0.0)?;
    num(ln_gamma(x))
}

fn gauss(ev: &Eval, args: &[Expr]) -> FnResult {
    num(erf(ev.number(&args[0])? / std::f64::consts::SQRT_2) / 2.0)
}

fn phi(ev: &Eval, args: &[Expr]) -> FnResult {
    num(normal_density(ev.number(&args[0])?))
}

fn fisher(ev: &Eval, args: &[Expr]) -> FnResult {
    num(ev.number(&args[0])?.atanh())
}

fn fisherinv(ev: &Eval, args: &[Expr]) -> FnResult {
    num(ev.number(&args[0])?.tanh())
}

/// `x` and both shapes of a beta distribution between two ends.
struct Beta {
    a: f64,
    b: f64,
    low: f64,
    high: f64,
}

impl Beta {
    fn read(ev: &Eval, args: &[Expr], ends: usize) -> Result<(f64, Beta), ErrorKind> {
        let x = ev.number(&args[0])?;
        let beta = Beta {
            a: ev.number(&args[1])?,
            b: ev.number(&args[2])?,
            low: ev.opt_number(args.get(ends), 0.0)?,
            high: ev.opt_number(args.get(ends + 1), 1.0)?,
        };
        check(beta.a > 0.0 && beta.b > 0.0 && beta.low < beta.high)?;
        Ok((x, beta))
    }

    fn below(&self, x: f64) -> f64 {
        let width = self.high - self.low;
        let (x, y) = ((x - self.low) / width, (self.high - x) / width);
        beta_parts(self.a, self.b, x, y).0
    }

    fn density(&self, x: f64) -> f64 {
        let width = self.high - self.low;
        let (x, y) = ((x - self.low) / width, (self.high - x) / width);
        let rise = |x: f64, a: f64| if a == 1.0 { 0.0 } else { (a - 1.0) * x.ln() };
        (rise(x, self.a) + rise(y, self.b) - ln_beta(self.a, self.b)).exp() / width
    }
}

fn beta_dist(ev: &Eval, args: &[Expr]) -> FnResult {
    let (x, beta) = Beta::read(ev, args, 4)?;
    check(x >= beta.low && x <= beta.high)?;
    if !ev.opt_bool(args.get(3), false)? {
        // Excel gives no height at an end where the curve does not reach 0.
        check(x > beta.low || beta.a > 1.0)?;
        check(x < beta.high || beta.b > 1.0)?;
    }
    either(ev, args.get(3), || beta.below(x), || beta.density(x))
}

fn betadist(ev: &Eval, args: &[Expr]) -> FnResult {
    let (x, beta) = Beta::read(ev, args, 3)?;
    check(x >= beta.low && x <= beta.high)?;
    num(beta.below(x))
}

fn beta_inv(ev: &Eval, args: &[Expr]) -> FnResult {
    let (p, beta) = Beta::read(ev, args, 3)?;
    check(p > 0.0 && p < 1.0)?;
    let part = reached(|x| beta_parts(beta.a, beta.b, x, 1.0 - x).0, p, 0.0, 1.0);
    num(beta.low + part * (beta.high - beta.low))
}

fn ln_choose(n: f64, k: f64) -> f64 {
    ln_gamma(n + 1.0) - ln_gamma(k + 1.0) - ln_gamma(n - k + 1.0)
}

/// `p^k`, which is 1 for k = 0 whatever p is.
fn ln_power(p: f64, k: f64) -> f64 {
    if k == 0.0 { 0.0 } else { k * p.ln() }
}

fn binomial(k: f64, n: f64, p: f64) -> f64 {
    if n < 60.0 {
        let choose: f64 = (0..k as u32)
            .map(|i| (n - f64::from(i)) / (f64::from(i) + 1.0))
            .product();
        return choose * p.powi(k as i32) * (1.0 - p).powi((n - k) as i32);
    }
    let q = (-p).ln_1p();
    let miss = if n == k { 0.0 } else { (n - k) * q };
    (ln_choose(n, k) + ln_power(p, k) + miss).exp()
}

/// The chance of at most `k` hits in `n` tries.
fn binomial_below(k: f64, n: f64, p: f64) -> f64 {
    match k {
        k if k < 0.0 => 0.0,
        k if k >= n => 1.0,
        k => beta_parts(k + 1.0, n - k, p, 1.0 - p).1,
    }
}

fn binom_dist(ev: &Eval, args: &[Expr]) -> FnResult {
    let k = ev.number(&args[0])?.trunc();
    let n = ev.number(&args[1])?.trunc();
    let p = ev.number(&args[2])?;
    check(k >= 0.0 && k <= n && (0.0..=1.0).contains(&p))?;
    either(
        ev,
        args.get(3),
        || binomial_below(k, n, p),
        || binomial(k, n, p),
    )
}

fn binom_range(ev: &Eval, args: &[Expr]) -> FnResult {
    let n = ev.number(&args[0])?.trunc();
    let p = ev.number(&args[1])?;
    let low = ev.number(&args[2])?.trunc();
    let high = match args.get(3) {
        Some(e) => ev.number(e)?.trunc(),
        None => low,
    };
    check(n >= 0.0 && (0.0..=1.0).contains(&p) && low >= 0.0 && low <= high && high <= n)?;
    if low == high {
        return num(binomial(low, n, p));
    }
    num(binomial_below(high, n, p) - binomial_below(low - 1.0, n, p))
}

fn binom_inv(ev: &Eval, args: &[Expr]) -> FnResult {
    let n = ev.number(&args[0])?.trunc();
    let p = ev.number(&args[1])?;
    let wanted = ev.number(&args[2])?;
    check(n >= 0.0 && p > 0.0 && p < 1.0 && wanted > 0.0 && wanted < 1.0)?;
    let (mut low, mut high) = (0.0, n);
    while low < high {
        let middle = ((low + high) / 2.0f64).floor();
        if binomial_below(middle, n, p) >= wanted {
            high = middle;
        } else {
            low = middle + 1.0;
            if middle == high {
                break;
            }
        }
    }
    num(low)
}

fn negbinom_dist(ev: &Eval, args: &[Expr]) -> FnResult {
    let misses = ev.number(&args[0])?.trunc();
    let hits = ev.number(&args[1])?.trunc();
    let p = ev.number(&args[2])?;
    check(misses >= 0.0 && hits >= 1.0 && p > 0.0 && p < 1.0)?;
    let at = || {
        let miss = if misses == 0.0 {
            0.0
        } else {
            misses * (-p).ln_1p()
        };
        (ln_choose(misses + hits - 1.0, misses) + hits * p.ln() + miss).exp()
    };
    let below = || beta_parts(hits, misses + 1.0, p, 1.0 - p).0;
    either(ev, args.get(3), below, at)
}

fn hypgeom_dist(ev: &Eval, args: &[Expr]) -> FnResult {
    let get = |i: usize| ev.number(&args[i]).map(f64::trunc);
    let (hits, sample, marked, all) = (get(0)?, get(1)?, get(2)?, get(3)?);
    let least = (sample + marked - all).max(0.0);
    check(
        sample > 0.0 && marked > 0.0 && all > 0.0 && sample <= all && marked <= all && hits >= 0.0,
    )?;
    let most = sample.min(marked);
    let at = |k: f64| {
        if k < least || k > most {
            return 0.0;
        }
        let ways = ln_choose(marked, k) + ln_choose(all - marked, sample - k);
        (ways - ln_choose(all, sample)).exp()
    };
    if !ev.opt_bool(args.get(4), false)? {
        return num(at(hits));
    }
    if hits >= most {
        return num(1.0);
    }
    check(hits - least < MOST_STEPS)?;
    ev.charge((hits - least).max(0.0) as u64)?;
    let steps = (0..).map(|i| least + f64::from(i));
    num(steps.take_while(|k| *k <= hits).map(at).sum())
}

fn poisson(ev: &Eval, args: &[Expr]) -> FnResult {
    let k = ev.number(&args[0])?.trunc();
    let mean = ev.number(&args[1])?;
    check(k >= 0.0 && mean >= 0.0)?;
    let at = || (ln_power(mean, k) - mean - ln_gamma(k + 1.0)).exp();
    either(ev, args.get(2), || gamma_parts(k + 1.0, mean).1, at)
}

fn expon(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.number(&args[0])?;
    let rate = ev.number(&args[1])?;
    check(x >= 0.0 && rate > 0.0)?;
    let below = || -(-rate * x).exp_m1();
    either(ev, args.get(2), below, || rate * (-rate * x).exp())
}

fn weibull(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.number(&args[0])?;
    let (a, b) = (ev.number(&args[1])?, ev.number(&args[2])?);
    check(x >= 0.0 && a > 0.0 && b > 0.0)?;
    let power = (x / b).powf(a);
    let at = || match x == 0.0 {
        // So it is in Excel for every shape.
        true => 0.0,
        false => a / b * (x / b).powf(a - 1.0) * (-power).exp(),
    };
    either(ev, args.get(3), || -(-power).exp_m1(), at)
}

fn gamma_density(x: f64, a: f64, scale: f64) -> f64 {
    let x = x / scale;
    let rise = if a == 1.0 { 0.0 } else { (a - 1.0) * x.ln() };
    (rise - x - ln_gamma(a)).exp() / scale
}

fn gamma_dist(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.number(&args[0])?;
    let (a, scale) = (ev.number(&args[1])?, ev.number(&args[2])?);
    check(x >= 0.0 && a > 0.0 && scale > 0.0)?;
    check(x > 0.0 || a > 1.0 || ev.opt_bool(args.get(3), false)?)?;
    let below = || gamma_parts(a, x / scale).0;
    either(ev, args.get(3), below, || gamma_density(x, a, scale))
}

fn gamma_inv(ev: &Eval, args: &[Expr]) -> FnResult {
    let p = ev.number(&args[0])?;
    let (a, scale) = (ev.number(&args[1])?, ev.number(&args[2])?);
    check((0.0..1.0).contains(&p) && a > 0.0 && scale > 0.0)?;
    num(gamma_reached(a, p) * scale)
}

fn gamma_reached(a: f64, p: f64) -> f64 {
    if p == 0.0 {
        return 0.0;
    }
    reached(|x| gamma_parts(a, x).0, p, 0.0, f64::INFINITY)
}

fn lognorm_dist(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.number(&args[0])?;
    let (mean, spread) = (ev.number(&args[1])?, ev.number(&args[2])?);
    check(x > 0.0 && spread > 0.0)?;
    let z = (x.ln() - mean) / spread;
    num(if ev.opt_bool(args.get(3), true)? {
        normal_below(z)
    } else {
        normal_density(z) / (x * spread)
    })
}

fn lognorm_inv(ev: &Eval, args: &[Expr]) -> FnResult {
    let p = ev.number(&args[0])?;
    let (mean, spread) = (ev.number(&args[1])?, ev.number(&args[2])?);
    check(p > 0.0 && p < 1.0 && spread > 0.0)?;
    num((mean + spread * normal_inverse(p)).exp())
}

/// Degrees of freedom are whole.
fn freedom(ev: &Eval, e: &Expr) -> Result<f64, ErrorKind> {
    let n = ev.number(e)?.trunc();
    check((1.0..=1e10).contains(&n))?;
    Ok(n)
}

fn chisq_dist(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.number(&args[0])?;
    let n = freedom(ev, &args[1])?;
    check(x >= 0.0)?;
    let below = || gamma_parts(n / 2.0, x / 2.0).0;
    either(ev, args.get(2), below, || gamma_density(x, n / 2.0, 2.0))
}

fn chisq_right(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.number(&args[0])?;
    let n = freedom(ev, &args[1])?;
    check(x >= 0.0)?;
    num(gamma_parts(n / 2.0, x / 2.0).1)
}

fn chisq_inv(ev: &Eval, args: &[Expr]) -> FnResult {
    let p = ev.number(&args[0])?;
    let n = freedom(ev, &args[1])?;
    check((0.0..1.0).contains(&p))?;
    num(gamma_reached(n / 2.0, p) * 2.0)
}

fn chisq_inv_right(ev: &Eval, args: &[Expr]) -> FnResult {
    let p = ev.number(&args[0])?;
    let n = freedom(ev, &args[1])?;
    check(p > 0.0 && p <= 1.0)?;
    if p == 1.0 {
        return num(0.0);
    }
    let above = |x: f64| -gamma_parts(n / 2.0, x).1;
    num(reached(above, -p, 0.0, f64::INFINITY) * 2.0)
}

/// The part of Student's distribution above `t`, for t from 0 on.
fn t_above(t: f64, n: f64) -> f64 {
    let all = n + t * t;
    beta_parts(n / 2.0, 0.5, n / all, t * t / all).0 / 2.0
}

fn t_dist(ev: &Eval, args: &[Expr]) -> FnResult {
    let t = ev.number(&args[0])?;
    let n = freedom(ev, &args[1])?;
    let below = || match t < 0.0 {
        true => t_above(-t, n),
        false => 1.0 - t_above(t, n),
    };
    let at = || {
        let scale = -ln_beta(n / 2.0, 0.5) - n.ln() / 2.0;
        (scale - (n + 1.0) / 2.0 * (t * t / n).ln_1p()).exp()
    };
    either(ev, args.get(2), below, at)
}

fn t_right(ev: &Eval, args: &[Expr]) -> FnResult {
    let t = ev.number(&args[0])?;
    let n = freedom(ev, &args[1])?;
    num(match t < 0.0 {
        true => 1.0 - t_above(-t, n),
        false => t_above(t, n),
    })
}

fn t_both(ev: &Eval, args: &[Expr]) -> FnResult {
    let t = ev.number(&args[0])?;
    let n = freedom(ev, &args[1])?;
    check(t >= 0.0)?;
    num(2.0 * t_above(t, n))
}

fn tdist(ev: &Eval, args: &[Expr]) -> FnResult {
    let t = ev.number(&args[0])?;
    let n = freedom(ev, &args[1])?;
    let tails = ev.number(&args[2])?.trunc();
    check(t >= 0.0 && (tails == 1.0 || tails == 2.0))?;
    num(tails * t_above(t, n))
}

/// The value with the part `p` above it, p up to a half.
fn t_reached(p: f64, n: f64) -> f64 {
    reached(|t| -t_above(t, n), -p, 0.0, f64::INFINITY)
}

fn t_inv(ev: &Eval, args: &[Expr]) -> FnResult {
    let p = ev.number(&args[0])?;
    let n = freedom(ev, &args[1])?;
    check(p > 0.0 && p < 1.0)?;
    num(match p {
        0.5 => 0.0,
        p if p < 0.5 => -t_reached(p, n),
        p => t_reached(1.0 - p, n),
    })
}

fn t_inv_both(ev: &Eval, args: &[Expr]) -> FnResult {
    let p = ev.number(&args[0])?;
    let n = freedom(ev, &args[1])?;
    check(p > 0.0 && p <= 1.0)?;
    if p == 1.0 {
        return num(0.0);
    }
    num(t_reached(p / 2.0, n))
}

/// The parts of the F distribution below and above `x`.
fn f_parts(x: f64, a: f64, b: f64) -> (f64, f64) {
    let all = a * x + b;
    beta_parts(a / 2.0, b / 2.0, a * x / all, b / all)
}

fn f_dist(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.number(&args[0])?;
    let (a, b) = (freedom(ev, &args[1])?, freedom(ev, &args[2])?);
    check(x >= 0.0)?;
    let at = || {
        let rise = if a == 2.0 {
            0.0
        } else {
            (a / 2.0 - 1.0) * x.ln()
        };
        let scale = a / 2.0 * (a / b).ln() - ln_beta(a / 2.0, b / 2.0);
        (scale + rise - (a + b) / 2.0 * (a * x / b).ln_1p()).exp()
    };
    either(ev, args.get(3), || f_parts(x, a, b).0, at)
}

fn f_right(ev: &Eval, args: &[Expr]) -> FnResult {
    let x = ev.number(&args[0])?;
    let (a, b) = (freedom(ev, &args[1])?, freedom(ev, &args[2])?);
    check(x >= 0.0)?;
    num(f_parts(x, a, b).1)
}

fn f_inv(ev: &Eval, args: &[Expr]) -> FnResult {
    let p = ev.number(&args[0])?;
    let (a, b) = (freedom(ev, &args[1])?, freedom(ev, &args[2])?);
    check((0.0..1.0).contains(&p))?;
    if p == 0.0 {
        return num(0.0);
    }
    num(reached(|x| f_parts(x, a, b).0, p, 0.0, f64::INFINITY))
}

fn f_inv_right(ev: &Eval, args: &[Expr]) -> FnResult {
    let p = ev.number(&args[0])?;
    let (a, b) = (freedom(ev, &args[1])?, freedom(ev, &args[2])?);
    check(p > 0.0 && p <= 1.0)?;
    if p == 1.0 {
        return num(0.0);
    }
    num(reached(|x| -f_parts(x, a, b).1, -p, 0.0, f64::INFINITY))
}

fn sample(ev: &Eval, args: &[Expr]) -> Result<(f64, f64, f64), ErrorKind> {
    let alpha = ev.number(&args[0])?;
    let spread = ev.number(&args[1])?;
    let size = ev.number(&args[2])?.trunc();
    check(alpha > 0.0 && alpha < 1.0 && spread > 0.0 && size >= 1.0)?;
    Ok((alpha, spread, size))
}

fn confidence(ev: &Eval, args: &[Expr]) -> FnResult {
    let (alpha, spread, size) = sample(ev, args)?;
    num(-normal_inverse(alpha / 2.0) * spread / size.sqrt())
}

fn confidence_t(ev: &Eval, args: &[Expr]) -> FnResult {
    let (alpha, spread, size) = sample(ev, args)?;
    if size == 1.0 {
        return Err(ErrorKind::Div0);
    }
    num(t_reached(alpha / 2.0, size - 1.0) * spread / size.sqrt())
}

/// The numbers at the same places of two ranges of one size.
fn pairs(ev: &Eval, args: &[Expr]) -> Result<Vec<(f64, f64)>, ErrorKind> {
    let (a, b) = (View::new(ev, &args[0])?, View::new(ev, &args[1])?);
    let count = |v: &View| u64::from(v.rows()) * u64::from(v.cols());
    if count(&a) != count(&b) {
        return Err(ErrorKind::NA);
    }
    let (used_a, used_b) = (a.extent(), b.extent());
    let mut out = Vec::new();
    let rows = match a.size() == b.size() {
        true => used_a.0.max(used_b.0),
        false => a.rows(),
    };
    ev.charge(u64::from(rows) * u64::from(a.cols()))?;
    for r in 0..rows {
        for c in 0..a.cols() {
            let i = r * a.cols() + c;
            let y = b.get(ev, i / b.cols(), i % b.cols());
            match (a.get(ev, r, c), y) {
                (Value::Error(k), _) | (_, Value::Error(k)) => return Err(k),
                (Value::Number(x), Value::Number(y)) => out.push((x, y)),
                _ => {}
            }
        }
    }
    Ok(out)
}

fn chisq_test(ev: &Eval, args: &[Expr]) -> FnResult {
    let (rows, cols) = View::new(ev, &args[0])?.size();
    if View::new(ev, &args[1])?.size() != (rows, cols) || rows == 1 && cols == 1 {
        return Err(ErrorKind::NA);
    }
    let mut sum = 0.0;
    for (got, expected) in pairs(ev, args)? {
        if expected == 0.0 {
            return Err(ErrorKind::Div0);
        }
        check(expected > 0.0)?;
        sum += (got - expected) * (got - expected) / expected;
    }
    let n = match (rows, cols) {
        (1, n) | (n, 1) => f64::from(n) - 1.0,
        (r, c) => (f64::from(r) - 1.0) * (f64::from(c) - 1.0),
    };
    num(gamma_parts(n / 2.0, sum / 2.0).1)
}

fn f_test(ev: &Eval, args: &[Expr]) -> FnResult {
    let (a, b) = (ev.numbers(&args[..1])?, ev.numbers(&args[1..])?);
    let (va, vb) = (variance(&a, true)?, variance(&b, true)?);
    if va == 0.0 || vb == 0.0 {
        return Err(ErrorKind::Div0);
    }
    let (below, above) = f_parts(va / vb, a.len() as f64 - 1.0, b.len() as f64 - 1.0);
    num(2.0 * below.min(above))
}

fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len() as f64
}

fn t_test(ev: &Eval, args: &[Expr]) -> FnResult {
    let tails = ev.number(&args[2])?.trunc();
    let kind = ev.number(&args[3])?.trunc();
    check((tails == 1.0 || tails == 2.0) && (1.0..=3.0).contains(&kind))?;
    let (t, n) = if kind == 1.0 {
        let pairs = pairs(ev, args)?;
        let apart: Vec<f64> = pairs.iter().map(|(x, y)| x - y).collect();
        let n = apart.len() as f64;
        let spread = (variance(&apart, true)? / n).sqrt();
        (mean(&apart) / spread, n - 1.0)
    } else {
        let (a, b) = (ev.numbers(&args[..1])?, ev.numbers(&args[1..2])?);
        let (va, vb) = (variance(&a, true)?, variance(&b, true)?);
        let (na, nb) = (a.len() as f64, b.len() as f64);
        let apart = mean(&a) - mean(&b);
        if kind == 2.0 {
            let n = na + nb - 2.0;
            let common = ((na - 1.0) * va + (nb - 1.0) * vb) / n;
            (apart / (common * (1.0 / na + 1.0 / nb)).sqrt(), n)
        } else {
            let (sa, sb) = (va / na, vb / nb);
            let n = (sa + sb).powi(2) / (sa * sa / (na - 1.0) + sb * sb / (nb - 1.0));
            (apart / (sa + sb).sqrt(), n)
        }
    };
    if !t.is_finite() || !n.is_finite() {
        return Err(ErrorKind::Div0);
    }
    num(tails * t_above(t.abs(), n))
}

fn z_test(ev: &Eval, args: &[Expr]) -> FnResult {
    let v = ev.numbers(&args[..1])?;
    let x = ev.number(&args[1])?;
    if v.is_empty() {
        return Err(ErrorKind::NA);
    }
    let spread = match args.get(2) {
        Some(e) => ev.number(e)?,
        None => match variance(&v, true)?.sqrt() {
            0.0 => return Err(ErrorKind::Div0),
            spread => spread,
        },
    };
    check(spread > 0.0)?;
    let z = (mean(&v) - x) / (spread / (v.len() as f64).sqrt());
    num(normal_below(-z))
}

fn prob(ev: &Eval, args: &[Expr]) -> FnResult {
    let low = ev.number(&args[2])?;
    let high = ev.opt_number(args.get(3), low)?;
    let (mut all, mut sum) = (0.0, 0.0);
    for (x, p) in pairs(ev, args)? {
        check(p >= 0.0 && p <= 1.0)?;
        all += p;
        if x >= low && x <= high {
            sum += p;
        }
    }
    check((all - 1.0f64).abs() < 1e-7)?;
    num(sum)
}

/// The numbers less their mean, in standard deviations.
fn scaled(v: &[f64], of_sample: bool) -> Result<Vec<f64>, ErrorKind> {
    let spread = variance(v, of_sample)?.sqrt();
    if spread == 0.0 {
        return Err(ErrorKind::Div0);
    }
    let mean = mean(v);
    Ok(v.iter().map(|x| (x - mean) / spread).collect())
}

fn skew(ev: &Eval, args: &[Expr]) -> FnResult {
    let v = ev.numbers(args)?;
    let n = v.len() as f64;
    if n < 3.0 {
        return Err(ErrorKind::Div0);
    }
    let sum: f64 = scaled(&v, true)?.iter().map(|x| x.powi(3)).sum();
    num(sum * n / ((n - 1.0) * (n - 2.0)))
}

fn skew_p(ev: &Eval, args: &[Expr]) -> FnResult {
    let v = ev.numbers(args)?;
    if v.len() < 3 {
        return Err(ErrorKind::Div0);
    }
    let sum: f64 = scaled(&v, false)?.iter().map(|x| x.powi(3)).sum();
    num(sum / v.len() as f64)
}

fn kurt(ev: &Eval, args: &[Expr]) -> FnResult {
    let v = ev.numbers(args)?;
    let n = v.len() as f64;
    if n < 4.0 {
        return Err(ErrorKind::Div0);
    }
    let sum: f64 = scaled(&v, true)?.iter().map(|x| x.powi(4)).sum();
    let scale = n * (n + 1.0) / ((n - 1.0) * (n - 2.0) * (n - 3.0));
    num(sum * scale - 3.0 * (n - 1.0) * (n - 1.0) / ((n - 2.0) * (n - 3.0)))
}

fn mode_mult(ev: &Eval, args: &[Expr]) -> FnResult {
    let v = ev.numbers(args)?;
    let mut count = std::collections::HashMap::new();
    for x in &v {
        *count.entry((x + 0.0).to_bits()).or_insert(0u32) += 1;
    }
    let most = count.values().copied().max().unwrap_or(0);
    if most < 2 {
        return Err(ErrorKind::NA);
    }
    // In the order they appear.
    let mut found = Vec::new();
    for x in v {
        if count.remove(&(x + 0.0).to_bits()) == Some(most) {
            found.push(x);
        }
    }
    let size = (found.len() as u32, 1);
    Ok(Array::full(ev, size, &mut |r, _| Ok(Value::Number(found[r as usize])))?.operand())
}
