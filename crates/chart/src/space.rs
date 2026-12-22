//! Charts with depth: columns, bars, lines and areas as solid bodies,
//! surfaces, and round pies seen from the side.
//!
//! Everything is drawn from the back to the front, so that what is near
//! covers what is behind it.

use std::f32::consts::{FRAC_PI_2, PI};

use ed_render::{Color, PathCmd, Point, Rect};
use ed_text::{ShapedText, Shaper};

use crate::axes::Group;
use crate::color::default_color;
use crate::draw::{Ctx, Mark, Place, center, inset};
use crate::ink::{Font, PT, polygon, pt};
use crate::model::*;
use crate::round::pie_label;
use crate::scale::{Limits, Scale};
use crate::stack::{Span, bar_slot};

const GRID_LINE: Color = Color(0xD9D9D9FF);
/// A surface with more cells along a side is drawn with some left out.
const MOST_CELLS: usize = 48;
/// More bodies than this would only be specks.
const MOST_BODIES: usize = 20_000;

/// `c` darker (below 1) or lighter (above 1).
fn shade(c: Color, by: f32) -> Color {
    let [r, g, b, a] = c.0.to_be_bytes();
    let f = |v: u8| match by <= 1.0 {
        true => v as f32 * by,
        false => 255.0 - (255.0 - v as f32) * (2.0 - by).max(0.0),
    };
    Color(u32::from_be_bytes([f(r) as u8, f(g) as u8, f(b) as u8, a]))
}

/// A box in space on the page: `u` runs along it, `v` into it and `w` up,
/// each from 0 to 1. Pages have no perspective, so it is only a sum.
struct Space {
    o: (f32, f32),
    u: (f32, f32),
    v: (f32, f32),
    w: (f32, f32),
    /// The far side wall is the left one.
    left: bool,
}

impl Space {
    /// Seen as `view` says, filling `r`; `deep` is the depth as a share of
    /// the width.
    fn new(view: View3d, deep: f32, r: Rect) -> Space {
        let tilt = view.tilt.clamp(0.0, 90.0).to_radians();
        // Seen from behind, a chart shows the same walls mirrored.
        let turn = (view.turn + 180.0).rem_euclid(360.0) - 180.0;
        let turn = turn.clamp(-80.0, 80.0).to_radians();
        let tall = r.h / r.w.max(1.0);
        let (u, v, w) = match view.right_angles {
            true => (
                (1.0, 0.0),
                (deep * turn.sin(), deep * tilt.sin()),
                (0.0, tall),
            ),
            false => (
                (turn.cos(), -turn.sin() * tilt.sin()),
                (deep * turn.sin(), deep * turn.cos() * tilt.sin()),
                (0.0, tall * tilt.cos()),
            ),
        };
        // Upwards so far; then to fill the room.
        let ends = |f: fn((f32, f32)) -> f32| {
            let all = [f(u), f(v), f(w)];
            let lo: f32 = all.iter().map(|x| x.min(0.0)).sum();
            let hi: f32 = all.iter().map(|x| x.max(0.0)).sum();
            (lo, hi)
        };
        let ((x0, x1), (y0, y1)) = (ends(|p| p.0), ends(|p| p.1));
        let (sx, sy) = (r.w / (x1 - x0).max(1e-3), r.h / (y1 - y0).max(1e-3));
        let to = |p: (f32, f32)| (p.0 * sx, -p.1 * sy);
        Space {
            o: (r.x - x0 * sx, r.y + r.h + y0 * sy),
            u: to(u),
            v: to(v),
            w: to(w),
            left: turn >= 0.0,
        }
    }

    fn at(&self, u: f64, v: f64, w: f64) -> Point {
        let (a, b, c) = (u as f32, v as f32, w as f32);
        Point::new(
            self.o.0 + a * self.u.0 + b * self.v.0 + c * self.w.0,
            self.o.1 + a * self.u.1 + b * self.v.1 + c * self.w.1,
        )
    }

    /// `items` from the far side to the near one.
    fn order(&self, n: usize) -> Vec<usize> {
        match self.left {
            true => (0..n).collect(),
            false => (0..n).rev().collect(),
        }
    }
}

struct Paint {
    fill: Option<Color>,
    line: Option<Color>,
    width: f32,
}

type Reach = (f64, f64);

fn face<S: Shaper + ?Sized>(cx: &mut Ctx<S>, points: &[Point], p: &Paint, by: f32) {
    let path = polygon(points);
    let fill = p.fill.map(|c| shade(c, by));
    cx.ink.path(path.clone(), fill, None);
    if p.line.is_some() {
        cx.ink.path(path, p.line, Some(p.width));
    } else {
        // The colour's own thin edge closes the gaps between faces.
        cx.ink.path(path, fill, Some(0.5));
    }
}

