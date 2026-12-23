//! Charts with two axes: columns, bars, lines, areas and scatter.

use ed_render::{Color, PathCmd, Point, Rect};
use ed_text::{ShapedText, Shaper};

use crate::draw::{Ctx, Mark, Place, inset};
use crate::extras::{
    Reach, Table, beside, bubble_room, bubbles, fits_and_errors, joins, trend_ends,
};
use crate::ink::{Font, PT, clip_band, clipped_line, polygon, pt};
use crate::model::*;
use crate::scale::{Limits, Scale};
use crate::stack::{Span, bar_slot, spans};

const AXIS_LINE: Color = Color(0xBFBFBFFF);
const GRID_LINE: Color = Color(0xD9D9D9FF);
const MINOR_LINE: Color = Color(0xF2F2F2FF);
/// Between the axis and its labels.
const GAP: f32 = 5.0;
const TICK: f32 = 4.0;

/// The plots that share a pair of axes.
pub(crate) struct Group {
    pub axes: Vec<String>,
    pub plots: Vec<usize>,
    pub x: Axis,
    pub y: Axis,
    /// Categories run up the side.
    pub horizontal: bool,
    /// The X axis measures values.
    pub scatter: bool,
    /// Points sit in the middle of their category.
    between: bool,
    /// Number of categories.
    pub n: usize,
    percent: bool,
    pub limits: Limits,
    x_range: Option<(f64, f64)>,
    pub y_range: Option<(f64, f64)>,
    /// By plot and series.
    plot_spans: Vec<Vec<Vec<Span>>>,
    xs: Scale,
    pub ys: Scale,
}

fn widen(range: &mut Option<(f64, f64)>, v: f64) {
    *range = Some(range.map_or((v, v), |(a, b)| (a.min(v), b.max(v))));
}

/// X values of a scatter series; numbered when it has none or they are text.
pub(crate) fn x_value(s: &Series, i: usize, numbered: bool) -> Option<f64> {
    match &s.categories {
        Some(d) if !numbered => d.number(i),
        _ => Some(i as f64 + 1.0),
    }
}

pub(crate) fn numbered(s: &Series) -> bool {
    s.categories
        .as_ref()
        .is_none_or(|d| d.cells.is_empty() || d.cells.iter().any(|c| matches!(c, Cell::Text(_))))
}

impl Group {
    pub fn new(chart: &Chart, plot: usize) -> Group {
        let ids = &chart.plots[plot].axes;
        let find = |id: Option<&String>| chart.axes.iter().find(|a| Some(&a.id) == id);
        let (mut x, mut y) = (find(ids.first()), find(ids.get(1)));
        let category = |a: Option<&Axis>| a.is_some_and(|a| a.kind != AxisKind::Value);
        if category(y) && !category(x) {
            std::mem::swap(&mut x, &mut y);
        }
        let blank = |kind| Axis {
            kind,
            ..Axis::default()
        };
        let unit = Scale {
            min: 0.0,
            max: 1.0,
            step: 1.0,
            log: None,
        };
        let own = |a: Option<&Axis>, kind| {
            let mut a = a.cloned().unwrap_or_else(|| blank(kind));
            if matches!(a.crosses, Crossing::At(v) if !v.is_finite()) {
                a.crosses = Crossing::Auto;
            }
            a
        };
        Group {
            axes: ids.clone(),
            plots: vec![plot],
            x: own(x, AxisKind::Category),
            y: own(y, AxisKind::Value),
            horizontal: false,
            scatter: false,
            between: true,
            n: 0,
            percent: false,
            limits: Limits::default(),
            x_range: None,
            y_range: None,
            plot_spans: Vec::new(),
            xs: unit.clone(),
            ys: unit,
        }
    }

