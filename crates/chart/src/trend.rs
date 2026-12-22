//! Trend lines: the curve that fits a series best, and its equation.

use crate::model::TrendKind;

enum Curve {
    /// Of `(x - middle) / width`, lowest power first.
    Powers {
        by: Vec<f64>,
        middle: f64,
        width: f64,
    },
    /// a·e^(bx)
    Exponential(f64, f64),
    /// a·ln x + b
    Logarithmic(f64, f64),
    /// a·x^b
    Power(f64, f64),
}

pub(crate) struct Fit {
    curve: Curve,
    /// The square of the correlation, 1 for a perfect fit.
    pub r2: f64,
}

impl Fit {
    /// None when no such curve fits: too few points, or numbers it cannot
    /// have, such as a negative one under a logarithm.
    pub fn new(kind: TrendKind, points: &[(f64, f64)], intercept: Option<f64>) -> Option<Fit> {
        let logs = |v: f64| (v > 0.0).then(|| v.ln());
        let all = |f: &dyn Fn(f64, f64) -> Option<(f64, f64)>| -> Option<Vec<(f64, f64)>> {
            points.iter().map(|p| f(p.0, p.1)).collect()
        };
        let line = |points: Vec<(f64, f64)>, fixed: Option<f64>| {
            let (terms, r2) = least_squares(&points, 1, fixed)?;
            let [b, a] = expand(&terms.0, terms.1, terms.2)[..] else {
                return None;
            };
            Some((a, b, r2))
        };
        let (curve, r2) = match kind {
            TrendKind::Linear | TrendKind::Polynomial(_) => {
                let order = match kind {
                    TrendKind::Polynomial(n) => n.clamp(2, 6) as usize,
                    _ => 1,
                };
                let ((by, middle, width), r2) = least_squares(points, order, intercept)?;
                (Curve::Powers { by, middle, width }, r2)
            }
            TrendKind::Exponential => {
                let fixed = match intercept {
                    Some(v) => Some(logs(v)?),
                    None => None,
                };
                let (a, b, r2) = line(all(&|x, y| Some((x, logs(y)?)))?, fixed)?;
                (Curve::Exponential(b.exp(), a), r2)
            }
            TrendKind::Logarithmic => {
                let (a, b, r2) = line(all(&|x, y| Some((logs(x)?, y)))?, None)?;
                (Curve::Logarithmic(a, b), r2)
            }
            TrendKind::Power => {
                let (a, b, r2) = line(all(&|x, y| Some((logs(x)?, logs(y)?)))?, None)?;
                (Curve::Power(b.exp(), a), r2)
            }
            TrendKind::MovingAverage(_) => return None,
        };
        Some(Fit { curve, r2 })
    }

    pub fn at(&self, x: f64) -> Option<f64> {
        let y = match &self.curve {
            Curve::Powers { by, middle, width } => {
                let u = (x - middle) / width;
                by.iter().rev().fold(0.0, |sum, c| sum * u + c)
            }
            Curve::Exponential(a, b) => a * (b * x).exp(),
            Curve::Logarithmic(a, b) => a * (x > 0.0).then(|| x.ln())? + b,
            Curve::Power(a, b) => a * (x > 0.0).then(|| x.powf(*b))?,
        };
        y.is_finite().then_some(y)
    }

    pub fn equation(&self) -> String {
        let plus = |v: f64| match v < 0.0 {
            true => format!(" - {}", short(-v)),
            false => format!(" + {}", short(v)),
        };
        match &self.curve {
            Curve::Powers { by, middle, width } => {
                let terms = expand(by, *middle, *width);
                let mut out = String::new();
                for (n, v) in terms.iter().enumerate().rev() {
                    if *v == 0.0 && terms.len() > 1 {
                        continue;
                    }
                    let first = out.is_empty();
                    out += &match first {
                        true => short(*v),
                        false => plus(*v),
                    };
                    // One x is x.
                    if n > 0 && short(v.abs()) == "1" {
                        out.pop();
                    }
                    if n > 0 {
                        out.push('x');
                    }
                    if n > 1 {
                        out.push(['²', '³', '⁴', '⁵', '⁶'][(n - 2).min(4)]);
                    }
                }
                format!("y = {}", if out.is_empty() { "0" } else { &out })
            }
            Curve::Exponential(a, b) => format!("y = {}e^({}x)", short(*a), short(*b)),
            Curve::Logarithmic(a, b) => format!("y = {}ln(x){}", short(*a), plus(*b)),
            Curve::Power(a, b) => format!("y = {}x^({})", short(*a), short(*b)),
        }
    }
}

