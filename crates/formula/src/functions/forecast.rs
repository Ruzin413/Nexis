//! FORECAST.ETS and its kin: values along a time line, and what follows.

use std::rc::Rc;

use super::normal::quantile;
use super::paired::for_each_pair;
use super::{Def, FnResult, num, some};
use crate::array::View;
use crate::ast::Expr;
use crate::date::{add_months, ymd_from_serial};
use crate::eval::Eval;
use crate::smoothing::{MAX_SEASON, Smoothed, smooth, work};
use crate::value::{Area, ErrorKind};

pub(super) static DEFS: &[Def] = &[
    some("FORECAST.ETS", 3, 6, "1..1", ets),
    some("FORECAST.ETS.CONFINT", 3, 7, "1..1", confint),
    some("FORECAST.ETS.SEASONALITY", 2, 4, "..1", seasonality),
    some("FORECAST.ETS.STAT", 3, 6, "..1", stat),
];

/// Most places on a time line, with those that have no value.
const MAX_PLACES: usize = 1 << 20;

/// How the places of a time line follow each other.
#[derive(Clone, Copy, Debug)]
enum Step {
    Same(f64),
    Months { count: i64, ends: bool },
}

/// Values at even steps, and what they continue as.
pub(crate) struct Series {
    first: f64,
    step: Step,
    count: usize,
    date1904: bool,
    fit: Smoothed,
}

/// The `more` times that follow `times`, which are in order and all different.
/// `None` unless they are at even steps with few left out.
pub fn times_after(times: &[f64], more: usize, date1904: bool) -> Option<Vec<f64>> {
    let (first, last) = (*times.first()?, *times.last()?);
    if times.len() < 2 {
        return None;
    }
    let step = Step::of(times, date1904).ok()?;
    let count = step.place(first, last, date1904)? + 1.0;
    if count > MAX_PLACES as f64 || count - times.len() as f64 > 0.3 * count {
        return None;
    }
    let place = |i: usize| step.time(first, count as i64 + i as i64, date1904);
    (0..more).map(place).collect()
}

/// What a series was made from, when it is all in cells: the values, the time
/// line, the season asked for, how gaps are filled and doubles are joined.
pub(crate) type Source = (Area, Area, Option<usize>, bool, u8);

fn whole_day(t: f64) -> Option<i64> {
    (t.fract() == 0.0 && t.abs() < 1e7).then_some(t as i64)
}

impl Step {
    /// The step of times in order, all different.
    fn of(times: &[f64], date1904: bool) -> Result<Step, ErrorKind> {
        if let Some(step) = Self::months(times, date1904) {
            return Ok(step);
        }
        let gaps = times.windows(2).map(|w| w[1] - w[0]);
        let least = gaps.clone().fold(f64::INFINITY, f64::min);
        // The rounding of times of day.
        let even = |gap: f64| {
            let steps = gap / least;
            (steps - steps.round()).abs() < 1e-4 * steps.max(1.0)
        };
        if !least.is_finite() || !gaps.clone().all(even) {
            return Err(ErrorKind::Num);
        }
        // All of it divided by its steps is more exact than one of them.
        let steps: f64 = gaps.map(|gap| (gap / least).round()).sum();
        Ok(Step::Same((times[times.len() - 1] - times[0]) / steps))
    }

    /// Days that are the same one, or the last one, in their months.
    fn months(times: &[f64], date1904: bool) -> Option<Step> {
        let month = |t: f64| {
            let day = whole_day(t)?;
            let (y, m, d) = ymd_from_serial(day, date1904)?;
            let last = ymd_from_serial(day + 1, date1904).is_none_or(|next| next.2 == 1);
            Some((y * 12 + i64::from(m), d, last))
        };
        let (first, day, _) = month(times[0])?;
        let (mut before, mut count) = (first, 0i64);
        let (mut same, mut ends) = (true, true);
        for t in times {
            let (at, d, last) = month(*t)?;
            same &= d == day;
            ends &= last;
            if !same && !ends {
                return None;
            }
            let (mut a, mut b) = (at - before, count);
            while b != 0 {
                (a, b) = (b, a % b);
            }
            (before, count) = (at, a);
        }
        (count > 0).then_some(Step::Months { count, ends })
    }