    /// Works out what the plots need shown.
    pub fn measure(&mut self, chart: &Chart) {
        let which = self.plots.clone();
        let plots = || which.iter().map(|i| &chart.plots[*i]);
        let mut bars = false;
        let (mut zero, mut percent, mut areas) = (false, true, true);
        self.scatter =
            plots().all(|p| matches!(p.kind, PlotKind::Scatter { .. } | PlotKind::Bubble { .. }));
        for p in plots() {
            let mut split = false;
            let mut gaps = true;
            let grouping = match p.kind {
                PlotKind::Bar {
                    grouping,
                    horizontal,
                    ..
                } => {
                    bars = true;
                    split = true;
                    areas = false;
                    self.horizontal |= horizontal;
                    grouping
                }
                PlotKind::Area { grouping } => {
                    zero = true;
                    gaps = false;
                    grouping
                }
                PlotKind::Line { grouping, .. } => {
                    areas = false;
                    grouping
                }
                _ => {
                    areas = false;
                    Grouping::Standard
                }
            };
            zero |= grouping != Grouping::Standard;
            percent &= grouping == Grouping::Percent;
            let spans = spans(&p.series, grouping, split, chart.blanks, gaps);
            for (from, to) in spans.iter().flatten().flatten() {
                widen(&mut self.y_range, *to);
                if grouping != Grouping::Standard {
                    widen(&mut self.y_range, *from);
                }
            }
            for s in &p.series {
                let names = s.categories.as_ref().map_or(0, |d| d.cells.len());
                self.n = self.n.max(s.values.cells.len()).max(names);
                if self.scatter {
                    let numbered = numbered(s);
                    for i in 0..s.values.cells.len() {
                        if let (Some(x), Some(_)) = (x_value(s, i, numbered), s.values.number(i)) {
                            widen(&mut self.x_range, x);
                        }
                    }
                }
            }
            for (s, spans) in p.series.iter().zip(&spans) {
                self.make_room(s, spans);
            }
            if let PlotKind::Bubble { scale, .. } = p.kind {
                let room = bubble_room(scale);
                for r in [&mut self.x_range, &mut self.y_range].into_iter().flatten() {
                    let more = (r.1 - r.0) * room;
                    *r = (r.0 - more, r.1 + more);
                }
            }
            self.plot_spans.push(spans);
        }
        self.percent = percent;
        self.between = bars || self.y.between.unwrap_or(!areas);
        self.limits = Limits {
            min: self.y.min,
            max: self.y.max,
            unit: self.y.major_unit,
            log: self.y.log_base,
            zero,
            percent,
            steps: 10,
        };
    }

    /// Room for the error bars and trend lines of a series.
    fn make_room(&mut self, s: &Series, spans: &[Span]) {
        for bars in s.errors.iter().filter(|b| !b.across) {
            let reach = Reach::new(bars, &s.values);
            for (i, span) in spans.iter().enumerate() {
                if let (Some(v), Some((_, to))) = (s.values.number(i), span) {
                    let (lo, hi) = reach.of(i, v, *to);
                    if lo.is_finite() && hi.is_finite() {
                        widen(&mut self.y_range, lo);
                        widen(&mut self.y_range, hi);
                    }
                }
            }
        }
        for (x, y) in trend_ends(s, self.scatter) {
            widen(&mut self.y_range, y);
            if self.scatter {
                widen(&mut self.x_range, x);
            } else {
                self.n = self.n.max((x - 0.5).clamp(0.0, 1e5).ceil() as usize);
            }
        }
    }

    /// The spans of the series of its first plot.
    pub fn spans(&self) -> &[Vec<Span>] {
        self.plot_spans.first().map_or(&[], Vec::as_slice)
    }

    /// Where along the X axis category (or X value) `v` lies, 0 to 1.
    pub fn x_at(&self, v: f64) -> Option<f64> {
        let f = if self.scatter {
            self.xs.at(v)?
        } else if self.between {
            (v - 0.5) / self.n.max(1) as f64
        } else if self.n > 1 {
            (v - 1.0) / (self.n - 1) as f64
        } else {
            0.5
        };
        Some(if self.x.reversed { 1.0 - f } else { f })
    }

    pub fn y_at(&self, v: f64) -> Option<f64> {
        let f = self.ys.at(v)?;
        Some(if self.y.reversed { 1.0 - f } else { f })
    }

    /// The place of shares of both axes, in pixels.
    pub fn place(&self, r: Rect, x: f64, y: f64) -> (f64, f64) {
        let (across, up) = if self.horizontal { (y, x) } else { (x, y) };
        (
            r.x as f64 + across * r.w as f64,
            r.y as f64 + (1.0 - up) * r.h as f64,
        )
    }

    /// Where the X axis crosses the Y axis, as a value.
    pub fn base(&self) -> f64 {
        crossing(self.x.crosses, &self.ys)
    }
}

fn crossing(c: Crossing, scale: &Scale) -> f64 {
    match c {
        Crossing::Auto if scale.log.is_some() => scale.min,
        Crossing::Auto => 0f64.clamp(scale.min, scale.max),
        Crossing::Min => scale.min,
        Crossing::Max => scale.max,
        Crossing::At(v) => v.clamp(scale.min, scale.max),
    }
}

/// One axis, ready to draw. Shares run from the left, or from the bottom.
struct View {
    /// The line itself runs from left to right.
    level: bool,
    /// Where the line lies between the sides of the plot.
    at: f64,
    /// Where the labels start, and whether they are on the right or top.
    labels_at: f64,
    high: bool,
    labels: Vec<(f64, Vec<ShapedText>)>,
    /// Labels turned clockwise by this.
    angle: f32,
    font: Font,
    /// Room the labels take from `labels_at`.
    depth: f32,
    title: Option<(Vec<ShapedText>, Font, f32)>,
    /// What stands between the labels and the title.
    apart: f32,
    ticks: Vec<f64>,
    grid: Vec<f64>,
    minor: Vec<f64>,
}

pub(crate) struct Frame {
    pub plot: Rect,
    views: Vec<[View; 2]>,
}