/// The three sides of a box that can be seen.
fn solid<S: Shaper + ?Sized>(
    cx: &mut Ctx<S>,
    sp: &Space,
    u: Reach,
    v: Reach,
    w: Reach,
    paint: &Paint,
) -> Rect {
    let near = if sp.left { u.1 } else { u.0 };
    let side = [(v.0, w.0), (v.1, w.0), (v.1, w.1), (v.0, w.1)];
    face(cx, &side.map(|(v, w)| sp.at(near, v, w)), paint, 0.72);
    let top = [(u.0, v.0), (u.1, v.0), (u.1, v.1), (u.0, v.1)];
    face(cx, &top.map(|(u, v)| sp.at(u, v, w.1)), paint, 0.86);
    let front = [(u.0, w.0), (u.1, w.0), (u.1, w.1), (u.0, w.1)];
    let front = front.map(|(u, w)| sp.at(u, v.0, w));
    face(cx, &front, paint, 1.0);
    bounds(&front)
}

fn bounds(points: &[Point]) -> Rect {
    let (mut a, mut b) = (points[0], points[0]);
    for p in points {
        (a.x, a.y) = (a.x.min(p.x), a.y.min(p.y));
        (b.x, b.y) = (b.x.max(p.x), b.y.max(p.y));
    }
    Rect::new(a.x, a.y, b.x - a.x, b.y - a.y)
}

fn stacked(p: &Plot) -> bool {
    match p.kind {
        PlotKind::Bar { grouping, .. }
        | PlotKind::Line { grouping, .. }
        | PlotKind::Area { grouping } => grouping != Grouping::Standard,
        _ => false,
    }
}

/// Whether a plot is drawn here.
pub(crate) fn has_depth(p: &Plot) -> bool {
    match p.kind {
        PlotKind::Surface { .. } => true,
        PlotKind::Bar { .. } | PlotKind::Line { .. } | PlotKind::Area { .. } => p.three_d,
        _ => false,
    }
}

/// Texts along one edge of the box, each with its place from 0 to 1.
struct Names {
    texts: Vec<(f64, ShapedText)>,
    font: Font,
    line: f32,
    title: Option<(ShapedText, Font)>,
}

impl Names {
    fn widest(&self) -> f32 {
        self.texts.iter().map(|t| t.1.width).fold(0.0, f32::max)
    }

    /// Room for the title.
    fn title_room(&self) -> f32 {
        let high = |t: &(ShapedText, Font)| t.0.ascent + t.0.descent + 6.0;
        self.title.as_ref().map_or(0.0, high)
    }

    /// Those that have room `length` pixels apart in all, level or not.
    fn thin(&mut self, length: f32, level: bool) {
        let size = if level {
            self.widest() + 6.0
        } else {
            self.line
        };
        let most = (length / size.max(1.0)).max(1.0);
        let every = (self.texts.len() as f32 / most).ceil().max(1.0) as usize;
        let mut i = 0;
        self.texts.retain(|_| {
            i += 1;
            (i - 1) % every == 0
        });
    }
}

fn names<S: Shaper + ?Sized>(
    cx: &Ctx<S>,
    axis: Option<&Axis>,
    texts: impl Iterator<Item = (f64, String)>,
    most: f32,
) -> Names {
    let blank = Axis::default();
    let axis = axis.unwrap_or(&blank);
    let font = cx.ink.font(&axis.style, 10.0, false);
    let shown = !axis.deleted && axis.labels != TickLabels::None;
    let title = axis.title.as_ref().filter(|_| !axis.deleted).map(|t| {
        let font = cx.ink.font(&t.style, 10.0, true);
        let text = t.text.as_ref().map_or("Axis Title", |t| t.text.as_str());
        (cx.ink.fit(text, &font, cx.canvas.w * 0.8), font)
    });
    Names {
        texts: texts
            .take(if shown { 2000 } else { 0 })
            .map(|(at, t)| (at, cx.ink.fit(&t, &font, most)))
            .collect(),
        line: cx.ink.line_height(&font),
        font,
        title,
    }
}

fn series_name(s: &Series, i: usize) -> String {
    let own = s.name.as_ref().map(|n| n.text.clone());
    own.unwrap_or_else(|| format!("Series{}", i + 1))
}

