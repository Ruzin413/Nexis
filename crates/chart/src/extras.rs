//! What goes with the points of a chart: bubbles, error bars, trend lines,
//! and the lines and boxes that join series.

use ed_render::{Color, Point, Rect};
use ed_text::Shaper;

use crate::axes::{Group, numbered, x_value};
use crate::draw::{Ctx, Mark, Place};
use crate::ink::{PT, arc, clipped_line, outline, pt};
use crate::model::*;
use crate::stack::Span;
use crate::trend::Fit;

/// Half the width of the end of an error bar.
const CAP: f32 = 4.0;

/// How far error bars reach.
pub(crate) struct Reach<'a> {
    bars: &'a ErrorBars,
    mean: f64,
    deviation: f64,
    count: f64,
}

impl<'a> Reach<'a> {
    pub fn new(bars: &'a ErrorBars, data: &Data) -> Self {
        let mut r = Reach {
            bars,
            mean: 0.0,
            deviation: 0.0,
            count: 0.0,
        };
        if matches!(
            bars.size,
            ErrorSize::Deviation(_) | ErrorSize::StandardError
        ) {
            // Welford: one pass, and exact for large numbers.
            let mut squares = 0.0;
            for v in (0..data.cells.len()).filter_map(|i| data.number(i)) {
                r.count += 1.0;
                let off = v - r.mean;
                r.mean += off / r.count;
                squares += off * (v - r.mean);
            }
            if r.count > 1.0 {
                r.deviation = (squares / (r.count - 1.0)).sqrt();
            }
        }
        r
    }

    /// The ends of the bar of point `i`, whose own value is `v` and which is
    /// drawn at `at`.
    pub fn of(&self, i: usize, v: f64, at: f64) -> (f64, f64) {
        let own = |d: &Data| {
            let i = if d.cells.len() == 1 { 0 } else { i };
            d.number(i).unwrap_or(0.0)
        };
        let (minus, plus, at) = match &self.bars.size {
            ErrorSize::Fixed(d) => (*d, *d, at),
            ErrorSize::Percent(p) => (v.abs() * p / 100.0, v.abs() * p / 100.0, at),
            ErrorSize::Deviation(k) => (k * self.deviation, k * self.deviation, self.mean),
            ErrorSize::StandardError => {
                let e = self.deviation / self.count.max(1.0).sqrt();
                (e, e, at)
            }
            ErrorSize::Custom { plus, minus } => (own(minus), own(plus), at),
        };
        let on = |on: bool, by: f64| if on { by } else { 0.0 };
        (
            at - on(self.bars.minus, minus),
            at + on(self.bars.plus, plus),
        )
    }
}

/// The error bars and trend lines of every series of a plot.
pub(crate) fn fits_and_errors<S: Shaper + ?Sized>(
    cx: &mut Ctx<S>,
    g: &Group,
    r: Rect,
    index: usize,
    spans: &[Vec<Span>],
) {
    let plot = &cx.chart.plots[index];
    if plot.series.iter().any(|s| !s.errors.is_empty()) {
        let mut middles: Vec<Vec<(usize, Point)>> = vec![Vec::new(); plot.series.len()];
        for m in cx.marks.iter().filter(|m| m.plot == index) {
            let at = match m.place {
                Place::Bar(b) => Point::new(b.x + b.w / 2.0, b.y + b.h / 2.0),
                Place::Point(p) => p,
                Place::Slice { .. } => continue,
            };
            if let Some(list) = middles.get_mut(m.series) {
                list.push((m.point, at));
            }
        }
        for ((s, spans), middles) in plot.series.iter().zip(spans).zip(&middles) {
            for bars in &s.errors {
                errors(cx, g, r, s, bars, spans, middles);
            }
        }
    }
    for s in &plot.series {
        for t in &s.trends {
            trend(cx, g, r, plot, s, t);
        }
    }
}