impl Frame {
    /// Finds the plot area that leaves room for the axis labels.
    pub fn fit<S: Shaper + ?Sized>(
        cx: &mut Ctx<S>,
        groups: &mut [Group],
        area: Rect,
        inner: bool,
    ) -> Frame {
        let mut plot = area;
        let mut area = area;
        // The table takes the place of the names of the categories.
        let table = cx.chart.table.as_ref().filter(|_| {
            let level = |g: &Group| !g.horizontal && !g.scatter && g.n > 0;
            !inner && groups.first().is_some_and(level)
        });
        let table = table.map(|spec| {
            let table = Table::new(cx, spec, &groups[0].plots);
            groups[0].between = true;
            groups[0].x.labels = TickLabels::None;
            area.h = (area.h - table.height()).max(area.h * 0.3);
            plot = area;
            table
        });
        if !inner {
            for _ in 0..3 {
                let views = views(cx, groups, plot, area);
                plot = shrink(area, plot, &views);
                if let Some(t) = &table {
                    let left = (area.x + t.side).max(plot.x);
                    plot.w = (plot.w - (left - plot.x)).max(1.0);
                    plot.x = left;
                }
            }
        }
        if let Some(t) = &table {
            t.draw(cx, &groups[0], plot);
        }
        let mut views = views(cx, groups, plot, area);
        if let (Some(t), Some([x, _])) = (&table, views.first_mut())
            && !x.high
        {
            x.apart = t.height();
        }
        Frame { plot, views }
    }
}

fn views<S: Shaper + ?Sized>(
    cx: &Ctx<S>,
    groups: &mut [Group],
    plot: Rect,
    area: Rect,
) -> Vec<[View; 2]> {
    groups
        .iter_mut()
        .map(|g| {
            [
                view(cx, g, false, plot, area),
                view(cx, g, true, plot, area),
            ]
        })
        .collect()
}

fn shrink(area: Rect, plot: Rect, views: &[[View; 2]]) -> Rect {
    let (mut left, mut right, mut top, mut bottom) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for v in views.iter().flatten() {
        let side = v.outside(plot);
        let title = v.title.as_ref().map_or(0.0, |t| t.2);
        let edge = match (v.level, v.high) {
            (true, false) => &mut bottom,
            (true, true) => &mut top,
            (false, false) => &mut left,
            (false, true) => &mut right,
        };
        *edge = edge.max(side + title);
        // Labels at the ends reach past the plot.
        for (at, lines) in v.labels.first().into_iter().chain(v.labels.last()) {
            let at = *at as f32;
            if !v.level {
                let half = v.font.size * 0.6;
                bottom = bottom.max(half - at * plot.h);
                top = top.max(half - (1.0 - at) * plot.h);
            } else if v.angle == 0.0 {
                let half = lines.iter().map(|l| l.width).fold(0.0, f32::max) / 2.0;
                left = left.max(half - at * plot.w);
                right = right.max(half - (1.0 - at) * plot.w);
            } else {
                let reach = lines.first().map_or(0.0, |l| l.width) * v.angle.to_radians().cos();
                if (v.angle < 0.0) != v.high {
                    left = left.max(reach - at * plot.w);
                } else {
                    right = right.max(reach - (1.0 - at) * plot.w);
                }
            }
        }
    }
    inset(
        area,
        left.min(area.w * 0.45),
        top.min(area.h * 0.45),
        right.min(area.w * 0.45),
        bottom.min(area.h * 0.45),
    )
}

impl View {
    /// How far the labels reach out of the plot.
    fn outside(&self, plot: Rect) -> f32 {
        let across = if self.level { plot.h } else { plot.w };
        let within = if self.high {
            1.0 - self.labels_at
        } else {
            self.labels_at
        };
        (self.depth - within as f32 * across).max(0.0)
    }
}