/// Draws a plot with depth; returns where its front is.
pub(crate) fn draw<S: Shaper + ?Sized>(cx: &mut Ctx<S>, index: usize, area: Rect) -> Rect {
    let chart = cx.chart;
    let plot = &chart.plots[index];
    let mut g = Group::new(chart, index);
    g.measure(chart);
    let rows = plot.series.len();
    if g.n == 0 || rows == 0 || area.w < 8.0 || area.h < 8.0 {
        return area;
    }
    let surface = matches!(plot.kind, PlotKind::Surface { .. });
    // Series stand one behind the other.
    let deep = match plot.kind {
        PlotKind::Bar { .. } => plot.deep,
        PlotKind::Line { .. } | PlotKind::Area { .. } => !stacked(plot),
        _ => true,
    };
    let flat = surface && !plot.three_d;
    let view = match flat {
        // A contour is the surface seen from above.
        true => View3d {
            tilt: 90.0,
            turn: 0.0,
            right_angles: false,
        },
        false => chart
            .view
            .or_else(|| View3d::usual(plot))
            .unwrap_or_default(),
    };
    let across = g.n as f32;
    let depth = match (flat, deep) {
        (true, _) => 1.0,
        (_, true) => (rows as f32 / across).clamp(0.4, 1.5),
        _ => (1.0 / across).clamp(0.12, 0.6),
    };

    let steps = if g.horizontal { area.w } else { area.h } / 32.0;
    let steps = (steps as usize).clamp(2, 10);
    let scale = match surface {
        true => surface_scale(chart, plot),
        false => Scale::new(g.y_range, &Limits { steps, ..g.limits }),
    };
    let ticks = scale.ticks(steps);
    g.ys = scale;
    let code = crate::axes::value_format(chart, &g, &g.y, true);
    let value_text = |v: &f64| Some((g.y_at(*v)?, (cx.options.format)(*v, &code)));
    let mut values = names(
        cx,
        Some(&g.y),
        ticks.iter().filter_map(value_text),
        area.w * 0.3,
    );
    let data =
        (plot.series.iter()).find_map(|s| s.categories.as_ref().filter(|d| !d.cells.is_empty()));
    let band = |i: usize| match surface {
        true => i as f64 / (g.n.max(2) - 1) as f64,
        false => (i as f64 + 0.5) / g.n as f64,
    };
    let mut categories = names(
        cx,
        Some(&g.x),
        (0..g.n).map(|i| (band(i), cx.category(data, i))),
        area.w * 0.3,
    );
    let row = |i: usize| match surface {
        true => i as f64 / (rows.max(2) - 1) as f64,
        false => (i as f64 + 0.5) / rows as f64,
    };
    let depth_axis = chart
        .axes
        .iter()
        .find(|a| a.kind == AxisKind::Series && plot.axes.contains(&a.id));
    let all = plot.series.iter().enumerate();
    let mut series = names(
        cx,
        depth_axis,
        all.take(if deep { 500 } else { 0 })
            .map(|(i, s)| (row(i), series_name(s, i))),
        area.w * 0.25,
    );
    if flat {
        values.texts.clear();
        values.title = None;
    }

    // The box, with room for the texts at its near edges.
    let (level, side) = match g.horizontal {
        true => (&mut values, &mut categories),
        false => (&mut categories, &mut values),
    };
    let beside = side.widest() + 8.0 + side.title_room();
    let behind = match series.texts.is_empty() {
        true => 4.0,
        false => series.widest() + 8.0,
    };
    let below = level.line + 6.0 + level.title_room();
    let turned = view.turn.rem_euclid(360.0) < 180.0;
    let (l, r) = if turned {
        (beside, behind)
    } else {
        (behind, beside)
    };
    let r = inset(
        area,
        l.min(area.w * 0.4),
        4.0,
        r.min(area.w * 0.4),
        below.min(area.h * 0.4),
    );
    let sp = Space::new(view, depth, r);
    let along = sp.u.0.hypot(sp.u.1);
    level.thin(along, true);
    side.thin(sp.w.1.abs(), false);
    series.thin(sp.v.0.hypot(sp.v.1), false);

    walls(cx, &sp, &g, &ticks, flat);
    for (list, u, w) in [(&*level, true, false), (&*side, false, true)] {
        let near = if sp.left { 0.0 } else { 1.0 };
        for (at, text) in &list.texts {
            let half = text.width / 2.0;
            let p = match u {
                true => {
                    let p = sp.at(*at, 0.0, 0.0);
                    Point::new(p.x, p.y + 4.0 + list.line / 2.0)
                }
                false => {
                    let p = sp.at(near, 0.0, *at);
                    let away = if sp.left { -half - 5.0 } else { half + 5.0 };
                    Point::new(p.x + away, p.y)
                }
            };
            cx.ink.centered(p, text.clone(), &list.font);
        }
        if let Some((text, font)) = &list.title {
            let half = (text.ascent + text.descent) / 2.0 + 1.0;
            if w {
                let x = if sp.left {
                    area.x + half
                } else {
                    area.x + area.w - half
                };
                let at = Point::new(x, r.y + r.h / 2.0);
                cx.ink.turned(at, 0.5, -90.0, text.clone(), font);
            } else {
                let at = Point::new(r.x + r.w / 2.0, area.y + area.h - half);
                cx.ink.centered(at, text.clone(), font);
            }
        }
    }
    for (at, text) in &series.texts {
        let far = if sp.left { 1.0 } else { 0.0 };
        let p = sp.at(far, *at, 0.0);
        let half = text.width / 2.0 + 5.0;
        let p = Point::new(if sp.left { p.x + half } else { p.x - half }, p.y);
        cx.ink.centered(p, text.clone(), &series.font);
    }

    match plot.kind {
        PlotKind::Bar { .. } => boxes(cx, &sp, &g, index),
        PlotKind::Line { .. } | PlotKind::Area { .. } => slabs(cx, &sp, &g, index, deep),
        PlotKind::Surface { wireframe } => sheet(cx, &sp, &g, index, wireframe, flat),
        _ => {}
    }
    r
}