fn errors<S: Shaper + ?Sized>(
    cx: &mut Ctx<S>,
    g: &Group,
    r: Rect,
    s: &Series,
    bars: &ErrorBars,
    spans: &[Span],
    middles: &[(usize, Point)],
) {
    let xs = s.categories.as_ref().filter(|_| !numbered(s));
    if bars.across && (!g.scatter || xs.is_none()) {
        return;
    }
    let reach = Reach::new(bars, xs.filter(|_| bars.across).unwrap_or(&s.values));
    let dark = cx.ink.theme.dark1;
    let color = cx.ink.fill(&bars.shape.line, Some(dark));
    let width = bars.shape.line_width.unwrap_or(0.75) * PT;
    let level = bars.across != g.horizontal;
    for (i, middle) in middles {
        let ends = if bars.across {
            let Some(v) = xs.and_then(|d| d.number(*i)) else {
                continue;
            };
            let (lo, hi) = reach.of(*i, v, v);
            (g.x_at(lo), g.x_at(hi))
        } else {
            let (Some(v), Some(Some((_, to)))) = (s.values.number(*i), spans.get(*i)) else {
                continue;
            };
            let (lo, hi) = reach.of(*i, v, *to);
            (g.y_at(lo), g.y_at(hi))
        };
        // On a logarithmic axis nothing lies below zero.
        let (lo, hi) = (ends.0.unwrap_or(0.0), ends.1.unwrap_or(0.0));
        if lo.max(hi) < 0.0 || lo.min(hi) > 1.0 || lo == hi {
            continue;
        }
        let spot = |f: f64| {
            let f = f.clamp(0.0, 1.0) as f32;
            match level {
                true => Point::new(r.x + f * r.w, middle.y),
                false => Point::new(middle.x, r.y + (1.0 - f) * r.h),
            }
        };
        cx.ink.line(spot(lo), spot(hi), width, color);
        for (f, on) in [(lo, bars.minus), (hi, bars.plus)] {
            if on && bars.caps && (0.0..=1.0).contains(&f) {
                let p = spot(f);
                let (a, b) = match level {
                    true => (Point::new(p.x, p.y - CAP), Point::new(p.x, p.y + CAP)),
                    false => (Point::new(p.x - CAP, p.y), Point::new(p.x + CAP, p.y)),
                };
                cx.ink.line(a, b, width, color);
            }
        }
    }
}

fn points(s: &Series, scatter: bool) -> Vec<(f64, f64)> {
    let numbered = !scatter || numbered(s);
    (0..s.values.cells.len())
        .filter_map(|i| Some((x_value(s, i, numbered)?, s.values.number(i)?)))
        .collect()
}

fn ends(points: &[(f64, f64)], t: &Trend) -> (f64, f64) {
    let far = |v: f64| if v.is_finite() { v.max(0.0) } else { 0.0 };
    let lo = points.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    let hi = points.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
    (lo - far(t.backward), hi + far(t.forward))
}

/// What the trend lines of a series reach past its points: X and Y at both
/// ends of each.
pub(crate) fn trend_ends(s: &Series, scatter: bool) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for t in &s.trends {
        if t.forward <= 0.0 && t.backward <= 0.0 {
            continue;
        }
        let points = points(s, scatter);
        if let Some(fit) = Fit::new(t.kind, &points, t.intercept) {
            let (lo, hi) = ends(&points, t);
            out.extend([lo, hi].iter().filter_map(|x| Some((*x, fit.at(*x)?))));
        }
    }
    out
}

/// The name of a trend line in the legend.
pub(crate) fn trend_name(t: &Trend, series: &str) -> String {
    if let Some(name) = &t.name {
        return name.clone();
    }
    let kind = match t.kind {
        TrendKind::Linear => "Linear",
        TrendKind::Exponential => "Expon.",
        TrendKind::Logarithmic => "Log.",
        TrendKind::Power => "Power",
        TrendKind::Polynomial(_) => "Poly.",
        TrendKind::MovingAverage(n) => return format!("{n} per. Mov. Avg. ({series})"),
    };
    format!("{kind} ({series})")
}