/// Lays out the Y axis of a group, or its X axis, and sets its scale.
fn view<S: Shaper + ?Sized>(
    cx: &Ctx<S>,
    g: &mut Group,
    is_y: bool,
    plot: Rect,
    area: Rect,
) -> View {
    let level = is_y == g.horizontal;
    let axis = if is_y { g.y.clone() } else { g.x.clone() };
    let font = cx.ink.font(&axis.style, 10.0, false);
    let line = cx.ink.line_height(&font);
    let length = if level { plot.w } else { plot.h };
    let shown = !axis.deleted && axis.labels != TickLabels::None;

    let (mut labels, mut angle, mut ticks) = (Vec::new(), 0.0, Vec::new());
    let mut grid = Vec::new();
    let mut minor = Vec::new();
    if is_y || g.scatter {
        let format = value_format(cx.chart, g, &axis, is_y);
        let (range, limits) = if is_y {
            (g.y_range, g.limits)
        } else {
            let limits = Limits {
                min: axis.min,
                max: axis.max,
                unit: axis.major_unit,
                log: axis.log_base,
                ..Limits::default()
            };
            (g.x_range, limits)
        };
        let mut steps = 10;
        if !level {
            steps = ((length / (line * 1.5)) as usize).clamp(1, 10);
        }
        loop {
            let scale = Scale::new(range, &Limits { steps, ..limits });
            let values = scale.ticks(steps);
            let texts: Vec<ShapedText> = values
                .iter()
                .map(|v| {
                    cx.ink
                        .fit(&(cx.options.format)(*v, &format), &font, area.w * 0.4)
                })
                .collect();
            let widest = texts.iter().map(|t| t.width).fold(0.0, f32::max);
            let spacing = length / values.len().saturating_sub(1).max(1) as f32;
            if level && widest + 8.0 > spacing && steps > 1 {
                steps -= 1;
                continue;
            }
            *(if is_y { &mut g.ys } else { &mut g.xs }) = scale;
            let at = |v: f64| if is_y { g.y_at(v) } else { g.x_at(v) };
            // Stated units may be finer than there is room for.
            let size = if level { widest + 8.0 } else { line };
            let every = ((size / spacing.max(1e-3)).ceil() as usize).max(1);
            grid = values.iter().filter_map(|v| at(*v)).collect();
            let scale = if is_y { &g.ys } else { &g.xs };
            if axis.minor_gridlines.is_some() && scale.log.is_none() {
                let step = axis.minor_unit.filter(|u| *u > 0.0 && *u <= scale.step);
                let step = step.unwrap_or(scale.step / 5.0);
                let count = (scale.max - scale.min) / step;
                if count < length as f64 / 3.0 {
                    let all = (0..=count.floor() as usize).map(|k| scale.min + k as f64 * step);
                    minor = all.filter_map(at).collect();
                }
            }
            if shown {
                let both = values.iter().zip(texts).step_by(every);
                labels = both.filter_map(|(v, t)| Some((at(*v)?, vec![t]))).collect();
            }
            break;
        }
        ticks.clone_from(&grid);
    } else {
        if shown && g.n > 0 {
            (labels, angle) = category_labels(cx, g, &axis, level, &font, length, area);
        }
        let parts = if g.between {
            g.n
        } else {
            g.n.saturating_sub(1)
        };
        if parts > 0 && parts as f32 <= length / 3.0 {
            grid = (0..=parts).map(|i| i as f64 / parts as f64).collect();
            ticks.clone_from(&grid);
        }
    }

    // Across the other axis.
    let (at, reversed) = if is_y {
        let at = if g.scatter {
            let v = crossing(axis.crosses, &g.xs);
            g.x_at(v).unwrap_or(0.0)
        } else {
            let f = match axis.crosses {
                Crossing::Auto | Crossing::Min => 0.0,
                Crossing::Max => 1.0,
                Crossing::At(v) if g.between => (v - 1.0) / g.n.max(1) as f64,
                Crossing::At(v) => (v - 1.0) / g.n.saturating_sub(1).max(1) as f64,
            };
            let f = f.clamp(0.0, 1.0);
            if g.x.reversed { 1.0 - f } else { f }
        };
        (at, g.x.reversed)
    } else {
        (g.y_at(g.base()).unwrap_or(0.0), g.y.reversed)
    };
    let (labels_at, high) = match axis.labels {
        TickLabels::Low => (if reversed { 1.0 } else { 0.0 }, reversed),
        TickLabels::High => (if reversed { 0.0 } else { 1.0 }, !reversed),
        _ => (at, at > 0.999 || (reversed && at > 0.001)),
    };
    let widest = labels
        .iter()
        .flat_map(|(_, l)| l.iter().map(|t| t.width))
        .fold(0.0, f32::max);
    let most_lines = labels.iter().map(|(_, l)| l.len()).max().unwrap_or(0);
    let depth = match (labels.is_empty(), level) {
        (true, _) => 0.0,
        (_, false) => widest + GAP + TICK,
        (_, true) if angle == 0.0 => line * most_lines as f32 + GAP,
        (_, true) => {
            let (sin, cos) = angle.to_radians().sin_cos();
            widest * sin.abs() + line * cos + GAP
        }
    };
    let title = axis.title.as_ref().filter(|_| !axis.deleted).and_then(|t| {
        let font = cx.ink.font(&t.style, 10.0, true);
        let text = t.text.as_ref().map_or("Axis Title", |t| t.text.as_str());
        let room = if level { area.w } else { area.h };
        let (lines, _) = cx.ink.wrap(text, &font, room * 0.9, 3);
        let depth = cx.ink.line_height(&font) * lines.len() as f32 + 4.0;
        (!text.trim().is_empty()).then_some((lines, font, depth))
    });
    View {
        level,
        at,
        labels_at,
        high,
        labels,
        angle,
        font,
        depth,
        title,
        apart: 0.0,
        ticks,
        grid,
        minor,
    }
}

pub(crate) fn value_format(chart: &Chart, g: &Group, axis: &Axis, is_y: bool) -> String {
    let own = axis.format.as_deref();
    if is_y && g.percent && (axis.format_linked || own.is_none()) {
        return "0%".into();
    }
    let source = g
        .plots
        .iter()
        .flat_map(|p| &chart.plots[*p].series)
        .find_map(|s| {
            let data = if is_y {
                Some(&s.values)
            } else {
                s.categories.as_ref()
            };
            data?.format.as_deref()
        });
    let format = if axis.format_linked {
        source.or(own)
    } else {
        own
    };
    format.unwrap_or("General").to_string()
}