/// The lines of the values on the two far walls.
fn walls<S: Shaper + ?Sized>(cx: &mut Ctx<S>, sp: &Space, g: &Group, ticks: &[f64], flat: bool) {
    if flat {
        return;
    }
    let far = if sp.left { 0.0 } else { 1.0 };
    let line = |cx: &mut Ctx<S>, points: [Point; 3], shape: &Shape| {
        let color = cx.ink.fill(&shape.line, Some(GRID_LINE));
        let width = shape.line_width.unwrap_or(0.75) * PT;
        let path = vec![
            PathCmd::MoveTo(points[0]),
            PathCmd::LineTo(points[1]),
            PathCmd::LineTo(points[2]),
        ];
        cx.ink.path(path, color, Some(width));
    };
    if let Some(shape) = &g.y.major_gridlines {
        for f in ticks.iter().filter_map(|v| g.y_at(*v)) {
            let points = match g.horizontal {
                true => [sp.at(f, 0.0, 0.0), sp.at(f, 1.0, 0.0), sp.at(f, 1.0, 1.0)],
                false => [
                    sp.at(far, 0.0, f),
                    sp.at(far, 1.0, f),
                    sp.at(1.0 - far, 1.0, f),
                ],
            };
            line(cx, points, shape);
        }
    }
    // The edges of the floor.
    if !g.x.deleted {
        let near = 1.0 - far;
        let points = match g.horizontal {
            true => [
                sp.at(far, 0.0, 1.0),
                sp.at(far, 0.0, 0.0),
                sp.at(far, 1.0, 0.0),
            ],
            false => [
                sp.at(far, 0.0, 0.0),
                sp.at(near, 0.0, 0.0),
                sp.at(near, 1.0, 0.0),
            ],
        };
        line(cx, points, &g.x.shape);
    }
}

fn boxes<S: Shaper + ?Sized>(cx: &mut Ctx<S>, sp: &Space, g: &Group, index: usize) {
    let plot = &cx.chart.plots[index];
    let PlotKind::Bar { gap, .. } = plot.kind else {
        return;
    };
    let rows = plot.series.len();
    let stacked = stacked(plot);
    // Whether columns of one category stand side by side.
    let beside = !stacked && !plot.deep;
    let gap = gap.clamp(0.0, 500.0);
    // As much room in front and behind as between the columns.
    let share = 100.0 / (100.0 + gap as f64);
    let depth = match plot.deep {
        true => share / rows as f64,
        false => share.max(0.4),
    };
    let base = g.y_at(g.base()).unwrap_or(0.0).clamp(0.0, 1.0);
    let zero = |s: usize, i: usize| {
        let (from, to) = g.spans().get(s)?.get(i).copied().flatten()?;
        let from = if stacked { g.y_at(from)? } else { base };
        let to = g.y_at(to)?;
        let (lo, hi) = (from.min(to).clamp(0.0, 1.0), from.max(to).clamp(0.0, 1.0));
        Some((lo, hi, to))
    };
    // Bodies in one row, from the far one to the near one.
    let mut list: Vec<(usize, usize)> = Vec::new();
    let places = match g.horizontal {
        true => (0..g.n).collect(),
        false => sp.order(g.n),
    };
    let within = |i: usize| -> Vec<usize> {
        let mut all: Vec<usize> = match beside && !g.horizontal {
            true => sp.order(rows),
            false => (0..rows).collect(),
        };
        if stacked {
            // The lowest first; along the page, the farthest.
            let low = |s: &usize| zero(*s, i).map_or(0.0, |z| z.0);
            all.sort_by(|a, b| low(a).total_cmp(&low(b)));
            if g.horizontal && !sp.left {
                all.reverse();
            }
        }
        all
    };
    if plot.deep {
        for s in (0..rows).rev() {
            list.extend(places.iter().map(|i| (s, *i)));
        }
    } else {
        for i in &places {
            list.extend(within(*i).into_iter().map(|s| (s, *i)));
        }
    }
    list.truncate(MOST_BODIES);
    for (si, i) in list {
        let s = &plot.series[si];
        let Some((lo, hi, to)) = zero(si, i) else {
            continue;
        };
        let (start, width) = match beside {
            true => bar_slot(si, rows, gap, 0.0),
            false => bar_slot(0, 1, gap, 0.0),
        };
        let at = |f: f64| {
            let f = (i as f64 + f) / g.n as f64;
            if g.x.reversed { 1.0 - f } else { f }
        };
        let (a, b) = (at(start), at(start + width));
        let along = (a.min(b), a.max(b));
        let v = match plot.deep {
            true => {
                let middle = (si as f64 + 0.5) / rows as f64;
                (middle - depth / 2.0, middle + depth / 2.0)
            }
            false => (0.5 - depth / 2.0, 0.5 + depth / 2.0),
        };
        let own = s.points.get(&i).map(|p| &p.shape);
        let shape = own.filter(|o| o.line != Fill::Auto).unwrap_or(&s.shape);
        let paint = Paint {
            fill: cx.point_fill(plot, s, i),
            line: cx.ink.fill(&shape.line, None),
            width: shape.line_width.unwrap_or(0.75) * PT,
        };
        let front = match g.horizontal {
            true => solid(cx, sp, (lo, hi), v, along, &paint),
            false => solid(cx, sp, along, v, (lo, hi), &paint),
        };
        cx.marks.push(Mark {
            plot: index,
            series: si,
            point: i,
            place: Place::Bar(front),
        });
        let Some((text, font, position)) = cx.data_label(plot, s, i, None) else {
            continue;
        };
        let mut p = center(front);
        let inside = matches!(
            position,
            Some(LabelPosition::Center | LabelPosition::InsideBase | LabelPosition::InsideEnd)
        );
        if !stacked && !inside {
            let grows = if to >= base { 1.0 } else { -1.0 };
            if g.horizontal {
                p.x += grows * (front.w / 2.0 + text.width / 2.0 + 4.0);
            } else {
                p.y -= grows * (front.h / 2.0 + font.size * 0.7);
            }
        }
        cx.put_label(p, text, font);
    }
}