    /// The time of a place, counted from the first.
    fn time(&self, first: f64, place: i64, date1904: bool) -> Option<f64> {
        match *self {
            Step::Same(step) => Some(first + step * place as f64),
            Step::Months { count, ends } => {
                let months = count.checked_mul(place)?;
                add_months(first as i64, months, ends, date1904).map(|d| d as f64)
            }
        }
    }

    /// The place of a time, with a part of one between two.
    fn place(&self, first: f64, t: f64, date1904: bool) -> Option<f64> {
        let Step::Months { count, .. } = *self else {
            let Step::Same(step) = *self else { return None };
            let place = (t - first) / step;
            let near = place.round();
            let same = (place - near).abs() < 1e-4 * near.abs().max(1.0);
            return Some(if same { near } else { place });
        };
        // Months are at most 31 days long, so this is not too far.
        let mut place = ((t - first) / (31.0 * count as f64)).floor() as i64;
        let mut from = self.time(first, place, date1904)?;
        loop {
            let to = self.time(first, place + 1, date1904)?;
            if t < to {
                return Some(place as f64 + (t - from) / (to - from));
            }
            // Whole years at once for a time far away.
            let years = ((t - to) / 366.0 * 12.0 / count as f64).floor().max(0.0) as i64;
            place += 1 + years;
            from = self.time(first, place, date1904)?;
        }
    }
}

/// Joins what is at the same time: average, count, count of all, largest,
/// middle, smallest, sum.
fn join(values: &mut [f64], how: u8) -> f64 {
    let n = values.len() as f64;
    match how {
        1 => values.iter().sum::<f64>() / n,
        2 | 3 => n,
        4 => values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        5 => {
            values.sort_by(f64::total_cmp);
            let half = values.len() / 2;
            match values.len() % 2 {
                1 => values[half],
                _ => (values[half - 1] + values[half]) / 2.0,
            }
        }
        6 => values.iter().copied().fold(f64::INFINITY, f64::min),
        _ => values.iter().sum(),
    }
}