/// Five digits that matter, without zeros at the end.
pub(crate) fn short(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let e = v.abs().log10().floor();
    if !(-4.0..10.0).contains(&e) {
        let text = format!("{v:.4E}");
        let (m, e) = text.split_once('E').unwrap_or((&text, "0"));
        let (sign, e) = match e.strip_prefix('-') {
            Some(e) => ('-', e),
            None => ('+', e),
        };
        return format!("{}E{sign}{e:0>2}", trimmed(m));
    }
    let text = format!("{v:.*}", (4.0 - e).max(0.0) as usize);
    trimmed(&text).to_string()
}

fn trimmed(text: &str) -> &str {
    match text.contains('.') {
        true => text.trim_end_matches('0').trim_end_matches('.'),
        false => text,
    }
}

type Terms = (Vec<f64>, f64, f64);

/// The polynomial of `order` nearest to the points, in a variable that runs
/// from about -1 to 1 so that high powers stay exact.
fn least_squares(
    points: &[(f64, f64)],
    order: usize,
    intercept: Option<f64>,
) -> Option<(Terms, f64)> {
    let first = usize::from(intercept.is_some());
    let size = order + 1 - first;
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for p in points {
        (lo, hi) = (lo.min(p.0), hi.max(p.0));
    }
    if points.len() < size || !(lo.is_finite() && hi.is_finite()) {
        return None;
    }
    // A fixed value at zero needs zero to stay where it is.
    let (middle, width) = match intercept {
        Some(_) => (0.0, lo.abs().max(hi.abs())),
        None => ((lo + hi) / 2.0, (hi - lo) / 2.0),
    };
    if width <= 0.0 || !width.is_finite() {
        return None;
    }
    let base = intercept.unwrap_or(0.0);
    let mut m = vec![vec![0.0; size + 1]; size];
    for (x, y) in points {
        let u = (x - middle) / width;
        let powers: Vec<f64> = (0..size).map(|k| u.powi((k + first) as i32)).collect();
        for (row, a) in m.iter_mut().zip(&powers) {
            for (cell, b) in row.iter_mut().zip(&powers) {
                *cell += a * b;
            }
            row[size] += a * (y - base);
        }
    }
    let mut by = solve(m)?;
    if intercept.is_some() {
        by.insert(0, base);
    }
    let mean = match intercept {
        Some(_) => 0.0,
        None => points.iter().map(|p| p.1).sum::<f64>() / points.len() as f64,
    };
    let (mut off, mut all) = (0.0, 0.0);
    for (x, y) in points {
        let u = (x - middle) / width;
        let near = by.iter().rev().fold(0.0, |sum, c| sum * u + c);
        off += (y - near).powi(2);
        all += (y - mean).powi(2);
    }
    let r2 = if all > 0.0 { 1.0 - off / all } else { 1.0 };
    let fine = r2.is_finite() && by.iter().all(|v| v.is_finite());
    fine.then_some(((by, middle, width), r2))
}

/// Gauss with the largest pivot; the last column is the right side.
fn solve(mut m: Vec<Vec<f64>>) -> Option<Vec<f64>> {
    let n = m.len();
    for c in 0..n {
        let best = (c..n).max_by(|a, b| m[*a][c].abs().total_cmp(&m[*b][c].abs()))?;
        m.swap(c, best);
        let pivot = m[c].clone();
        // What is left of a column that says nothing new is only noise.
        if pivot[c].is_nan() || pivot[c].abs() < 1e-11 {
            return None;
        }
        for (r, row) in m.iter_mut().enumerate() {
            if r != c {
                let f = row[c] / pivot[c];
                row.iter_mut().zip(&pivot).for_each(|(a, b)| *a -= f * b);
            }
        }
    }
    Some((0..n).map(|i| m[i][n] / m[i][i]).collect())
}

