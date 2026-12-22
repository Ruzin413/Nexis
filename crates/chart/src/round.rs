//! Radar charts, and pies with a second plot.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use ed_render::{PathCmd, Point, Rect};
use ed_text::{ShapedText, Shaper};

use crate::draw::{Ctx, Mark, Place, center};
use crate::ink::{PT, polygon};
use crate::model::*;
use crate::scale::{Limits, Scale};

/// Draws the radar plots `plots`, which share their axes; returns the box
/// around the outermost ring.
pub(crate) fn radars<S: Shaper + ?Sized>(cx: &mut Ctx<S>, plots: &[usize], area: Rect) -> Rect {
    let chart = cx.chart;
    let ids = &chart.plots[plots[0]].axes;
    let axis = |value: bool| {
        let mut all = chart.axes.iter().filter(|a| ids.contains(&a.id));
        all.find(|a| (a.kind == AxisKind::Value) == value)
    };
    let (names, values) = (axis(false), axis(true));
    let series = || plots.iter().flat_map(|p| &chart.plots[*p].series);
    let labels = |s: &Series| s.categories.as_ref().map_or(0, |d| d.cells.len());
    let n = series().map(|s| s.values.cells.len().max(labels(s))).max();
    let n = n.unwrap_or(0);
    if n == 0 {
        return area;
    }
    let mut range: Option<(f64, f64)> = None;
    for s in series() {
        for v in (0..s.values.cells.len()).filter_map(|i| s.values.number(i)) {
            range = Some(range.map_or((v, v), |(a, b)| (a.min(v), b.max(v))));
        }
    }
    let angle = |i: usize| i as f32 / n as f32 * TAU;
    let middle = center(area);

    // The largest ring that leaves room for the names around it.
    let style = names.map(|a| a.style.clone()).unwrap_or_default();
    let font = cx.ink.font(&style, 10.0, false);
    let line = cx.ink.line_height(&font);
    let data = series().find_map(|s| s.categories.as_ref().filter(|d| !d.cells.is_empty()));
    let shown = names.is_none_or(|a| !a.deleted && a.labels != TickLabels::None);
    // Names closer than their height would run into each other.
    let around = area.w.min(area.h) / 2.0 * TAU;
    let every = ((n as f32 * line / around).ceil() as usize).max(1);
    let texts: Vec<(usize, ShapedText)> = (0..n)
        .step_by(every)
        .filter(|_| shown)
        .map(|i| (i, cx.ink.fit(&cx.category(data, i), &font, area.w * 0.25)))
        .collect();
    let most = area.w.min(area.h) / 2.0;
    let mut radius = most;
    for (i, t) in &texts {
        let (sin, cos) = angle(*i).sin_cos();
        if sin.abs() > 1e-3 {
            radius = radius.min((area.w / 2.0 - t.width - 6.0) / sin.abs());
        }
        if cos.abs() > 1e-3 {
            radius = radius.min((area.h / 2.0 - line - 3.0) / cos.abs());
        }
    }
    let radius = radius.max(most * 0.3);
    let spot = |i: usize, share: f32| {
        let (sin, cos) = angle(i).sin_cos();
        Point::new(
            middle.x + radius * share * sin,
            middle.y - radius * share * cos,
        )
    };

    let blank = Axis::default();
    let axis = values.unwrap_or(&blank);
    let number = cx.ink.font(&axis.style, 10.0, false);
    let high = cx.ink.line_height(&number);
    let limits = Limits {
        min: axis.min,
        max: axis.max,
        unit: axis.major_unit,
        log: axis.log_base,
        steps: ((radius / (high * 1.3)) as usize).clamp(1, 10),
        ..Limits::default()
    };
    let scale = Scale::new(range, &limits);
    let ticks = scale.ticks(limits.steps);
    let at = |v: f64| scale.at(v).map(|f| f.clamp(0.0, 1.0) as f32);

    let grey = ed_render::Color(0xD9D9D9FF);
    if let Some(shape) = &axis.major_gridlines {
        let color = cx.ink.fill(&shape.line, Some(grey));
        let width = shape.line_width.unwrap_or(0.75) * PT;
        for share in ticks.iter().filter_map(|v| at(*v)).filter(|f| *f > 0.0) {
            let ring: Vec<Point> = (0..n).map(|i| spot(i, share)).collect();
            cx.ink.path(polygon(&ring), color, Some(width));
        }
    }
    if !axis.deleted {
        let color = cx.ink.fill(&axis.shape.line, Some(grey));
        let width = axis.shape.line_width.unwrap_or(0.75) * PT;
        for i in (0..n).step_by(every) {
            cx.ink.line(middle, spot(i, 1.0), width, color);
        }
    }
    for (i, text) in texts {
        let (sin, cos) = angle(i).sin_cos();
        let edge = spot(i, 1.0);
        let at = Point::new(
            edge.x + sin * (text.width / 2.0 + 5.0),
            edge.y - cos * (line / 2.0 + 3.0),
        );
        cx.ink.centered(at, text, &font);
    }

    for index in plots {
        let plot = &chart.plots[*index];
        let filled = matches!(plot.kind, PlotKind::Radar { filled: true, .. });
        for (si, s) in plot.series.iter().enumerate() {
            let points: Vec<Option<Point>> = (0..n)
                .map(|i| match s.values.number(i).and_then(at) {
                    Some(f) => Some(spot(i, f)),
                    None if filled || chart.blanks == Blanks::Zero => Some(spot(i, 0.0)),
                    None => None,
                })
                .collect();
            if filled {
                let shape: Vec<Point> = points.iter().flatten().copied().collect();
                let fill = cx.series_fill(s);
                cx.ink.path(polygon(&shape), fill, None);
                let line = cx.ink.fill(&s.shape.line, None);
                let width = s.shape.line_width.unwrap_or(0.75) * PT;
                cx.ink.path(polygon(&shape), line, Some(width));
            } else {
                let (color, width) = cx.series_line(plot, s);
                let mut out = Vec::new();
                let mut open = false;
                let joined: Vec<_> = match chart.blanks {
                    Blanks::Span => points.iter().filter(|p| p.is_some()).collect(),
                    _ => points.iter().collect(),
                };
                for p in joined.iter().chain(joined.first()) {
                    match p {
                        Some(p) if open => out.push(PathCmd::LineTo(*p)),
                        Some(p) => out.push(PathCmd::MoveTo(*p)),
                        None => {}
                    }
                    open = p.is_some();
                }
                cx.ink.dashed(out, color, width, s.shape.dash);
            }
            for (i, p) in points.iter().enumerate() {
                let (Some(p), Some(_)) = (p, s.values.number(i)) else {
                    continue;
                };
                if let Some(m) = cx.marker(plot, s, Some(i)) {
                    cx.symbol(*p, &m);
                }
                cx.marks.push(Mark {
                    plot: *index,
                    series: si,
                    point: i,
                    place: Place::Point(*p),
                });
                if let Some((text, font, _)) = cx.data_label(plot, s, i, None) {
                    let (sin, cos) = angle(i).sin_cos();
                    let away = Point::new(
                        p.x + sin * (text.width / 2.0 + 5.0),
                        p.y - cos * (font.size * 0.6 + 5.0),
                    );
                    cx.put_label(away, text, font);
                }
            }
        }
    }
    if !axis.deleted && axis.labels != TickLabels::None {
        let source = series().find_map(|s| s.values.format.as_deref());
        let own = axis.format.as_deref();
        let code = if axis.format_linked {
            source.or(own)
        } else {
            own
        };
        for v in &ticks {
            let Some(share) = at(*v) else { continue };
            let text = (cx.options.format)(*v, code.unwrap_or("General"));
            let text = cx.ink.fit(&text, &number, radius);
            let p = spot(0, share);
            let p = Point::new(p.x - text.width / 2.0 - 5.0, p.y);
            cx.ink.centered(p, text, &number);
        }
    }
    Rect::new(
        middle.x - radius,
        middle.y - radius,
        radius * 2.0,
        radius * 2.0,
    )
}