/// Lines as bands and areas as plates.
fn slabs<S: Shaper + ?Sized>(cx: &mut Ctx<S>, sp: &Space, g: &Group, index: usize, deep: bool) {
    let plot = &cx.chart.plots[index];
    let area = matches!(plot.kind, PlotKind::Area { .. });
    let rows = plot.series.len();
    let base = g.y_at(g.base()).unwrap_or(0.0).clamp(0.0, 1.0);
    let order: Vec<usize> = match deep {
        true => (0..rows).rev().collect(),
        false => (0..rows).collect(),
    };
    for si in order {
        let s = &plot.series[si];
        let v = match deep {
            true => {
                let middle = (si as f64 + 0.5) / rows as f64;
                (middle - 0.3 / rows as f64, middle + 0.3 / rows as f64)
            }
            false => (0.2, 0.8),
        };
        let spans: &[Span] = g.spans().get(si).map_or(&[], |s| s.as_slice());
        // Share along, bottom and top of every point.
        let points: Vec<Option<(f64, f64, f64)>> = (spans.iter().enumerate())
            .map(|(i, span)| {
                let (from, to) = (*span)?;
                let u = (i as f64 + 0.5) / g.n as f64;
                let u = if g.x.reversed { 1.0 - u } else { u };
                let from = if deep { base } else { g.y_at(from)? };
                Some((u, from.clamp(0.0, 1.0), g.y_at(to)?.clamp(0.0, 1.0)))
            })
            .collect();
        // Points closer than a pixel add nothing but time.
        let step = (points.len() / 2000).max(1);
        let mut kept: Vec<Option<(f64, f64, f64)>> = points.iter().step_by(step).copied().collect();
        if !sp.left {
            kept.reverse();
        }
        let fill = match area {
            true => cx.series_fill(s),
            false => match &s.shape.line {
                Fill::Auto => cx.series_fill(s),
                line => cx.ink.fill(line, None),
            },
        };
        let paint = Paint {
            fill,
            line: None,
            width: 0.0,
        };
        for w in kept.windows(2) {
            let [Some(a), Some(b)] = w else { continue };
            let top = [(a, v.0), (b, v.0), (b, v.1), (a, v.1)];
            let slope = (b.2 - a.2) * if sp.left { 1.0 } else { -1.0 };
            let by = match area {
                true => 0.86,
                false => (1.0 - slope as f32 * 0.6).clamp(0.65, 1.1),
            };
            face(cx, &top.map(|(p, v)| sp.at(p.0, v, p.2)), &paint, by);
        }
        if area {
            let shape: Vec<_> = kept.iter().flatten().collect();
            if shape.len() > 1 {
                if let Some(end) = shape.last() {
                    let side = [(v.0, end.1), (v.1, end.1), (v.1, end.2), (v.0, end.2)];
                    face(cx, &side.map(|(v, w)| sp.at(end.0, v, w)), &paint, 0.72);
                }
                let over = shape.iter().map(|p| sp.at(p.0, v.0, p.2));
                let under = shape.iter().rev().map(|p| sp.at(p.0, v.0, p.1));
                let front: Vec<Point> = over.chain(under).collect();
                face(cx, &front, &paint, 1.0);
            }
        }
        for (i, p) in points.iter().enumerate() {
            let Some(p) = p else { continue };
            let at = sp.at(p.0, v.0, p.2);
            cx.marks.push(Mark {
                plot: index,
                series: si,
                point: i,
                place: Place::Point(at),
            });
            if let Some((text, font, _)) = cx.data_label(plot, s, i, None) {
                let at = match area {
                    true => sp.at(p.0, v.0, (p.1 + p.2) / 2.0),
                    false => Point::new(at.x, at.y - font.size * 0.8),
                };
                cx.put_label(at, text, font);
            }
        }
    }
}