fn trend<S: Shaper + ?Sized>(
    cx: &mut Ctx<S>,
    g: &Group,
    r: Rect,
    plot: &Plot,
    s: &Series,
    t: &Trend,
) {
    let mut points = points(s, g.scatter);
    let spot = |(x, y): (f64, f64)| Some(g.place(r, g.x_at(x)?, g.y_at(y)?));
    let mut text = Vec::new();
    let line: Vec<(f64, f64)> = match t.kind {
        TrendKind::MovingAverage(n) => {
            let n = n.max(2) as usize;
            points.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut sum: f64 = points.iter().take(n - 1).map(|p| p.1).sum();
            let mut out = Vec::new();
            for i in n - 1..points.len() {
                sum += points[i].1;
                out.extend(spot((points[i].0, sum / n as f64)));
                sum -= points[i + 1 - n].1;
            }
            out
        }
        kind => {
            let Some(fit) = Fit::new(kind, &points, t.intercept) else {
                return;
            };
            if t.show_equation {
                text.push(fit.equation());
            }
            if t.show_fit {
                text.push(format!("R² = {}", crate::format_number(fit.r2, "0.0000")));
            }
            let (lo, hi) = ends(&points, t);
            let steps = if kind == TrendKind::Linear { 1 } else { 96 };
            (0..=steps)
                .filter_map(|k| {
                    let x = lo + (hi - lo) * k as f64 / steps as f64;
                    spot((x, fit.at(x)?))
                })
                .collect()
        }
    };
    let (color, width) = cx.trend_line(plot, s, t);
    cx.ink
        .dashed(clipped_line(&line, r), color, width, t.shape.dash);
    let Some(end) = line.last().filter(|_| !text.is_empty()) else {
        return;
    };
    let font = cx.ink.font(&TextStyle::default(), 10.0, false);
    let high = cx.ink.line_height(&font);
    let mut at = pt(end.0, end.1);
    at.y = at.y.clamp(r.y, r.y + r.h) - high * (text.len() as f32 - 0.3);
    for line in text {
        let line = cx.ink.fit(&line, &font, r.w);
        let left = (at.x - line.width / 2.0).min(r.x + r.w - line.width / 2.0);
        cx.put_label(Point::new(left, at.y), line, font);
        at.y += high;
    }
}

/// Lines from the highest to the lowest value of each category, from the
/// highest down to the axis, and boxes from the first to the last series.
pub(crate) fn joins<S: Shaper + ?Sized>(
    cx: &mut Ctx<S>,
    g: &Group,
    r: Rect,
    index: usize,
    spans: &[Vec<Span>],
) {
    let plot = &cx.chart.plots[index];
    let dark = cx.ink.theme.dark1;
    let value = |s: &Vec<Span>, i: usize| Some(s.get(i).copied().flatten()?.1);
    let ends = |i: usize| {
        let mut all = spans.iter().filter_map(|s| value(s, i));
        let first = all.next()?;
        Some(all.fold((first, first), |(a, b), v| (a.min(v), b.max(v))))
    };
    let base = g.base();
    let lines = [
        (plot.high_low.as_ref(), false),
        (plot.drop_lines.as_ref(), true),
    ];
    for (shape, drop) in lines {
        let Some(shape) = shape else { continue };
        let color = cx.ink.fill(&shape.line, Some(dark));
        let width = shape.line_width.unwrap_or(0.75) * PT;
        // Lines in the same column of pixels become one.
        let mut open: Option<(f64, f64, f64)> = None;
        let mut out = Vec::new();
        for i in 0..g.n {
            let (Some((mut lo, hi)), Some(x)) = (ends(i), g.x_at(i as f64 + 1.0)) else {
                continue;
            };
            if drop {
                lo = base;
            }
            let (Some(lo), Some(hi)) = (g.y_at(lo), g.y_at(hi)) else {
                continue;
            };
            let (lo, hi) = (lo.min(hi), lo.max(hi));
            match &mut open {
                Some(o) if ((x - o.0) * r.w as f64).abs() < 0.5 => {
                    (o.1, o.2) = (o.1.min(lo), o.2.max(hi));
                }
                _ => out.extend(open.replace((x, lo, hi))),
            }
        }
        out.extend(open);
        for (x, lo, hi) in out {
            if hi < 0.0 || lo > 1.0 {
                continue;
            }
            let a = g.place(r, x, lo.max(0.0));
            let b = g.place(r, x, hi.min(1.0));
            cx.ink.line(pt(a.0, a.1), pt(b.0, b.1), width, color);
        }
    }
    let (Some(boxes), Some(first), Some(last)) = (&plot.up_down, spans.first(), spans.last())
    else {
        return;
    };
    let half = 0.5 / (1.0 + boxes.gap.max(0.0) as f64 / 100.0);
    let mut before = f64::NEG_INFINITY;
    for i in 0..g.n {
        let (Some(from), Some(to)) = (value(first, i), value(last, i)) else {
            continue;
        };
        let at = i as f64 + 1.0;
        let sides = (g.x_at(at - half), g.x_at(at + half));
        let (Some(a), Some(b), Some(f), Some(t)) = (sides.0, sides.1, g.y_at(from), g.y_at(to))
        else {
            continue;
        };
        if ((a - before) * r.w as f64).abs() < 0.5 {
            continue;
        }
        before = a;
        let (lo, hi) = (f.min(t).max(0.0), f.max(t).min(1.0));
        if hi < lo {
            continue;
        }
        let (p, q) = (g.place(r, a.min(b), hi), g.place(r, a.max(b), lo));
        let (p, q) = (pt(p.0, p.1), pt(q.0, q.1));
        let rect = Rect::new(p.x, p.y, q.x - p.x, (q.y - p.y).max(1.0));
        let (shape, fill) = match to >= from {
            true => (&boxes.up, cx.ink.theme.light1),
            false => (&boxes.down, dark),
        };
        let fill = cx.ink.fill(&shape.fill, Some(fill));
        cx.ink.rect(rect, fill);
        let line = cx.ink.fill(&shape.line, Some(dark));
        let width = shape.line_width.unwrap_or(0.75) * PT;
        cx.ink.path(outline(rect), line, Some(width));
    }
}