/// Which of the points go to the second plot.
pub(crate) fn second_points(split: &Split, sizes: &[f64]) -> Vec<bool> {
    let n = sizes.len();
    let total: f64 = sizes.iter().sum();
    let last = |k: usize| (0..n).map(|i| i + k >= n).collect();
    match split {
        Split::Auto => last(n.div_ceil(3)),
        Split::Last(k) => last(*k),
        Split::Below(v) => sizes.iter().map(|s| s < v).collect(),
        Split::Share(v) => sizes.iter().map(|s| *s < v * total).collect(),
        Split::Points(list) => {
            let mut out = vec![false; n];
            for i in list {
                if let Some(o) = out.get_mut(*i) {
                    *o = true;
                }
            }
            out
        }
    }
}

/// A pie whose smaller points are shown again next to it, in a pie or bar.
pub(crate) fn of_pie<S: Shaper + ?Sized>(cx: &mut Ctx<S>, index: usize, area: Rect) {
    let plot = &cx.chart.plots[index];
    let (
        PlotKind::OfPie {
            bar,
            gap,
            second,
            split,
        },
        Some(own),
    ) = (&plot.kind, plot.series.first())
    else {
        return;
    };
    let n = own.values.cells.len();
    let number = |i: usize| own.values.number(i).unwrap_or(0.0).abs();
    let largest = (0..n).map(number).fold(0.0, f64::max);
    if largest <= 0.0 {
        return;
    }
    let sizes: Vec<f64> = (0..n).map(|i| number(i) / largest).collect();
    let total: f64 = sizes.iter().sum();
    let split = match split {
        Split::Below(v) => Split::Below(v / largest),
        other => other.clone(),
    };
    let apart = second_points(&split, &sizes);
    let sum = |to: bool| -> f64 {
        let own = sizes.iter().zip(&apart).filter(|(_, a)| **a == to);
        own.map(|(v, _)| v).sum()
    };
    let other = sum(true);
    // One more point stands for all of the second plot.
    let mut s = own.clone();
    s.values.cells.push(Cell::Number(other * largest));
    if let Some(d) = &mut s.categories {
        d.cells.resize(n, Cell::Empty);
        d.cells.push(Cell::Text("Other".into()));
    }

    let small = second.clamp(0.05, 2.0);
    let gap = small * gap.clamp(0.0, 500.0) / 100.0;
    let wide = if *bar { small * 0.8 } else { small * 2.0 };
    let (mut side, mut above) = (0.0f32, 0.0f32);
    for i in 0..=n.min(100) {
        use LabelPosition::OutsideEnd;
        if let Some((t, _, Some(OutsideEnd))) = cx.data_label(plot, &s, i, Some(1.0)) {
            side = side.max(t.width + 6.0);
            above = above.max(t.ascent + t.descent + 6.0);
        }
    }
    let free = (area.w - side * 2.0).max(area.w * 0.4);
    let tall = (area.h / 2.0 - above).max(area.h * 0.2) / small.max(1.0);
    let radius = (free / (2.0 + gap + wide)).min(tall);
    if radius < 1.0 {
        return;
    }
    let left = area.x + (area.w - radius * (2.0 + gap + wide)) / 2.0;
    let first = Point::new(left + radius, area.y + area.h / 2.0);
    let r2 = radius * small;
    let edge = left + radius * (2.0 + gap);
    let next = Point::new(edge + radius * wide / 2.0, first.y);

    // The slice for the others faces them.
    let half = (other / total) as f32 * PI;
    if other > 0.0 {
        let color = Some(ed_render::Color(0xA6A6A6FF));
        for sign in [-1.0f32, 1.0] {
            // Where a line from the pie leaves it: at the slice's corner,
            // or at the top when the slice is more than half.
            let a = FRAC_PI_2 + sign * half.min(FRAC_PI_2);
            let from = Point::new(first.x + radius * a.sin(), first.y - radius * a.cos());
            let to = match bar {
                true => Point::new(edge, first.y + sign * r2),
                false => Point::new(next.x, first.y + sign * r2),
            };
            cx.ink.line(from, to, 0.75 * PT, color);
        }
    }
    let mut from = FRAC_PI_2 + half;
    for i in (0..n).filter(|i| !apart[*i]).chain([n]) {
        let size = if i == n { other } else { sizes[i] };
        let share = size / total;
        if share <= 0.0 {
            continue;
        }
        let sweep = share as f32 * TAU;
        piece(
            cx,
            (index, plot),
            &s,
            i,
            first,
            radius,
            (from, sweep),
            share,
            n,
        );
        from += sweep;
    }
    let mut done = 0.0;
    for i in (0..n).filter(|i| apart[*i] && sizes[*i] > 0.0) {
        let (share, part) = (sizes[i] / total, sizes[i] / other);
        if !bar {
            let from = done as f32 * TAU;
            piece(
                cx,
                (index, plot),
                &s,
                i,
                next,
                r2,
                (from, part as f32 * TAU),
                share,
                n,
            );
            done += part;
            continue;
        }
        let y = first.y - r2 + done as f32 * r2 * 2.0;
        let rect = Rect::new(edge, y, radius * wide, part as f32 * r2 * 2.0);
        done += part;
        let fill = cx.point_fill(plot, &s, i);
        cx.ink.rect(rect, fill);
        let line = cx.ink.fill(&s.shape.line, None);
        let width = s.shape.line_width.unwrap_or(0.75) * PT;
        cx.ink.path(crate::ink::outline(rect), line, Some(width));
        cx.marks.push(Mark {
            plot: index,
            series: 0,
            point: i,
            place: Place::Bar(rect),
        });
        if let Some((text, font, position)) = cx.data_label(plot, &s, i, Some(share)) {
            let mut at = center(rect);
            let fits = text.width < rect.w && font.size < rect.h;
            if position == Some(LabelPosition::OutsideEnd) || (position.is_none() && !fits) {
                at.x = rect.x + rect.w + text.width / 2.0 + 4.0;
            }
            cx.put_label(at, text, font);
        }
    }
}