/// The value axis of a surface: each step has a colour of its own.
pub(crate) fn surface_scale(chart: &Chart, plot: &Plot) -> Scale {
    let axis = chart
        .axes
        .iter()
        .find(|a| a.kind == AxisKind::Value && plot.axes.contains(&a.id));
    let mut range: Option<(f64, f64)> = None;
    for s in &plot.series {
        for v in (0..s.values.cells.len()).filter_map(|i| s.values.number(i)) {
            range = Some(range.map_or((v, v), |(a, b)| (a.min(v), b.max(v))));
        }
    }
    Scale::new(
        range,
        &Limits {
            min: axis.and_then(|a| a.min),
            max: axis.and_then(|a| a.max),
            unit: axis.and_then(|a| a.major_unit),
            steps: 7,
            ..Limits::default()
        },
    )
}

/// The steps of a surface as the legend names them.
pub(crate) fn surface_bands<S: Shaper + ?Sized>(
    cx: &Ctx<S>,
    plot: &Plot,
) -> Vec<(String, Option<Color>)> {
    let ticks = surface_scale(cx.chart, plot).ticks(7);
    let format = plot.series.iter().find_map(|s| s.values.format.as_deref());
    let show = |v: f64| (cx.options.format)(v, format.unwrap_or("General"));
    let band = |(i, w): (usize, &[f64])| {
        let color = default_color(i).resolve(cx.ink.theme);
        (format!("{}-{}", show(w[0]), show(w[1])), Some(color))
    };
    ticks.windows(2).enumerate().take(100).map(band).collect()
}

/// The part of a polygon whose third coordinate is between `lo` and `hi`.
fn between(points: &[[f64; 3]], lo: f64, hi: f64) -> Vec<[f64; 3]> {
    let mut points = points.to_vec();
    for (limit, sign) in [(lo, 1.0), (hi, -1.0)] {
        let inside = |p: &[f64; 3]| (p[2] - limit) * sign >= 0.0;
        let mut out = Vec::with_capacity(points.len() + 1);
        for (i, b) in points.iter().enumerate() {
            let a = &points[(i + points.len() - 1) % points.len()];
            if inside(a) != inside(b) {
                let t = (limit - a[2]) / (b[2] - a[2]);
                out.push([0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t));
            }
            if inside(b) {
                out.push(*b);
            }
        }
        points = out;
    }
    points
}