/// The same polynomial in powers of x itself.
fn expand(by: &[f64], middle: f64, width: f64) -> Vec<f64> {
    let mut out = vec![0.0; by.len()];
    for c in by.iter().rev() {
        for k in (0..out.len()).rev() {
            let lower = if k > 0 { out[k - 1] } else { 0.0 };
            out[k] = (lower - middle * out[k]) / width;
        }
        out[0] += c;
    }
    // Noise next to the terms that matter.
    let largest = out.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    for v in &mut out {
        if v.abs() < largest * 1e-13 {
            *v = 0.0;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const POINTS: [(f64, f64); 5] = [(1.0, 2.0), (2.0, 4.0), (3.0, 5.0), (4.0, 4.0), (5.0, 5.0)];

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6 * b.abs().max(1.0), "{a} is not {b}");
    }

    #[test]
    fn a_line_and_its_fit_are_the_textbook_ones() {
        let f = Fit::new(TrendKind::Linear, &POINTS, None).unwrap();
        assert_eq!(f.equation(), "y = 0.6x + 2.2");
        near(f.r2, 0.6);
        near(f.at(6.0).unwrap(), 5.8);
        // Through zero: the slope is the sum of xy over the sum of xx.
        let f = Fit::new(TrendKind::Linear, &POINTS, Some(0.0)).unwrap();
        assert_eq!(f.equation(), "y = 1.2x");
        near(f.at(5.0).unwrap(), 6.0);
    }

    #[test]
    fn curves_find_what_made_the_points() {
        let made = |f: &dyn Fn(f64) -> f64| -> Vec<(f64, f64)> {
            (1..8).map(|x| (x as f64, f(x as f64))).collect()
        };
        let fit = |kind, p: &[(f64, f64)]| {
            let f = Fit::new(kind, p, None).unwrap();
            near(f.r2, 1.0);
            f.equation()
        };
        let cubic = made(&|x| x * x * x - 4.0 * x * x + 0.5);
        assert_eq!(fit(TrendKind::Polynomial(3), &cubic), "y = x³ - 4x² + 0.5");
        let falls = made(&|x| 11.0 - x);
        assert_eq!(fit(TrendKind::Linear, &falls), "y = -x + 11");
        let e = made(&|x| 2.0 * (0.5 * x).exp());
        assert_eq!(fit(TrendKind::Exponential, &e), "y = 2e^(0.5x)");
        let l = made(&|x| 3.0 * x.ln() - 1.0);
        assert_eq!(fit(TrendKind::Logarithmic, &l), "y = 3ln(x) - 1");
        let p = made(&|x| 1.5 * x.powf(2.5));
        assert_eq!(fit(TrendKind::Power, &p), "y = 1.5x^(2.5)");
        // Years are far from zero.
        let years: Vec<_> = (0..20)
            .map(|i| (2000.0 + i as f64, 3.0 * i as f64 * i as f64))
            .collect();
        let f = Fit::new(TrendKind::Polynomial(2), &years, None).unwrap();
        near(f.at(2030.0).unwrap(), 2700.0);
    }

    #[test]
    fn no_curve_where_none_can_be() {
        let below = [(1.0, -1.0), (2.0, 3.0)];
        assert!(Fit::new(TrendKind::Exponential, &below, None).is_none());
        assert!(Fit::new(TrendKind::Linear, &[(1.0, 1.0)], None).is_none());
        assert!(Fit::new(TrendKind::Linear, &[(1.0, 1.0), (1.0, 2.0)], None).is_none());
        assert!(Fit::new(TrendKind::Polynomial(6), &POINTS, None).is_none());
    }

    #[test]
    fn numbers_are_short() {
        for (v, text) in [
            (1234.5678, "1234.6"),
            (0.000012345, "1.2345E-05"),
            (0.5, "0.5"),
            (-20.0, "-20"),
            (3e12, "3E+12"),
        ] {
            assert_eq!(short(v), text);
        }
    }
}