type Lines = Vec<(f64, Vec<ShapedText>)>;

/// Category names: on one line, wrapped, slanted, or every few, whichever
/// comes first without them running into each other.
fn category_labels<S: Shaper + ?Sized>(
    cx: &Ctx<S>,
    g: &Group,
    axis: &Axis,
    level: bool,
    font: &Font,
    length: f32,
    area: Rect,
) -> (Lines, f32) {
    let data = g
        .plots
        .iter()
        .flat_map(|p| &cx.chart.plots[*p].series)
        .find_map(|s| s.categories.as_ref().filter(|d| !d.cells.is_empty()));
    // The axis may state its own format for dates.
    let format = axis.format.as_deref().filter(|_| !axis.format_linked);
    let name = |i: usize| cx.category_as(data, format, i);
    let line = cx.ink.line_height(font);
    let parts = if g.between { g.n } else { g.n - 1 };
    let band = length.max(1.0) / parts.max(1) as f32;
    let skip = |room: f32| ((room / band).ceil() as usize).clamp(1, g.n);
    let at = |i: usize| g.x_at(i as f64 + 1.0).unwrap_or(0.0);
    let tight = skip(line);
    if !level {
        let every = axis.label_skip.unwrap_or(1).max(tight);
        let labels = (0..g.n)
            .step_by(every)
            .map(|i| {
                let lines = ((band * every as f32 / line) as usize).clamp(1, 3);
                (at(i), cx.ink.wrap(&name(i), font, area.w * 0.42, lines).0)
            })
            .collect();
        return (labels, 0.0);
    }
    let every = axis.label_skip.unwrap_or(1).max(tight);
    let shown: Vec<usize> = (0..g.n).step_by(every).collect();
    let room = band * every as f32 - 6.0;
    let widths: Vec<ShapedText> = shown
        .iter()
        .map(|i| cx.ink.shape(&name(*i), font))
        .collect();
    let widest = widths.iter().map(|t| t.width).fold(0.0, f32::max);
    let angle = axis.style.angle.filter(|a| a.abs() >= 1.0);
    if angle.is_none() {
        if widest <= room {
            let one = |(i, t): (&usize, ShapedText)| (at(*i), vec![t]);
            return (shown.iter().zip(widths).map(one).collect(), 0.0);
        }
        let wrapped: Vec<_> = shown
            .iter()
            .map(|i| (at(*i), cx.ink.wrap(&name(*i), font, room, 3)))
            .collect();
        if room > line && wrapped.iter().all(|(_, (_, fits))| *fits) {
            let lines = wrapped.into_iter().map(|(x, (l, _))| (x, l));
            return (lines.collect(), 0.0);
        }
        // Short names, such as years, read better level with some left out.
        let flat = skip(widest + 6.0);
        if axis.style.angle.is_some() || (every > 1 && flat <= every * 2) {
            let lines = (0..g.n).step_by(flat.max(every)).map(|i| {
                let most = band * flat.max(every) as f32;
                (at(i), vec![cx.ink.fit(&name(i), font, most)])
            });
            return (lines.collect(), 0.0);
        }
    }
    let angle = angle.unwrap_or(-45.0);
    let sin = angle.to_radians().sin().abs();
    // Slanted lines keep apart by their height; nearly level ones by width.
    let apart = (line / sin).min(widest + 6.0);
    let every = every.max(skip(apart));
    // Excel gives slanted names the same room in charts of every height.
    let most = (area.h * 0.35 / sin.max(0.3)).min(font.size * 11.0);
    let labels = (0..g.n)
        .step_by(every)
        .map(|i| (at(i), vec![cx.ink.fit_words(&name(i), font, most)]))
        .collect();
    (labels, angle)
}

