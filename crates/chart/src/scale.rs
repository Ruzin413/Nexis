//! Value axes: their range, and round steps between ticks.

/// More ticks than this and a stated unit is ignored.
const MAX_TICKS: f64 = 500.0;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Limits {
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub unit: Option<f64>,
    pub log: Option<f64>,
    /// Always show zero.
    pub zero: bool,
    /// Shares of 100%: no room above the full stack.
    pub percent: bool,
    /// The most steps there is room for.
    pub steps: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Scale {
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub log: Option<f64>,
}

/// The smallest of 1, 2, 5 times a power of ten that is at least `raw`.
fn round_up(raw: f64) -> f64 {
    let e = raw.log10().floor() as i32;
    for (m, e) in [(1.0, e), (2.0, e), (5.0, e), (1.0, e + 1)] {
        let step = power(m, e);
        if step >= raw * (1.0 - 1e-9) {
            return step;
        }
    }
    power(2.0, e + 1)
}

/// `m` times ten to the `e`, as exact as it gets.
fn power(m: f64, e: i32) -> f64 {
    if e < 0 {
        m / 10f64.powi(-e)
    } else {
        m * 10f64.powi(e)
    }
}

/// Drops the noise of adding up steps: 0.30000000000000004 becomes 0.3.
fn clean(v: f64, step: f64) -> f64 {
    let decimals = 4.0 - step.abs().log10().floor();
    if (0.0..=300.0).contains(&decimals) {
        let text = format!("{v:.*}", decimals as usize);
        text.parse().unwrap_or(v)
    } else {
        v
    }
}

impl Scale {
    /// Fits data between `lo` and `hi`, by the rules Microsoft gives for
    /// Excel: 5% of room past the data, and zero in view unless the data
    /// spans less than a sixth of its size.
    pub fn new(data: Option<(f64, f64)>, l: &Limits) -> Scale {
        let ok = |v: &f64| v.is_finite() && v.abs() <= 1e291;
        // Too small to divide by is as good as zero.
        let limit = |v: Option<f64>| v.filter(ok).map(|v| if v.abs() < 1e-290 { 0.0 } else { v });
        let (mut min, mut max) = (limit(l.min), limit(l.max));
        if let (Some(a), Some(b)) = (min, max)
            && (b - a) <= b.abs().max(a.abs()) * 1e-9
        {
            (min, max) = (None, None);
        }
        if let Some(base) = l.log {
            return Scale::log(data, min, max, base);
        }
        let (mut lo, mut hi) = data.filter(|(a, b)| ok(a) && ok(b)).unwrap_or((0.0, 1.0));
        // Spans too small to tell apart, or to divide.
        let size = lo.abs().max(hi.abs());
        if size < 1e-290 {
            (lo, hi) = (0.0, if data.is_some() { 0.0 } else { 1.0 });
        }
        let spread = hi - lo;
        let flat = spread <= size * 1e-9;
        if l.percent {
            (lo, hi) = (lo.min(0.0), hi.max(0.0));
        } else if l.zero || lo * hi <= 0.0 || flat || spread > size / 6.0 {
            let (a, b) = (lo.min(0.0), hi.max(0.0));
            let room = (b - a) * 0.05;
            lo = if a < 0.0 { a - room } else { 0.0 };
            hi = if b > 0.0 { b + room } else { 0.0 };
        } else if lo > 0.0 {
            (lo, hi) = (lo - spread / 2.0, hi + spread * 0.05);
        } else {
            (lo, hi) = (lo - spread * 0.05, hi + spread / 2.0);
        }
        lo = min.unwrap_or(lo);
        hi = max.unwrap_or(hi);
        if hi - lo <= lo.abs().max(hi.abs()) * 1e-9 {
            // Nothing between them: one unit of room on the free side.
            let room = lo
                .abs()
                .max(hi.abs())
                .max(if size > 0.0 { 0.0 } else { 1.0 });
            let room = if room == 0.0 { 1.0 } else { room };
            if max.is_some() && min.is_none() {
                lo = hi - room;
            } else {
                hi = lo + room;
            }
        }
        let unit = l
            .unit
            .filter(|u| u.is_finite() && *u > 0.0 && (hi - lo) / u <= MAX_TICKS);
        let steps = l.steps.max(1) as f64;
        let mut step = unit.unwrap_or_else(|| round_up((hi - lo) / steps));
        for _ in 0..8 {
            let bottom = min.unwrap_or_else(|| (lo / step + 1e-9).floor() * step);
            let top = max.unwrap_or_else(|| {
                let from = min.unwrap_or(0.0);
                from + ((hi - from) / step - 1e-9).ceil() * step
            });
            let (bottom, top) = (clean(bottom, step), clean(top, step));
            let fits = (top - bottom) / step <= steps + 1e-6;
            if unit.is_some() || fits || (bottom < 0.0 && top > 0.0 && steps < 2.0) {
                return Scale {
                    min: bottom,
                    max: top.max(bottom + step * 1e-3),
                    step,
                    log: None,
                };
            }
            step = round_up(step * 1.01);
        }
        Scale {
            min: lo,
            max: hi,
            step: hi - lo,
            log: None,
        }
    }

    fn log(data: Option<(f64, f64)>, min: Option<f64>, max: Option<f64>, base: f64) -> Scale {
        let positive = |v: f64| (v >= 1e-290).then_some(v.min(1e290));
        let lo = data.and_then(|d| positive(d.0)).unwrap_or(1.0);
        let hi = data.and_then(|d| positive(d.1)).unwrap_or(base).max(lo);
        let down = |v: f64| base.powf((v.ln() / base.ln() + 1e-9).floor());
        let up = |v: f64| base.powf((v.ln() / base.ln() - 1e-9).ceil());
        let min = min.and_then(positive).unwrap_or_else(|| down(lo.min(1.0)));
        let mut max = max.and_then(positive).unwrap_or_else(|| up(hi));
        if max <= min * 1.000_001 {
            max = min * base;
        }
        Scale {
            min,
            max,
            step: base,
            log: Some(base),
        }
    }

    /// Where `v` lies: 0 at the minimum, 1 at the maximum, and outside that
    /// past the ends. None on a logarithmic axis for zero and below.
    pub fn at(&self, v: f64) -> Option<f64> {
        let f = match self.log {
            Some(_) if v <= 0.0 => return None,
            Some(_) => (v.ln() - self.min.ln()) / (self.max.ln() - self.min.ln()),
            None => (v - self.min) / (self.max - self.min),
        };
        f.is_finite().then(|| f.clamp(-1e6, 1e6))
    }

    pub fn ticks(&self, most: usize) -> Vec<f64> {
        if let Some(base) = self.log {
            let count = ((self.max.ln() - self.min.ln()) / base.ln() + 1e-9).floor();
            let count = count.clamp(0.0, 2000.0) as usize;
            let every = (count / most.max(1) + 1).max(1);
            return (0..=count)
                .step_by(every)
                .map(|k| {
                    // In two halves: the whole power may overflow.
                    let half = (k / 2) as i32;
                    let v = self.min * base.powi(half) * base.powi(k as i32 - half);
                    clean(v, v)
                })
                .collect();
        }
        let count = ((self.max - self.min) / self.step + 1e-6).floor();
        let count = count.clamp(0.0, MAX_TICKS) as usize;
        (0..=count)
            .map(|k| clean(self.min + k as f64 * self.step, self.step))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn auto(lo: f64, hi: f64) -> (f64, f64, f64) {
        let l = Limits {
            steps: 10,
            ..Limits::default()
        };
        let s = Scale::new(Some((lo, hi)), &l);
        (s.min, s.max, s.step)
    }

    #[test]
    fn ranges_are_the_ones_excel_picks() {
        assert_eq!(auto(10.0, 30.0), (0.0, 35.0, 5.0));
        assert_eq!(auto(1.8, 5.0), (0.0, 6.0, 1.0));
        assert_eq!(auto(1.0, 9.0), (0.0, 10.0, 1.0));
        assert_eq!(auto(20.0, 90.0), (0.0, 100.0, 10.0));
        assert_eq!(auto(0.0, 100.0), (0.0, 120.0, 20.0));
        assert_eq!(auto(-20.0, 30.0), (-30.0, 40.0, 10.0));
        assert_eq!(auto(-9.0, -1.0), (-10.0, 0.0, 1.0));
        // Close together: the axis leaves zero.
        assert_eq!(auto(95.0, 100.0), (92.0, 101.0, 1.0));
        assert_eq!(auto(5.0, 5.0), (0.0, 6.0, 1.0));
        assert_eq!(auto(0.0, 0.0), (0.0, 1.0, 0.1));
    }

    #[test]
    fn ticks_are_exact_and_stated_limits_hold() {
        let l = Limits {
            min: Some(0.0),
            max: Some(0.5),
            steps: 10,
            ..Limits::default()
        };
        let s = Scale::new(Some((0.1, 9.0)), &l);
        assert_eq!(s.ticks(10)[..4], [0.0, 0.05, 0.1, 0.15]);
        assert_eq!(s.max, 0.5);
        let l = Limits {
            min: Some(1.0),
            max: Some(10.0),
            unit: Some(4.0),
            steps: 10,
            ..Limits::default()
        };
        assert_eq!(Scale::new(None, &l).ticks(10), [1.0, 5.0, 9.0]);
        let l = Limits {
            percent: true,
            zero: true,
            steps: 10,
            ..Limits::default()
        };
        let s = Scale::new(Some((0.0, 1.0)), &l);
        assert_eq!((s.min, s.max, s.step), (0.0, 1.0, 0.1));
        let l = Limits {
            log: Some(10.0),
            steps: 10,
            ..Limits::default()
        };
        let s = Scale::new(Some((3.0, 2500.0)), &l);
        assert_eq!(s.ticks(10), [1.0, 10.0, 100.0, 1000.0, 10000.0]);
        assert!((s.at(100.0).unwrap() - 0.5).abs() < 1e-12);
        assert_eq!(s.at(0.0), None);
    }

    fn any_value() -> impl Strategy<Value = f64> {
        prop_oneof![
            any::<f64>(),
            -1e3..1e3,
            Just(1e290),
            Just(-1e290),
            Just(0.0)
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2000))]
        #[test]
        fn any_range_gives_a_usable_axis(
            a in any_value(), b in any_value(),
            min in prop::option::of(any_value()), max in prop::option::of(any_value()),
            unit in prop::option::of(any_value()), log in prop::option::of(2.0..1000.0),
            zero: bool, steps in 0usize..12,
        ) {
            let l = Limits { min, max, unit, log, zero, percent: false, steps };
            let s = Scale::new(Some((a.min(b), a.max(b))), &l);
            prop_assert!(s.min.is_finite() && s.max.is_finite() && s.max > s.min, "{s:?}");
            let t = s.ticks(steps);
            prop_assert!(!t.is_empty() && t.len() <= 2001);
            prop_assert!(t.iter().all(|v| v.is_finite()));
            prop_assert!(s.at(a).is_none_or(f64::is_finite));
        }
    }
}