/// How large the largest bubble is, as a share of the plot's shorter side.
const LARGEST: f32 = 0.25;

/// The room bubbles want on each side of the middles, as a share.
pub(crate) fn bubble_room(scale: f32) -> f64 {
    (LARGEST * scale / 2.0) as f64
}

pub(crate) fn bubbles<S: Shaper + ?Sized>(cx: &mut Ctx<S>, g: &Group, r: Rect, index: usize) {
    let plot = &cx.chart.plots[index];
    let PlotKind::Bubble { scale, by_width } = plot.kind else {
        return;
    };
    let size = |s: &Series, i: usize| match &s.sizes {
        Some(d) => d.number(i).filter(|v| *v > 0.0),
        None => Some(1.0),
    };
    let mut all = Vec::new();
    for (si, s) in plot.series.iter().enumerate() {
        let numbered = numbered(s);
        for i in 0..s.values.cells.len() {
            let spot = || {
                let x = g.x_at(x_value(s, i, numbered)?)?;
                let y = g.y_at(s.values.number(i)?)?;
                let inside = (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y);
                inside.then(|| g.place(r, x, y))
            };
            if let (Some(at), Some(v)) = (spot(), size(s, i)) {
                all.push((v, si, i, pt(at.0, at.1)));
            }
        }
    }
    let largest = all.iter().map(|b| b.0).fold(0.0, f64::max);
    let most = r.w.min(r.h) * LARGEST * scale / 2.0;
    // The small ones on top, so that none is hidden.
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    let white = cx.ink.theme.light1;
    for (v, si, i, at) in all {
        let s = &plot.series[si];
        let share = (v / largest) as f32;
        let radius = most * if by_width { share } else { share.sqrt() };
        let mut path = Vec::new();
        arc(&mut path, at, radius, 0.0, std::f32::consts::TAU, true);
        path.push(ed_render::PathCmd::Close);
        let fill = cx.point_fill(plot, s, i);
        cx.ink.path(path.clone(), fill, None);
        let line = cx.ink.fill(&s.shape.line, Some(white));
        let width = s.shape.line_width.unwrap_or(0.75) * PT;
        cx.ink.path(path, line, Some(width));
        cx.marks.push(Mark {
            plot: index,
            series: si,
            point: i,
            place: Place::Point(at),
        });
        if let Some((text, font, position)) = cx.data_label(plot, s, i, None) {
            let at = beside(at, position, radius + 3.0, (text.width, font.size * 1.2));
            cx.put_label(at, text, font);
        }
    }
}

/// The middle of a label of `size` next to a point.
pub(crate) fn beside(
    at: Point,
    position: Option<LabelPosition>,
    away: f32,
    size: (f32, f32),
) -> Point {
    let (dx, dy) = (size.0 / 2.0 + away, size.1 / 2.0 + away);
    match position {
        Some(LabelPosition::Center) => at,
        Some(LabelPosition::Left) => Point::new(at.x - dx, at.y),
        Some(LabelPosition::Above) => Point::new(at.x, at.y - dy),
        Some(LabelPosition::Below) => Point::new(at.x, at.y + dy),
        _ => Point::new(at.x + dx, at.y),
    }
}