pub(crate) fn draw_group<S: Shaper + ?Sized>(cx: &mut Ctx<S>, groups: &[Group], frame: &Frame) {
    let plot = frame.plot;
    for (g, [x, y]) in groups.iter().zip(&frame.views) {
        for (v, axis) in [(x, &g.x), (y, &g.y)] {
            let sets = [
                (&axis.minor_gridlines, &v.minor, MINOR_LINE),
                (&axis.major_gridlines, &v.grid, GRID_LINE),
            ];
            for (shape, grid, color) in sets {
                let Some(shape) = shape else { continue };
                let color = cx.ink.fill(&shape.line, Some(color));
                let width = shape.line_width.unwrap_or(0.75) * PT;
                for at in grid.iter().filter(|f| (-1e-6..=1.000_001).contains(*f)) {
                    let at = *at as f32;
                    let (a, b) = if v.level {
                        let x = plot.x + at * plot.w;
                        (Point::new(x, plot.y), Point::new(x, plot.y + plot.h))
                    } else {
                        let y = plot.y + (1.0 - at) * plot.h;
                        (Point::new(plot.x, y), Point::new(plot.x + plot.w, y))
                    };
                    let line = vec![PathCmd::MoveTo(a), PathCmd::LineTo(b)];
                    match shape.dash {
                        Dash::Solid => cx.ink.line(a, b, width, color),
                        dash => cx.ink.dashed(line, color, width, dash),
                    }
                }
            }
        }
    }
    for g in groups {
        // Areas lie under bars, and lines over both.
        for rank in 0..3 {
            for (p, spans) in g.plots.iter().zip(&g.plot_spans) {
                match cx.chart.plots[*p].kind {
                    PlotKind::Area { .. } if rank == 0 => areas(cx, g, plot, *p, spans),
                    PlotKind::Bar { .. } if rank == 1 => bars(cx, g, plot, *p, spans),
                    PlotKind::Line { .. } | PlotKind::Scatter { .. } | PlotKind::Stock
                        if rank == 2 =>
                    {
                        joins(cx, g, plot, *p, spans);
                        lines(cx, g, plot, *p, spans)
                    }
                    PlotKind::Bubble { .. } if rank == 2 => bubbles(cx, g, plot, *p),
                    _ => {}
                }
            }
        }
        for (p, spans) in g.plots.iter().zip(&g.plot_spans) {
            fits_and_errors(cx, g, plot, *p, spans);
        }
    }
    for (g, [x, y]) in groups.iter().zip(&frame.views) {
        for (v, axis) in [(x, &g.x), (y, &g.y)] {
            if !axis.deleted {
                draw_axis(cx, v, axis, plot);
            }
        }
    }
}

fn draw_axis<S: Shaper + ?Sized>(cx: &mut Ctx<S>, v: &View, axis: &Axis, plot: Rect) {
    let color = cx.ink.fill(&axis.shape.line, Some(AXIS_LINE));
    let width = axis.shape.line_width.unwrap_or(0.75) * PT;
    // `out` points away from the plot, on the side of the labels.
    let out = if v.high == v.level { -1.0 } else { 1.0 };
    let spot = |along: f64, across: f64| {
        let (x, y) = if v.level {
            (along, across)
        } else {
            (across, along)
        };
        Point::new(
            plot.x + x as f32 * plot.w,
            plot.y + (1.0 - y as f32) * plot.h,
        )
    };
    let moved = |p: Point, by: f32| {
        if v.level {
            Point::new(p.x, p.y + by * out)
        } else {
            Point::new(p.x + by * out, p.y)
        }
    };
    cx.ink.line(spot(0.0, v.at), spot(1.0, v.at), width, color);
    let (from, to) = match axis.major_ticks {
        TickMark::None => (0.0, 0.0),
        TickMark::Outside => (0.0, TICK),
        TickMark::Inside => (-TICK, 0.0),
        TickMark::Cross => (-TICK, TICK),
    };
    if from != to {
        for t in &v.ticks {
            let p = spot(*t, v.at);
            cx.ink.line(moved(p, from), moved(p, to), width, color);
        }
    }
    let line = cx.ink.line_height(&v.font);
    for (at, texts) in &v.labels {
        let p = spot(*at, v.labels_at);
        let count = texts.len() as f32;
        for (i, t) in texts.iter().enumerate() {
            let t = t.clone();
            if !v.level {
                let half = t.width / 2.0;
                let mut p = moved(p, GAP + TICK + half);
                p.y += line * (i as f32 - (count - 1.0) / 2.0);
                cx.ink.centered(p, t, &v.font);
            } else if v.angle == 0.0 {
                // The first line is on top on either side.
                let row = if out > 0.0 {
                    i as f32
                } else {
                    count - 1.0 - i as f32
                };
                cx.ink
                    .centered(moved(p, GAP + line * (row + 0.5)), t, &v.font);
            } else {
                let half = line / 2.0 * v.angle.to_radians().cos();
                let along = if (v.angle < 0.0) != v.high { 1.0 } else { 0.0 };
                cx.ink
                    .turned(moved(p, GAP + half), along, v.angle, t, &v.font);
            }
        }
    }
    if let Some((lines, font, depth)) = &v.title {
        let edge = spot(0.5, if v.high { 1.0 } else { 0.0 });
        let from = v.outside(plot) + v.apart + 4.0;
        let step = (depth - 4.0) / lines.len().max(1) as f32;
        for (i, t) in lines.iter().enumerate() {
            let i = i as f32;
            if v.level {
                let row = if out > 0.0 {
                    i
                } else {
                    lines.len() as f32 - 1.0 - i
                };
                let p = moved(edge, from + step * (row + 0.5));
                cx.ink.centered(p, t.clone(), font);
            } else {
                // Read from below: the first line is the leftmost.
                let row = if out < 0.0 {
                    lines.len() as f32 - 1.0 - i
                } else {
                    i
                };
                let p = moved(edge, from + step * (row + 0.5));
                cx.ink.turned(p, 0.5, -90.0, t.clone(), font);
            }
        }
    }
}

