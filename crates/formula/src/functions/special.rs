//! The gamma, beta and error functions the distributions are made of.

use std::f64::consts::PI;

/// ln Γ(x) for x > 0.
pub(super) fn ln_gamma(x: f64) -> f64 {
    let (at, product) = shifted(x);
    stirling(at) - product.ln()
}

/// Moves `x` up to where Stirling's series is exact: Γ(x) = Γ(at) / product.
fn shifted(x: f64) -> (f64, f64) {
    let (mut at, mut product) = (x, 1.0);
    while at < 15.0 {
        product *= at;
        at += 1.0;
    }
    (at, product)
}

fn stirling(x: f64) -> f64 {
    let y = 1.0 / (x * x);
    let series = 1.0 / 12.0
        - y * (1.0 / 360.0
            - y * (1.0 / 1260.0 - y * (1.0 / 1680.0 - y * (1.0 / 1188.0 - y * 691.0 / 360_360.0))));
    (x - 0.5) * x.ln() - x + 0.5 * (2.0 * PI).ln() + series / x
}

/// Γ(x), infinite or NaN where it has no value.
pub(super) fn gamma(x: f64) -> f64 {
    if x.fract() == 0.0 {
        return match x {
            x if x <= 0.0 => f64::NAN,
            x if x > 171.0 => f64::INFINITY,
            x => (1..x as u32).map(f64::from).product(),
        };
    }
    if x < 0.5 {
        return PI / ((PI * x).sin() * gamma(1.0 - x));
    }
    let (at, product) = shifted(x);
    stirling(at).exp() / product
}

/// The parts of the gamma distribution below and above `x`, each exact also
/// where it is tiny.
pub(super) fn gamma_parts(a: f64, x: f64) -> (f64, f64) {
    if x <= 0.0 {
        return (0.0, 1.0);
    }
    if x.is_infinite() {
        return (1.0, 0.0);
    }
    let front = (a * x.ln() - x - ln_gamma(a)).exp();
    if x < a + 1.0 {
        let (mut term, mut sum, mut k) = (1.0 / a, 1.0 / a, a);
        for _ in 0..100_000 {
            k += 1.0;
            term *= x / k;
            sum += term;
            if term < sum * 1e-17 {
                break;
            }
        }
        let below = front * sum;
        return (below, 1.0 - below);
    }
    let above = front * fraction(x + 1.0 - a, |i| (-i * (i - a), x + 2.0 * i + 1.0 - a));
    (1.0 - above, above)
}

/// 1/(b0 + a1/(b1 + a2/(b2 + …))) from the front, as Lentz does it.
fn fraction(b0: f64, step: impl Fn(f64) -> (f64, f64)) -> f64 {
    const TINY: f64 = 1e-300;
    let solid = |x: f64| if x.abs() < TINY { TINY } else { x };
    let mut c = 1.0 / TINY;
    let mut d = 1.0 / solid(b0);
    let mut h = d;
    let mut i = 0.0;
    for _ in 0..100_000 {
        i += 1.0;
        let (a, b) = step(i);
        d = 1.0 / solid(a * d + b);
        c = solid(b + a / c);
        let change = c * d;
        h *= change;
        if (change - 1.0).abs() < 1e-16 {
            break;
        }
    }
    h
}

pub(super) fn ln_beta(a: f64, b: f64) -> f64 {
    ln_gamma(a) + ln_gamma(b) - ln_gamma(a + b)
}

/// The parts of the beta distribution below and above `x`. `y` is 1 - x,
/// given apart because it can be known better.
pub(super) fn beta_parts(a: f64, b: f64, x: f64, y: f64) -> (f64, f64) {
    if x <= 0.0 {
        return (0.0, 1.0);
    }
    if y <= 0.0 {
        return (1.0, 0.0);
    }
    if x > (a + 1.0) / (a + b + 2.0) {
        let (below, above) = beta_parts_near(b, a, y, x);
        return (above, below);
    }
    beta_parts_near(a, b, x, y)
}

fn beta_parts_near(a: f64, b: f64, x: f64, y: f64) -> (f64, f64) {
    let front = (a * x.ln() + b * y.ln() - ln_beta(a, b)).exp() / a;
    // The fraction starts with 1, and its steps go two and two.
    let below = front
        * fraction(1.0, |i| {
            let m = (i / 2.0).trunc();
            let top = if i % 2.0 == 1.0 {
                -(a + m) * (a + b + m) * x / ((a + 2.0 * m) * (a + 2.0 * m + 1.0))
            } else {
                m * (b - m) * x / ((a + 2.0 * m - 1.0) * (a + 2.0 * m))
            };
            (top, 1.0)
        });
    (below, 1.0 - below)
}

pub(super) fn erf(x: f64) -> f64 {
    gamma_parts(0.5, x * x).0.copysign(x)
}

pub(super) fn erfc(x: f64) -> f64 {
    let (below, above) = gamma_parts(0.5, x * x);
    if x < 0.0 { 1.0 + below } else { above }
}

/// The place where a rising function reaches `p`, between `low` and `high`,
/// which may be infinite.
pub(super) fn reached(rising: impl Fn(f64) -> f64, p: f64, low: f64, high: f64) -> f64 {
    let (mut low, mut high) = (low, high);
    if low.is_infinite() {
        low = -1.0;
        while rising(low) > p && low > -1e300 {
            low *= 2.0;
        }
    }
    if high.is_infinite() {
        high = low.max(0.0) + 1.0;
        while rising(high) < p && high < 1e300 {
            high *= 2.0;
        }
    }
    for _ in 0..1100 {
        let middle = low + (high - low) / 2.0;
        if middle <= low || middle >= high {
            break;
        }
        if rising(middle) < p {
            low = middle;
        } else {
            high = middle;
        }
        if high - low <= high.abs().min(low.abs()) * 1e-16 {
            break;
        }
    }
    high
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn near(got: f64, want: f64) {
        assert!(
            (got - want).abs() <= want.abs() * 1e-13,
            "{got:e} is not {want:e}"
        );
    }

    // Values of the NIST Digital Library of Mathematical Functions and
    // Abramowitz and Stegun, by exact formulas where there are some.
    #[test]
    fn known_values() {
        near(gamma(0.5), PI.sqrt());
        near(gamma(-1.5), 4.0 / 3.0 * PI.sqrt());
        near(gamma(6.0), 120.0);
        near(ln_gamma(100.0), 359.134_205_369_575_4);
        // P(1, x) = 1 - e^-x, and Q(3, x) = e^-x (1 + x + x²/2).
        near(gamma_parts(1.0, 0.3).0, -(-0.3f64).exp_m1());
        near(gamma_parts(3.0, 20.0).1, (-20.0f64).exp() * 221.0);
        near(erf(0.5), 0.520_499_877_813_046_5);
        near(erfc(3.0), 2.209_049_699_858_544e-5);
        // I_x(a, 1) = x^a, I_x(1, b) = 1 - (1-x)^b.
        near(beta_parts(3.0, 1.0, 0.2, 0.8).0, 0.008);
        near(beta_parts(1.0, 4.0, 0.9, 0.1).1, 1e-4);
        near(reached(|x| x * x * x, 27.0, 0.0, f64::INFINITY), 3.0);
    }
}