/// The table of the chart's numbers under the plot, in place of the names
/// of the categories.
pub(crate) struct Table<'a> {
    spec: &'a DataTable,
    names: Vec<(String, Option<Color>)>,
    pub line: f32,
    /// Room for the names of the series.
    pub side: f32,
}

impl<'a> Table<'a> {
    pub fn new<S: Shaper + ?Sized>(cx: &Ctx<S>, spec: &'a DataTable, plots: &[usize]) -> Self {
        let font = cx.ink.font(&spec.style, 10.0, false);
        let mut names = Vec::new();
        for s in plots.iter().flat_map(|p| &cx.chart.plots[*p].series) {
            let name = s.name.as_ref().map(|n| n.text.clone());
            let name = name.unwrap_or_else(|| format!("Series{}", names.len() + 1));
            names.push((name, cx.series_fill(s)));
        }
        names.truncate(40);
        let widest = names
            .iter()
            .map(|n| cx.ink.shape(&n.0, &font).width)
            .fold(0.0, f32::max);
        let key = if spec.keys { font.size } else { 0.0 };
        Table {
            spec,
            line: cx.ink.line_height(&font) + 2.0,
            side: (widest + key + 10.0).min(cx.canvas.w * 0.3),
            names,
        }
    }

    pub fn height(&self) -> f32 {
        self.line * (self.names.len() + 1) as f32
    }

    /// Draws it below the plot `r`, which has `n` categories.
    pub fn draw<S: Shaper + ?Sized>(&self, cx: &mut Ctx<S>, g: &Group, r: Rect) {
        let chart = cx.chart;
        let font = cx.ink.font(&self.spec.style, 10.0, false);
        let grey = cx.ink.theme.dark1.0 & 0xFFFF_FF00 | 0x40;
        let color = cx.ink.fill(&Fill::Auto, Some(Color(grey)));
        let (top, left) = (r.y + r.h, r.x - self.side);
        let (bottom, right) = (top + self.height(), r.x + r.w);
        let band = r.w / g.n.max(1) as f32;
        let row = |i: usize| top + self.line * (i as f32 + 0.5);
        let middle = |i: usize| {
            let x = g.x_at(i as f64 + 1.0).unwrap_or(0.0) as f32;
            r.x + x * r.w
        };
        let all = || g.plots.iter().flat_map(|p| &chart.plots[*p].series);
        let names = all().find_map(|s| s.categories.as_ref().filter(|d| !d.cells.is_empty()));
        // Columns too narrow to read stay empty.
        if band > font.size {
            for i in 0..g.n {
                let mut texts = vec![cx.category(names, i)];
                texts.extend(all().take(self.names.len()).map(|s| {
                    let code = s.values.format.as_deref().unwrap_or("General");
                    let v = s.values.number(i);
                    v.map_or(String::new(), |v| (cx.options.format)(v, code))
                }));
                for (k, text) in texts.iter().enumerate() {
                    let text = cx.ink.fit(text, &font, band - 4.0);
                    cx.ink.centered(Point::new(middle(i), row(k)), text, &font);
                }
            }
        }
        for (i, (name, fill)) in self.names.iter().enumerate() {
            let mut x = left + 5.0;
            let y = row(i + 1);
            if self.spec.keys {
                let k = font.size * 0.6;
                cx.ink.rect(Rect::new(x, y - k / 2.0, k, k), *fill);
                x += font.size;
            }
            let text = cx.ink.fit(name, &font, r.x - x - 4.0);
            let y = y + (text.ascent - text.descent) / 2.0;
            cx.ink.text(x, y, text, &font);
        }
        let mut line = |a: (f32, f32), b: (f32, f32)| {
            let (a, b) = (Point::new(a.0, a.1), Point::new(b.0, b.1));
            cx.ink.line(a, b, 1.0, color);
        };
        let rows = self.names.len();
        for i in 1..=rows {
            let y = top + self.line * i as f32;
            if self.spec.across || (self.spec.outline && i == 1) {
                line((left, y), (right, y));
            }
        }
        if self.spec.down && band > 3.0 {
            for i in 1..g.n {
                let x = r.x + band * i as f32;
                line((x, top), (x, bottom));
            }
        }
        if self.spec.outline {
            line((left, bottom), (right, bottom));
            line((left, top + self.line), (left, bottom));
            line((r.x, top), (r.x, bottom));
            line((right, top), (right, bottom));
        }
    }
}