fn bars<S: Shaper + ?Sized>(
    cx: &mut Ctx<S>,
    g: &Group,
    r: Rect,
    index: usize,
    spans: &[Vec<Span>],
) {
    let plot = &cx.chart.plots[index];
    let PlotKind::Bar {
        grouping,
        gap,
        overlap,
        ..
    } = plot.kind
    else {
        return;
    };
    let count = plot.series.len();
    for (si, (s, spans)) in plot.series.iter().zip(spans).enumerate() {
        let (start, width) = bar_slot(si, count, gap, overlap);
        for (i, span) in spans.iter().enumerate() {
            let Some((from, to)) = *span else { continue };
            // Bars on their own stand on the category axis.
            let from = if grouping == Grouping::Standard {
                g.base()
            } else {
                from
            };
            let left = g.x_at(i as f64 + 0.5 + start);
            let right = g.x_at(i as f64 + 0.5 + start + width);
            let (Some(left), Some(right), Some(to_at)) = (left, right, g.y_at(to)) else {
                continue;
            };
            let from_at = g.y_at(from).unwrap_or(0.0);
            let (lo, hi) = (from_at.min(to_at), from_at.max(to_at));
            if hi < 0.0 || lo > 1.0 {
                continue;
            }
            let a = g.place(r, left, from_at.clamp(0.0, 1.0));
            let b = g.place(r, right, to_at.clamp(0.0, 1.0));
            let (p, q) = (
                pt(a.0.min(b.0), a.1.min(b.1)),
                pt(a.0.max(b.0), a.1.max(b.1)),
            );
            let rect = Rect::new(p.x, p.y, q.x - p.x, q.y - p.y);
            let mut fill = cx.point_fill(plot, s, i);
            let own = s.points.get(&i).map(|p| &p.shape);
            let shape = own.filter(|o| o.line != Fill::Auto).unwrap_or(&s.shape);
            let mut line = cx.ink.fill(&shape.line, None);
            if s.invert_negative && s.values.number(i).is_some_and(|v| v < 0.0) {
                // Hollow, with an edge so that it can be seen.
                line = line.or(fill);
                fill = Some(cx.ink.theme.light1);
            }
            cx.ink.rect(rect, fill);
            if line.is_some() {
                let stroke = shape.line_width.unwrap_or(0.75) * PT;
                cx.ink.path(crate::ink::outline(rect), line, Some(stroke));
            }
            cx.marks.push(Mark {
                plot: index,
                series: si,
                point: i,
                place: Place::Bar(rect),
            });
            let Some((text, font, position)) = cx.data_label(plot, s, i, None) else {
                continue;
            };
            let stacked = grouping != Grouping::Standard;
            let size = if g.horizontal {
                text.width
            } else {
                text.ascent + text.descent
            };
            let along = if g.horizontal { r.w } else { r.h };
            let half = ((size / 2.0 + 3.0) / along) as f64;
            let grows = if to_at >= from_at { 1.0 } else { -1.0 };
            let y = match position {
                Some(LabelPosition::InsideEnd) => to_at - grows * half,
                Some(LabelPosition::InsideBase) => from_at + grows * half,
                Some(LabelPosition::Center) => (from_at + to_at) / 2.0,
                None if stacked => (from_at + to_at) / 2.0,
                _ => to_at + grows * half,
            };
            let at = g.place(r, (left + right) / 2.0, y);
            cx.put_label(pt(at.0, at.1), text, font);
        }
    }
}

fn areas<S: Shaper + ?Sized>(
    cx: &mut Ctx<S>,
    g: &Group,
    r: Rect,
    index: usize,
    spans: &[Vec<Span>],
) {
    let plot = &cx.chart.plots[index];
    let stacked = !matches!(
        plot.kind,
        PlotKind::Area {
            grouping: Grouping::Standard
        }
    );
    for (si, (s, spans)) in plot.series.iter().zip(spans).enumerate() {
        let (mut over, mut under) = (Vec::new(), Vec::new());
        for (i, span) in spans.iter().enumerate() {
            let (Some((from, to)), Some(x)) = (*span, g.x_at(i as f64 + 1.0)) else {
                continue;
            };
            let from = if stacked { from } else { g.base() };
            let top = g.place(r, x, g.y_at(to).unwrap_or(0.0));
            over.push(top);
            under.push(g.place(r, x, g.y_at(from).unwrap_or(0.0)));
            if (0.0..=1.0).contains(&x) {
                cx.marks.push(Mark {
                    plot: index,
                    series: si,
                    point: i,
                    place: Place::Point(pt(top.0, top.1)),
                });
            }
        }
        if over.len() < 2 {
            continue;
        }
        let edge = clipped_line(&over, r);
        over.extend(under.into_iter().rev());
        let (lo, hi) = if g.horizontal {
            (r.x, r.x + r.w)
        } else {
            (r.y, r.y + r.h)
        };
        let shape = clip_band(over, !g.horizontal, lo as f64, hi as f64);
        let shape: Vec<Point> = shape.into_iter().map(|p| pt(p.0, p.1)).collect();
        if shape.len() > 2 {
            let fill = cx.series_fill(s);
            cx.ink.path(polygon(&shape), fill, None);
        }
        let line = cx.ink.fill(&s.shape.line, None);
        let width = s.shape.line_width.unwrap_or(0.75) * PT;
        cx.ink.path(edge, line, Some(width));
        for (i, span) in spans.iter().enumerate() {
            let Some((from, to)) = *span else { continue };
            let Some((text, font, _)) = cx.data_label(plot, s, i, None) else {
                continue;
            };
            let from = if stacked { from } else { g.base() };
            let y = (g.y_at(from).unwrap_or(0.0) + g.y_at(to).unwrap_or(0.0)) / 2.0;
            let at = g.place(r, g.x_at(i as f64 + 1.0).unwrap_or(0.0), y);
            cx.put_label(pt(at.0, at.1), text, font);
        }
    }
}