fn sheet<S: Shaper + ?Sized>(
    cx: &mut Ctx<S>,
    sp: &Space,
    g: &Group,
    index: usize,
    wire: bool,
    flat: bool,
) {
    let plot = &cx.chart.plots[index];
    let ticks = g.ys.ticks(7);
    // Steps between shares of the height.
    let edges: Vec<f64> = ticks.iter().filter_map(|v| g.y_at(*v)).collect();
    if edges.len() < 2 || g.n < 2 || plot.series.len() < 2 {
        return;
    }
    let colors: Vec<Color> = (0..edges.len() - 1)
        .map(|i| default_color(i).resolve(cx.ink.theme))
        .collect();
    let picks = |n: usize| -> Vec<usize> {
        let step = n.div_ceil(MOST_CELLS).max(1);
        let mut all: Vec<usize> = (0..n).step_by(step).collect();
        if all.last() != Some(&(n - 1)) {
            all.push(n - 1);
        }
        all
    };
    let (us, vs) = (picks(g.n), picks(plot.series.len()));
    let height = |s: usize, i: usize| {
        let v = plot.series[s].values.number(i).unwrap_or(0.0);
        g.y_at(v).unwrap_or(0.0).clamp(0.0, 1.0)
    };
    let spot = |s: usize, i: usize| {
        [
            i as f64 / (g.n - 1) as f64,
            s as f64 / (plot.series.len() - 1) as f64,
            height(s, i),
        ]
    };
    let to = |p: &[f64; 3]| sp.at(p[0], p[1], if flat { 0.0 } else { p[2] });
    let bands = |lo: f64, hi: f64| {
        let first = edges.partition_point(|e| *e <= lo).saturating_sub(1);
        let last = edges.partition_point(|e| *e < hi).max(first + 1);
        first..last.min(edges.len() - 1)
    };
    let mesh = Color(cx.ink.theme.light1.0 & 0xFFFF_FF00 | 0x90);
    let columns = sp.order(us.len() - 1);
    for row in (0..vs.len() - 1).rev() {
        for c in &columns {
            let (s0, s1, i0, i1) = (vs[row], vs[row + 1], us[*c], us[*c + 1]);
            let quad = [spot(s0, i0), spot(s0, i1), spot(s1, i1), spot(s1, i0)];
            let (lo, hi) = quad
                .iter()
                .fold((1.0f64, 0.0f64), |(a, b), p| (a.min(p[2]), b.max(p[2])));
            // Light from the upper left.
            let slope = (quad[1][2] + quad[2][2] - quad[0][2] - quad[3][2]) as f32;
            let light = if flat {
                1.0
            } else {
                (1.0 + slope * 0.35).clamp(0.7, 1.25)
            };
            let steps = bands(lo, hi);
            let middle = [0, 1, 2].map(|k| quad.iter().map(|p| p[k]).sum::<f64>() / 4.0);
            let mut parts: Vec<(usize, Vec<[f64; 3]>)> = Vec::new();
            if steps.len() == 1 {
                parts.push((steps.start, quad.to_vec()));
            } else {
                for k in 0..4 {
                    let corner = [quad[k], quad[(k + 1) % 4], middle];
                    for b in steps.clone() {
                        let part = between(&corner, edges[b], edges[b + 1]);
                        if part.len() > 2 {
                            parts.push((b, part));
                        }
                    }
                }
            }
            for (b, part) in &parts {
                let points: Vec<Point> = part.iter().map(to).collect();
                if !wire {
                    let paint = Paint {
                        fill: Some(colors[*b]),
                        line: None,
                        width: 0.0,
                    };
                    face(cx, &points, &paint, light);
                    continue;
                }
                // Lines where one step ends and the next begins.
                for (k, a) in part.iter().enumerate() {
                    let z = &part[(k + 1) % part.len()];
                    let on = |e: f64| (a[2] - e).abs() < 1e-9 && (z[2] - e).abs() < 1e-9;
                    if on(edges[*b]) && *b > 0 {
                        let ends = [to(a), to(z)];
                        cx.ink.line(ends[0], ends[1], PT, Some(colors[*b]));
                    }
                }
            }
            if flat {
                continue;
            }
            for k in 0..4 {
                let (a, z) = (quad[k], quad[(k + 1) % 4]);
                if !wire {
                    cx.ink.line(to(&a), to(&z), 0.75, Some(mesh));
                    continue;
                }
                let line = [a, z];
                for b in bands(a[2].min(z[2]), a[2].max(z[2])) {
                    let part = clip_line(line, edges[b], edges[b + 1]);
                    if let Some([a, z]) = part {
                        cx.ink.line(to(&a), to(&z), PT, Some(colors[b]));
                    }
                }
            }
        }
    }
    if flat {
        let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        let edge = corners.map(|(u, v)| sp.at(u, v, 0.0));
        cx.ink.path(polygon(&edge), Some(GRID_LINE), Some(PT));
    }
    for (si, s) in plot.series.iter().enumerate() {
        for i in 0..s.values.cells.len().min(g.n) {
            if s.values.number(i).is_some() {
                cx.marks.push(Mark {
                    plot: index,
                    series: si,
                    point: i,
                    place: Place::Point(to(&spot(si, i))),
                });
            }
        }
    }
}

fn clip_line([a, b]: [[f64; 3]; 2], lo: f64, hi: f64) -> Option<[[f64; 3]; 2]> {
    let (low, high) = (a[2].min(b[2]), a[2].max(b[2]));
    if high < lo || low > hi {
        return None;
    }
    let cut = |p: [f64; 3]| {
        let limit = p[2].clamp(lo, hi);
        if limit == p[2] || a[2] == b[2] {
            return p;
        }
        let t = (limit - a[2]) / (b[2] - a[2]);
        [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t)
    };
    Some([cut(a), cut(b)])
}

