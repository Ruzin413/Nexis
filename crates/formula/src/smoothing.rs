//! Exponential smoothing with a trend and a season that are added up: what
//! FORECAST.ETS and its kin say about a row of values.
//!
//! Measured in Excel: the first level and trend, what each step adds, how far
//! a forecast may be off, and which errors are reported. How Excel looks for
//! the weights is not known; here those with the smallest squares win, out of
//! the values it uses. The first season comes from moving averages.

/// Weights for the level, the trend and the season.
const LEVELS: [f64; 7] = [0.002, 0.1, 0.126, 0.25, 0.5, 0.75, 0.9];
const LEVELS_IN_SEASON: [f64; 6] = [0.002, 0.126, 0.251, 0.501, 0.751, 0.998];
const TRENDS: [f64; 3] = [0.001, 0.099, 0.249];
const SEASONS: [f64; 5] = [0.001, 0.125, 0.25, 0.5, 0.75];
/// Longest season, that of hours in a year.
pub(crate) const MAX_SEASON: usize = 8760;
/// Most products to look for a season.
const MAX_LOOK: usize = 50_000_000;
/// A season repeats at least this often before it is found.
const CYCLES: usize = 3;
/// From this many values on the last ones are a test.
const TESTED: usize = 12;

/// The state after some values.
#[derive(Clone, Debug)]
struct State {
    level: f64,
    trend: f64,
    /// What each place in the season adds, the first value's place first.
    season: Vec<f64>,
}

/// What a row of values continues as.
#[derive(Clone, Debug)]
pub(crate) struct Smoothed {
    /// For the level, the trend and the season.
    pub weights: [f64; 3],
    /// Values in a season; 1 without one.
    pub season: usize,
    pub mae: f64,
    pub rmse: f64,
    pub smape: f64,
    /// Compared with taking each value for the next; `None` if all are the
    /// same and the forecast is not.
    pub mase: Option<f64>,
    count: usize,
    end: State,
    /// How far forecasts of all known values were off.
    spread: f64,
}

/// The straight line with the smallest squares: at the first value, and what
/// each step adds.
fn line(y: impl Iterator<Item = f64> + Clone) -> (f64, f64) {
    let n = y.clone().count() as f64;
    let mean = y.clone().sum::<f64>() / n;
    let middle = (n - 1.0) / 2.0;
    let (mut xy, mut xx) = (0.0, 0.0);
    for (i, v) in y.enumerate() {
        let x = i as f64 - middle;
        xy += x * (v - mean);
        xx += x * x;
    }
    let slope = if xx > 0.0 { xy / xx } else { 0.0 };
    (mean - slope * middle, slope)
}

/// What each place in a season of `m` values is above or below the rest.
fn pattern(y: &[f64], m: usize) -> Vec<f64> {
    let n = y.len();
    let mut sums = vec![(0.0, 0u32); m];
    let half = m / 2;
    if n >= 2 * m {
        // Against the average of the season around each value.
        let ends = if m % 2 == 0 { 0.5 } else { 1.0 };
        let inner = |t: usize| y[t - half + 1..t + half].iter().sum::<f64>();
        let mut sum = inner(half);
        for t in half..n - half {
            if t > half {
                sum += y[t + half - 1] - y[t - half];
            }
            let around = (sum + ends * (y[t - half] + y[t + half])) / m as f64;
            let place = &mut sums[t % m];
            *place = (place.0 + y[t] - around, place.1 + 1);
        }
    } else {
        let (first, slope) = line(y.iter().copied());
        for (t, v) in y.iter().enumerate() {
            let place = &mut sums[t % m];
            *place = (place.0 + v - first - slope * t as f64, place.1 + 1);
        }
    }
    let mut season: Vec<f64> = sums
        .iter()
        .map(|(sum, count)| sum / f64::from((*count).max(1)))
        .collect();
    let mean = season.iter().sum::<f64>() / m as f64;
    season.iter_mut().for_each(|s| *s -= mean);
    season
}

/// The state before the first value: its forecast is exact.
fn start(y: &[f64], m: usize) -> State {
    let season = match m {
        1 => vec![0.0],
        _ => pattern(y, m),
    };
    let level = y.iter().enumerate().map(|(t, v)| v - season[t % m]);
    let trend = line(level).1;
    State {
        level: y[0] - trend - season[0],
        trend,
        season,
    }
}

/// Goes through the values and tells `f` each and by how much its forecast
/// was off.
fn run(y: &[f64], start: &State, w: [f64; 3], f: &mut dyn FnMut(f64, f64)) -> State {
    let mut s = start.clone();
    let mut place = 0;
    for v in y {
        let guess = s.level + s.trend;
        let error = v - guess - s.season[place];
        f(*v, error);
        s.level = guess + w[0] * error;
        s.trend += w[1] * error;
        s.season[place] += w[2] * error;
        place += 1;
        if place == s.season.len() {
            place = 0;
        }
    }
    s
}