fn lines<S: Shaper + ?Sized>(
    cx: &mut Ctx<S>,
    g: &Group,
    r: Rect,
    index: usize,
    spans: &[Vec<Span>],
) {
    let plot = &cx.chart.plots[index];
    let (scatter, smooth) = match plot.kind {
        PlotKind::Scatter { smooth, .. } => (true, smooth),
        _ => (false, false),
    };
    for (si, (s, spans)) in plot.series.iter().zip(spans).enumerate() {
        let numbered = !scatter || numbered(s);
        let points: Vec<Option<(f64, f64)>> = spans
            .iter()
            .enumerate()
            .map(|(i, span)| {
                let x = g.x_at(x_value(s, i, numbered)?)?;
                Some(g.place(r, x, g.y_at((*span)?.1)?))
            })
            .collect();
        let (color, width) = cx.series_line(plot, s);
        let mut run: Vec<(f64, f64)> = Vec::new();
        let mut runs: Vec<Vec<(f64, f64)>> = Vec::new();
        for p in &points {
            match p {
                Some(p) => run.push(*p),
                None if cx.chart.blanks == Blanks::Span => {}
                None => runs.push(std::mem::take(&mut run)),
            }
        }
        runs.push(run);
        for run in runs {
            let run = if (s.smooth || smooth) && run.len() < 5000 {
                smoothed(&run)
            } else {
                run
            };
            let line = clipped_line(&thinned(run), r);
            cx.ink.dashed(line, color, width, s.shape.dash);
        }
        for (i, p) in points.iter().enumerate() {
            let Some((x, y)) = *p else { continue };
            let inside =
                |v: f64, lo: f32, size: f32| v >= lo as f64 - 0.5 && v <= (lo + size) as f64 + 0.5;
            if !inside(x, r.x, r.w) || !inside(y, r.y, r.h) {
                continue;
            }
            let at = pt(x, y);
            let marker = cx.marker(plot, s, Some(i));
            if let Some(m) = &marker {
                cx.symbol(at, m);
            }
            cx.marks.push(Mark {
                plot: index,
                series: si,
                point: i,
                place: Place::Point(at),
            });
            let Some((text, font, position)) = cx.data_label(plot, s, i, None) else {
                continue;
            };
            let away = marker.map_or(0.0, |m| m.size / 2.0) + 3.0;
            let size = (text.width, text.ascent + text.descent);
            let at = beside(at, position, away, size);
            cx.put_label(at, text, font);
        }
    }
}

/// Leaves out points too close to the one before to be seen.
fn thinned(points: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    let last = points.len().saturating_sub(1);
    for (i, p) in points.into_iter().enumerate() {
        let far = |q: &(f64, f64)| (p.0 - q.0).abs() > 0.2 || (p.1 - q.1).abs() > 0.2;
        if i == last || out.last().is_none_or(far) {
            out.push(p);
        }
    }
    out
}

/// A curve through the points, as short straight pieces.
fn smoothed(p: &[(f64, f64)]) -> Vec<(f64, f64)> {
    const PIECES: usize = 12;
    let mut out: Vec<(f64, f64)> = p.first().copied().into_iter().collect();
    for i in 1..p.len() {
        let (p1, p2) = (p[i - 1], p[i]);
        let p0 = if i > 1 { p[i - 2] } else { p1 };
        let p3 = p.get(i + 1).copied().unwrap_or(p2);
        let mix = |a: f64, b: f64, c: f64, d: f64, t: f64| {
            let (t2, t3) = (t * t, t * t * t);
            0.5 * (2.0 * b
                + (c - a) * t
                + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2
                + (3.0 * b - a - 3.0 * c + d) * t3)
        };
        for k in 1..=PIECES {
            let t = k as f64 / PIECES as f64;
            out.push((
                mix(p0.0, p1.0, p2.0, p3.0, t),
                mix(p0.1, p1.1, p2.1, p3.1, t),
            ));
        }
    }
    out
}