impl Series {
    fn new(
        mut pairs: Vec<(f64, f64)>,
        season: Option<usize>,
        fill: bool,
        how: u8,
        date1904: bool,
        charge: &dyn Fn(u64) -> Result<(), ErrorKind>,
    ) -> Result<Series, ErrorKind> {
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut times, mut values) = (Vec::new(), Vec::new());
        let mut together = Vec::new();
        for same in pairs.chunk_by(|a, b| a.0 == b.0) {
            together.clear();
            together.extend(same.iter().map(|p| p.1));
            times.push(same[0].0);
            values.push(join(&mut together, how));
        }
        if times.len() < 2 {
            return Err(ErrorKind::Div0);
        }
        let step = Step::of(&times, date1904)?;
        let place = |t: f64| step.place(times[0], t, date1904).ok_or(ErrorKind::Num);
        let count = place(times[times.len() - 1])? + 1.0;
        let gaps = count - times.len() as f64;
        if count > MAX_PLACES as f64 || gaps > 0.3 * count {
            return Err(ErrorKind::Num);
        }
        let mut y: Vec<f64> = Vec::with_capacity(count as usize);
        for (t, v) in times.iter().zip(&values) {
            let missing = (place(*t)? as usize).saturating_sub(y.len());
            let before = y.last().copied().unwrap_or(*v);
            for i in 1..=missing {
                let part = i as f64 / (missing + 1) as f64;
                y.push(if fill {
                    before + (v - before) * part
                } else {
                    0.0
                });
            }
            y.push(*v);
        }
        charge(work(y.len()))?;
        Ok(Series {
            first: times[0],
            step,
            count: y.len(),
            date1904,
            fit: smooth(&y, season),
        })
    }

    /// The series of a function whose values are argument `i`, the time line
    /// the next one and the last three from `rest` on.
    fn read(
        ev: &Eval,
        args: &[Expr],
        i: usize,
        season: Option<&Expr>,
        rest: usize,
    ) -> Result<Rc<Series>, ErrorKind> {
        let season = match ev.opt_number(season, 1.0)?.trunc() {
            s if s < 0.0 => return Err(ErrorKind::Num),
            1.0 => None,
            s => Some((s as usize).min(MAX_SEASON + 1)),
        };
        let fill = match ev.opt_number(args.get(rest), 1.0)?.trunc() {
            0.0 => false,
            1.0 => true,
            _ => return Err(ErrorKind::Num),
        };
        let how = ev.opt_number(args.get(rest + 1), 1.0)?.trunc();
        if !(1.0..=7.0).contains(&how) {
            return Err(ErrorKind::Num);
        }
        let how = how as u8;
        let source = match (View::new(ev, &args[i])?, View::new(ev, &args[i + 1])?) {
            (View::Area(v, _), View::Area(t, _)) => Some((v, t, season, fill, how)),
            _ => None,
        };
        let cache = ev.state.cache.zip(source);
        if let Some(known) = cache.and_then(|(c, s)| c.series(&s)) {
            return known;
        }
        let mut pairs = Vec::new();
        let read = for_each_pair(ev, &args[i + 1], &args[i], &mut |t, v, times| {
            // More than fit only make too many places.
            let room = MAX_PLACES * 2 - pairs.len();
            pairs.extend(std::iter::repeat_n((t, v), (times as usize).min(room)));
        });
        let charge = |n| ev.charge(n);
        let made = read
            .and_then(|()| Series::new(pairs, season, fill, how, ev.date1904(), &charge))
            .map(Rc::new);
        if let Some((cache, source)) = cache {
            cache.remember_series(source, &made);
        }
        made
    }

    /// The steps from the last value to a time.
    fn steps(&self, t: f64) -> Result<f64, ErrorKind> {
        if t < self.first {
            return Err(ErrorKind::Num);
        }
        let place = self.step.place(self.first, t, self.date1904);
        let place = place.filter(|p| *p < 1e9).ok_or(ErrorKind::Num)?;
        Ok(place - (self.count - 1) as f64)
    }

    /// Places it takes to remember it, as cells.
    pub fn size(&self) -> usize {
        self.fit.season + 32
    }
}

fn ets(ev: &Eval, args: &[Expr]) -> FnResult {
    let target = ev.number(&args[0])?;
    let series = Series::read(ev, args, 1, args.get(3), 4)?;
    num(series.fit.at(series.steps(target)?))
}

fn confint(ev: &Eval, args: &[Expr]) -> FnResult {
    let target = ev.number(&args[0])?;
    let sure = ev.opt_number(args.get(3), 0.95)?;
    if !(0.0..1.0).contains(&sure) {
        return Err(ErrorKind::Num);
    }
    let series = Series::read(ev, args, 1, args.get(4), 5)?;
    let z = quantile((1.0 + sure) / 2.0);
    num(series.fit.margin(series.steps(target)?, z))
}

fn seasonality(ev: &Eval, args: &[Expr]) -> FnResult {
    let series = Series::read(ev, args, 0, None, 2)?;
    num(match series.fit.season {
        1 => 0.0,
        m => m as f64,
    })
}

fn stat(ev: &Eval, args: &[Expr]) -> FnResult {
    let what = ev.number(&args[2])?.trunc();
    let series = Series::read(ev, args, 0, args.get(3), 4)?;
    let fit = &series.fit;
    num(match what {
        1.0..=3.0 => fit.weights[what as usize - 1],
        4.0 => fit.mase.ok_or(ErrorKind::Div0)?,
        5.0 => fit.smape,
        6.0 => fit.mae,
        7.0 => fit.rmse,
        8.0 => {
            let second = series.step.time(series.first, 1, series.date1904);
            second.ok_or(ErrorKind::Num)? - series.first
        }
        _ => return Err(ErrorKind::Num),
    })
}