fn all_weights(m: usize) -> Vec<[f64; 3]> {
    let (levels, seasons) = match m {
        1 => (&LEVELS[..], &[0.0][..]),
        _ => (&LEVELS_IN_SEASON[..], &SEASONS[..]),
    };
    let mut out = Vec::new();
    for &level in levels {
        for trend in TRENDS.into_iter().filter(|t| *t < level) {
            let fits = seasons.iter().filter(|s| level + *s < 1.0);
            out.extend(fits.map(|season| [level, trend, *season]));
        }
    }
    out
}

/// About how much work [`smooth`] is for `n` values.
pub(crate) fn work(n: usize) -> u64 {
    let looked = (n * (n / CYCLES).min(MAX_SEASON)).min(MAX_LOOK);
    (n * 90 * 4 + looked) as u64
}

/// The best weights for a season, and the sum of the squared errors.
fn best(y: &[f64], m: usize) -> (State, [f64; 3], f64) {
    let start = start(y, m);
    let (mut chosen, mut least) = (all_weights(m)[0], f64::INFINITY);
    for w in all_weights(m) {
        let mut squares = 0.0;
        run(y, &start, w, &mut |_, e| squares += e * e);
        // What is only rounded better is not better.
        if squares < least * (1.0 - 1e-9) {
            (chosen, least) = (w, squares);
        }
    }
    (start, chosen, least)
}

/// The length of the season that the values show, or 1.
fn find_season(y: &[f64]) -> usize {
    let n = y.len();
    let most = (n / CYCLES).min(MAX_SEASON).min(MAX_LOOK / n.max(1));
    if most < 2 {
        return 1;
    }
    let (first, slope) = line(y.iter().copied());
    let off: Vec<f64> = (0..n).map(|t| y[t] - first - slope * t as f64).collect();
    let all: f64 = off.iter().map(|v| v * v).sum();
    let size = y.iter().fold(0.0, |m: f64, v| m.max(v.abs()));
    if all <= (size * 1e-9).powi(2) * n as f64 {
        return 1;
    }
    // How well the values go together with those `lag` before.
    let like: Vec<f64> = (0..=most + 1)
        .map(|lag| {
            let pairs = off.iter().zip(&off[lag..]);
            pairs.map(|(a, b)| a * b).sum::<f64>() / all
        })
        .collect();
    let peak = |lag: &usize| like[*lag] > like[lag - 1] && like[*lag] >= like[lag + 1];
    let chance = 1.96 / (n as f64).sqrt();
    let mut lags: Vec<usize> = (2..=most)
        .filter(|l| like[*l] > chance && peak(l))
        .collect();
    lags.sort_by(|a, b| like[*b].total_cmp(&like[*a]));
    // A season has to say more than the numbers it takes to describe it.
    let cost = |m: usize| {
        let squares = best(y, m).2.max(f64::MIN_POSITIVE);
        n as f64 * (squares / n as f64).ln() + 2.0 * if m == 1 { 3.0 } else { m as f64 + 4.0 }
    };
    let found = lags.into_iter().take(3).map(|m| (cost(m), m));
    let least = found.min_by(|a, b| a.0.total_cmp(&b.0));
    least.filter(|(c, _)| *c < cost(1)).map_or(1, |(_, m)| m)
}

/// Finds what continues at least two values. `season` is how many make one,
/// `None` to look for it.
pub(crate) fn smooth(y: &[f64], season: Option<usize>) -> Smoothed {
    let n = y.len();
    let season = match season {
        None => find_season(y),
        Some(m) if m >= 2 && m < n && m <= MAX_SEASON => m,
        Some(_) => 1,
    };
    let (start, weights, squares) = best(y, season);
    let from = if n < TESTED { 0 } else { (n * 6).div_ceil(10) };
    let (mut at, mut sum, mut square, mut share) = (0, 0.0, 0.0, 0.0);
    let end = run(y, &start, weights, &mut |v, e| {
        if at >= from {
            sum += e.abs();
            square += e * e;
            let whole = v.abs() + (v - e).abs();
            share += if whole > 0.0 {
                2.0 * e.abs() / whole
            } else {
                0.0
            };
        }
        at += 1;
    });
    let tested = (n - from) as f64;
    let mae = sum / tested;
    let known = if n < TESTED { n } else { from };
    let naive = y[..known].windows(2).map(|w| (w[1] - w[0]).abs());
    let naive = naive.sum::<f64>() / (known - 1) as f64;
    Smoothed {
        weights,
        season,
        mae,
        rmse: (square / tested).sqrt(),
        smape: share / tested,
        mase: match (mae, naive) {
            (0.0, _) => Some(0.0),
            (_, 0.0) => None,
            _ => Some(mae / naive),
        },
        count: n,
        end,
        spread: (squares / n as f64).sqrt(),
    }
}