/// A slice with its mark and label.
#[allow(clippy::too_many_arguments)]
fn piece<S: Shaper + ?Sized>(
    cx: &mut Ctx<S>,
    (index, plot): (usize, &Plot),
    s: &Series,
    i: usize,
    c: Point,
    radius: f32,
    (from, sweep): (f32, f32),
    share: f64,
    n: usize,
) {
    cx.slice(plot, s, i, c, (0.0, radius), (from, sweep));
    if i < n {
        cx.marks.push(Mark {
            plot: index,
            series: 0,
            point: i,
            place: Place::Slice {
                center: c,
                inner: 0.0,
                outer: radius,
                start: from.to_degrees().rem_euclid(360.0),
                sweep: sweep.to_degrees(),
            },
        });
    }
    if let Some((text, font, position)) = cx.data_label(plot, s, i, Some(share)) {
        let mid = from + sweep / 2.0;
        let r = pie_label(&text, position, mid, sweep, radius);
        let at = Point::new(c.x + r * mid.sin(), c.y - r * mid.cos());
        cx.put_label(at, text, font);
    }
}

/// How far from the middle of a pie the label of a slice goes.
pub(crate) fn pie_label(
    text: &ShapedText,
    position: Option<LabelPosition>,
    mid: f32,
    sweep: f32,
    outer: f32,
) -> f32 {
    let high = text.ascent + text.descent;
    let half = (text.width * mid.sin().abs() + high * mid.cos().abs()) / 2.0;
    let fits = sweep * outer * 0.65 > text.width.max(text.ascent * 1.5) && text.width < outer * 0.8;
    match position {
        Some(LabelPosition::Center) => outer / 2.0,
        Some(LabelPosition::InsideEnd) => outer - half - 4.0,
        None | Some(LabelPosition::BestFit) if fits => outer * 0.65,
        _ => outer + half + 4.0,
    }
}