/// A pie as a flat cylinder.
pub(crate) fn pie<S: Shaper + ?Sized>(cx: &mut Ctx<S>, index: usize, area: Rect, start: f32) {
    let plot = &cx.chart.plots[index];
    let Some(s) = plot.series.first() else { return };
    let view = cx.chart.view.unwrap_or(View3d {
        tilt: 30.0,
        ..View3d::default()
    });
    let start = start
        + if cx.chart.view.is_some() {
            view.turn
        } else {
            0.0
        };
    let squash = view.tilt.clamp(5.0, 90.0).to_radians().sin();
    let n = s.values.cells.len();
    let size = |i: usize| s.values.number(i).unwrap_or(0.0).abs();
    let largest = (0..n).map(size).fold(0.0, f64::max);
    if largest <= 0.0 {
        return;
    }
    let total: f64 = (0..n).map(|i| size(i) / largest).sum();
    let pull = |i: usize| {
        let own = s.points.get(&i).and_then(|p| p.explosion);
        own.unwrap_or(s.explosion).clamp(0.0, 400.0) / 100.0
    };
    let out = (0..n.min(5000)).map(pull).fold(0.0, f32::max);
    let (mut side, mut above) = (0.0f32, 0.0f32);
    for i in 0..n.min(200) {
        use LabelPosition::{BestFit, OutsideEnd};
        if let Some((t, _, None | Some(BestFit | OutsideEnd))) =
            cx.data_label(plot, s, i, Some(1.0))
        {
            side = side.max(t.width + 6.0);
            above = above.max(t.ascent + t.descent + 6.0);
        }
    }
    // A quarter of the radius high, less the more it is seen from above.
    let thick = 0.25 * (1.0 - squash * squash).sqrt();
    let wide = (area.w / 2.0 - side).max(area.w / 4.0) / (1.0 + out);
    let tall = (area.h - above * 2.0).max(area.h / 2.0) / (2.0 * squash * (1.0 + out) + thick);
    let radius = wide.min(tall);
    if radius < 1.0 {
        return;
    }
    let high = radius * thick;
    let middle = Point::new(area.x + area.w / 2.0, area.y + (area.h - high) / 2.0);
    let spot = |c: Point, a: f32, r: f32, down: f32| {
        Point::new(c.x + r * a.sin(), c.y - r * a.cos() * squash + down)
    };
    struct Slice {
        i: usize,
        from: f32,
        sweep: f32,
        share: f64,
    }
    let mut slices = Vec::new();
    let mut done = 0.0f64;
    for i in 0..n {
        let share = size(i) / largest / total;
        if share > 0.0 {
            let from = start.to_radians() + (done * std::f64::consts::TAU) as f32;
            slices.push(Slice {
                i,
                from,
                sweep: (share * std::f64::consts::TAU) as f32,
                share,
            });
            done += share;
        }
    }
    let arc = |c: Point, a: f32, b: f32, down: f32| -> Vec<Point> {
        let steps = ((b - a).abs() / 0.06).ceil().clamp(1.0, 120.0) as usize;
        (0..=steps)
            .map(|k| spot(c, a + (b - a) * k as f32 / steps as f32, radius, down))
            .collect()
    };
    // The far ones first: near ones cover their sides.
    let depth = |s: &Slice| (s.from + s.sweep / 2.0).cos();
    slices.sort_by(|a, b| depth(b).total_cmp(&depth(a)));
    let paint = |cx: &Ctx<S>, i: usize| Paint {
        fill: cx.point_fill(plot, s, i),
        line: None,
        width: 0.0,
    };
    let place = |sl: &Slice| {
        let mid = sl.from + sl.sweep / 2.0;
        spot(middle, mid, radius * pull(sl.i), 0.0)
    };
    for sl in &slices {
        let c = place(sl);
        let p = paint(cx, sl.i);
        for a in [sl.from, sl.from + sl.sweep] {
            let wall = [
                c,
                spot(c, a, radius, 0.0),
                spot(c, a, radius, high),
                Point::new(c.x, c.y + high),
            ];
            face(cx, &wall, &p, 0.6);
        }
        // The rim shows where it faces the front: between a quarter and
        // three quarters of the way around, on every turn.
        let first = ((sl.from - FRAC_PI_2) / (2.0 * PI)).floor() as i32;
        for turn in first..=first + 2 {
            let from = FRAC_PI_2 + turn as f32 * 2.0 * PI;
            let (a, b) = (sl.from.max(from), (sl.from + sl.sweep).min(from + PI));
            if a < b {
                let mut rim = arc(c, a, b, 0.0);
                rim.extend(arc(c, b, a, high));
                face(cx, &rim, &p, 0.72);
            }
        }
        let mut top = arc(c, sl.from, sl.from + sl.sweep, 0.0);
        if sl.sweep < 2.0 * PI - 1e-4 {
            top.push(c);
        }
        face(cx, &top, &p, 1.0);
        let own = s.points.get(&sl.i).map(|p| &p.shape);
        let shape = own.filter(|o| o.line != Fill::Auto).unwrap_or(&s.shape);
        let line = cx.ink.fill(&shape.line, None);
        let width = shape.line_width.unwrap_or(0.75) * PT;
        cx.ink.path(polygon(&top), line, Some(width));
    }
    for sl in &slices {
        let c = place(sl);
        cx.marks.push(Mark {
            plot: index,
            series: 0,
            point: sl.i,
            place: Place::Slice {
                center: c,
                inner: 0.0,
                outer: radius,
                start: sl.from.to_degrees().rem_euclid(360.0),
                sweep: sl.sweep.to_degrees(),
            },
        });
        if let Some((text, font, position)) = cx.data_label(plot, s, sl.i, Some(sl.share)) {
            let mid = sl.from + sl.sweep / 2.0;
            let r = pie_label(&text, position, mid, sl.sweep * squash, radius);
            let mut at = spot(c, mid, r, 0.0);
            if r > radius && mid.cos() < 0.0 {
                at.y += high;
            }
            cx.put_label(pt(at.x as f64, at.y as f64), text, font);
        }
    }
}