impl Smoothed {
    /// The value `steps` after the last known one. Between two steps, and
    /// before the end, it is on the line there.
    pub fn at(&self, steps: f64) -> f64 {
        let whole = |h: f64| {
            let m = self.season as i64;
            let place = (self.count as i64 - 1 + h as i64).rem_euclid(m);
            self.end.level + self.end.trend * h + self.end.season[place as usize]
        };
        let (before, part) = (steps.floor(), steps - steps.floor());
        match part {
            0.0 => whole(before),
            _ => whole(before) * (1.0 - part) + whole(before + 1.0) * part,
        }
    }

    /// How far a forecast may be off, for `z` standard deviations.
    pub fn margin(&self, steps: f64, z: f64) -> f64 {
        let before = steps.floor().max(1.0);
        let part = (steps - before).max(0.0);
        let [level, trend, season] = self.weights;
        // The sum for `h - 1` steps in between, by known sums of j and j².
        let grown = |h: f64| {
            let (n, m) = (h - 1.0, self.season as f64);
            let mut sum = n * level * level
                + level * trend * n * (n + 1.0)
                + trend * trend * n * (n + 1.0) * (2.0 * n + 1.0) / 6.0;
            if self.season > 1 {
                let k = (n / m).floor();
                let turns = k * (2.0 * level + season) + trend * m * k * (k + 1.0);
                sum += season * turns;
            }
            1.0 + sum
        };
        let grown = match part {
            0.0 => grown(before),
            _ => grown(before) * (1.0 - part) + grown(before + 1.0) * part,
        };
        z * self.spread * grown.sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9 * b.abs().max(1.0), "{a} is not {b}");
    }

    const MONTHS: [f64; 24] = [
        112.0, 118.0, 132.0, 129.0, 121.0, 135.0, 148.0, 148.0, 136.0, 119.0, 104.0, 118.0, 115.0,
        126.0, 141.0, 135.0, 125.0, 149.0, 170.0, 170.0, 158.0, 133.0, 114.0, 140.0,
    ];

    /// All numbers here are from the real Excel.
    #[test]
    fn as_in_excel_without_a_season() {
        let s = smooth(&MONTHS, Some(0));
        assert_eq!(s.weights, [0.9, 0.001, 0.0]);
        near(s.at(1.0), 138.69607025814878);
        near(s.at(1.5), 139.18303349922166);
        near(s.at(0.0), 137.72214377600307);
        near(s.at(-21.0), 117.2696876509428);
        near(s.margin(1.0, 1.959963984540054), 28.342985095907473);
        near(s.margin(2.5, 1.959963984540054), 42.216807321901747);
        near(s.mae, 16.440205364564743);
        near(s.rmse, 18.502643289824206);
        near(s.smape, 0.11733359703302397);
        near(s.mase.unwrap(), 1.587330173130389);
        near(smooth(&MONTHS[..2], Some(0)).at(23.0), 256.0);
    }

    /// Values that repeat exactly go on exactly.
    #[test]
    fn a_season_goes_on() {
        for (m, n) in [(2, 9), (4, 12), (7, 30), (12, 40)] {
            let wave = |t: usize| 3.0 * t as f64 + 20.0 * ((t % m) as f64 - 1.0).abs();
            let y: Vec<f64> = (0..n).map(wave).collect();
            for season in [None, Some(m)] {
                let s = smooth(&y, season);
                assert_eq!(s.season, m);
                for h in 1..=2 * m {
                    let off = s.at(h as f64) - wave(n - 1 + h);
                    assert!(off.abs() < 1e-6, "{m} {n} {h}: {off}");
                }
                assert!(s.margin(3.0, 2.0) < 1e-6);
            }
        }
    }

    #[test]
    fn what_has_no_season() {
        let straight: Vec<f64> = (0..50).map(|t| 5.0 + 0.1 * f64::from(t)).collect();
        assert_eq!(smooth(&straight, None).season, 1);
        assert_eq!(smooth(&[4.0; 40], None).season, 1);
        assert_eq!(smooth(&[4.0; 40], None).mase, Some(0.0));
        assert_eq!(smooth(&MONTHS, Some(24)).season, 1);
        assert_eq!(smooth(&MONTHS, Some(13)).season, 13);
    }

    /// The short sums for the margin are those of the long way.
    #[test]
    fn margins_add_up() {
        let mut s = smooth(&MONTHS, Some(4));
        s.weights = [0.3, 0.02, 0.4];
        for h in 1..30 {
            let term = |j: i32| {
                let turn = if j % 4 == 0 { 0.4 } else { 0.0 };
                (0.3 + 0.02 * f64::from(j) + turn).powi(2)
            };
            let sum: f64 = (1..h).map(term).sum();
            near(s.margin(f64::from(h), 1.0), s.spread * (1.0 + sum).sqrt());
        }
    }
}
