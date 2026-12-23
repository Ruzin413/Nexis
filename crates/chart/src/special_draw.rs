//! Draws the types of [`crate::special`]. What they work out from the values
//! becomes an ordinary chart where one can show it, with the rest drawn over
//! it; treemap and sunburst are drawn from nothing.

use std::collections::HashMap;
use std::f32::consts::PI;

use ed_render::{Color, PathCmd, Point, Rect};
use ed_text::Shaper;

use crate::axes::Group;
use crate::draw::{Ctx, Mark, MarkerInk, Options, Place, center, inset};
use crate::ink::{Font, PT, arc, outline, pt};
use crate::model::*;
use crate::special::*;
use crate::stack::bar_slot;

/// Columns a histogram has at most, however narrow they are asked for.
const MAX_BINS: usize = 1000;
/// Fields of a treemap or sunburst that are drawn, the largest first.
const MAX_FIELDS: usize = 5000;
/// Between a line and the text next to it.
const PAD: f32 = 5.0;

/// The chart that is drawn in place of the one in the file.
pub(crate) struct Stand {
    pub chart: Chart,
    pub over: Over,
}

/// What the ordinary chart does not show.
pub(crate) enum Over {
    /// Columns of a histogram.
    Nothing,
    Steps(Vec<Option<Step>>),
    Funnel,
    Boxes(Vec<Vec<Option<Summary>>>),
    Tree(Tree),
}

/// A column of a waterfall.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Step {
    pub from: f64,
    pub to: f64,
    /// 0 up, 1 down, 2 a total.
    pub kind: usize,
}

/// What a box shows of its values.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Summary {
    pub low: f64,
    pub quarters: [f64; 3],
    pub high: f64,
    pub mean: f64,
    /// Within `low` and `high`, those two not among them.
    pub inner: Vec<f64>,
    pub outliers: Vec<f64>,
}

/// The groups of a treemap or sunburst. The first one is the whole.
pub(crate) struct Tree {
    pub all: Vec<Branch>,
}

pub(crate) struct Branch {
    pub name: String,
    pub size: f64,
    /// Which of the outermost groups it is in; that gives its color.
    pub top: usize,
    /// The row of its value, for one without parts.
    pub row: usize,
    /// The largest first.
    pub parts: Vec<usize>,
}

/// One column of a histogram.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Bin {
    pub name: String,
    pub value: f64,
}

fn numbers(d: &Data) -> Vec<f64> {
    let real = |c: &Cell| match c {
        Cell::Number(v) if v.is_finite() => Some(v.clamp(-1e290, 1e290)),
        _ => None,
    };
    d.cells.iter().filter_map(real).collect()
}

fn cell_text(c: Option<&Cell>, format: Option<&str>, options: &Options<'_>) -> String {
    match c {
        Some(Cell::Text(t)) => t.clone(),
        Some(Cell::Number(v)) => (options.format)(*v, format.unwrap_or("General")),
        _ => String::new(),
    }
}

/// The least number of two digits that is not below `v`.
fn two_digits(v: f64) -> f64 {
    let unit = 10f64.powf(v.log10().floor() - 1.0);
    let up = (v / unit - 1e-9).ceil() * unit;
    // 0.1 + 0.2 has no short name.
    let digits = (-unit.log10()).round().clamp(0.0, 300.0) as usize;
    format!("{up:.digits$}").parse().unwrap_or(up)
}

/// The columns of a histogram of `v`, as Excel cuts them.
pub(crate) fn bins(v: &[f64], how: &Bins, show: &dyn Fn(f64) -> String) -> Vec<Bin> {
    let (mut least, mut most) = (f64::INFINITY, f64::NEG_INFINITY);
    for x in v {
        (least, most) = (least.min(*x), most.max(*x));
    }
    if v.is_empty() {
        return Vec::new();
    }
    let lo = how.below.unwrap_or(least);
    let hi = how.above.unwrap_or(most).max(lo);
    let span = hi - lo;
    let ends = usize::from(how.below.is_some()) + usize::from(how.above.is_some());
    let width = match how.rule {
        BinRule::Width(w) => w,
        BinRule::Count(n) => span / (n as usize).saturating_sub(ends).max(1) as f64,
        _ => {
            // Scott's rule.
            let n = v.len() as f64;
            let mean = v.iter().map(|x| x / n).sum::<f64>();
            let spread = v.iter().map(|x| (x - mean).powi(2)).sum::<f64>();
            let spread = (spread / (n - 1.0).max(1.0)).sqrt();
            let width = 3.49 * spread / n.cbrt();
            if width > 0.0 && width.is_finite() {
                two_digits(width)
            } else {
                1.0
            }
        }
    };
    let width = width.max(span / MAX_BINS as f64);
    let width = if width > 0.0 { width } else { 1.0 };
    let count = ((span / width - 1e-9).ceil().max(0.0) as usize).clamp(1, MAX_BINS);
    let mut counts = vec![0usize; count];
    let (mut below, mut above) = (0, 0);
    for x in v {
        if how.below.is_some_and(|b| *x <= b) {
            below += 1;
        } else if how.above.is_some_and(|a| *x > a) {
            above += 1;
        } else {
            let at = (x - lo) / width;
            let i = match how.closed_left {
                true => (at + 1e-9).floor(),
                false => (at - 1e-9).ceil() - 1.0,
            };
            counts[(i.max(0.0) as usize).min(count - 1)] += 1;
        }
    }
    let edge = |i: usize| {
        let e = lo + width * i as f64;
        // Without what adding leaves over, such as 0.30000000000000004.
        let digits = (4.0 - width.log10().floor()).clamp(0.0, 17.0) as usize;
        let short: f64 = format!("{e:.digits$}").parse().unwrap_or(e);
        if (short - e).abs() < width * 1e-9 {
            short
        } else {
            e
        }
    };
    let mut out = Vec::new();
    if let Some(b) = how.below {
        out.push(Bin {
            name: format!("≤ {}", show(b)),
            value: below as f64,
        });
    }
    for (i, n) in counts.iter().enumerate() {
        let (open, close) = match how.closed_left {
            true => ('[', if i + 1 == count { ']' } else { ')' }),
            false if i == 0 && how.below.is_none() => ('[', ']'),
            false => ('(', ']'),
        };
        out.push(Bin {
            name: format!("{open}{}, {}{close}", show(edge(i)), show(edge(i + 1))),
            value: *n as f64,
        });
    }
    if let Some(a) = how.above {
        out.push(Bin {
            name: format!("> {}", show(a)),
            value: above as f64,
        });
    }
    out
}

/// The values of each name added up, in the order the names come.
fn by_name(s: &Series, options: &Options<'_>) -> Vec<Bin> {
    let mut out: Vec<Bin> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for i in 0..s.values.cells.len() {
        let Some(v) = s.values.number(i) else {
            continue;
        };
        let name = match &s.categories {
            Some(d) => cell_text(d.cells.get(i), d.format.as_deref(), options),
            None => (i + 1).to_string(),
        };
        let place = *at.entry(name.clone()).or_insert(out.len());
        if place == out.len() {
            out.push(Bin { name, value: 0.0 });
        }
        out[place].value += v;
    }
    out
}

/// Where the share `q` of the sorted `v` ends.
fn quantile(v: &[f64], q: f64, inclusive: bool) -> f64 {
    let n = v.len() as f64;
    let at = match inclusive {
        true => q * (n - 1.0),
        false => q * (n + 1.0) - 1.0,
    };
    let at = at.clamp(0.0, n - 1.0);
    let i = at.floor() as usize;
    let next = v[(i + 1).min(v.len() - 1)];
    v[i] + (next - v[i]) * (at - i as f64)
}

pub(crate) fn summary(mut v: Vec<f64>, inclusive: bool) -> Option<Summary> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let quarters = [0.25, 0.5, 0.75].map(|q| quantile(&v, q, inclusive));
    let reach = 1.5 * (quarters[2] - quarters[0]);
    let near = |x: &&f64| (quarters[0] - reach..=quarters[2] + reach).contains(*x);
    let low = v.iter().find(near).copied().unwrap_or(quarters[0]);
    let high = v.iter().rev().find(near).copied().unwrap_or(quarters[2]);
    let n = v.len() as f64;
    Some(Summary {
        low,
        quarters,
        high,
        mean: v.iter().map(|x| x / n).sum(),
        inner: v
            .iter()
            .filter(|x| **x > low && **x < high)
            .copied()
            .collect(),
        outliers: v
            .iter()
            .filter(|x| **x < low || **x > high)
            .copied()
            .collect(),
    })
}

/// The columns of a waterfall.
pub(crate) fn steps(d: &Data, totals: &[usize]) -> Vec<Option<Step>> {
    let mut at = 0.0f64;
    let totals: std::collections::HashSet<usize> = totals.iter().copied().collect();
    (0..d.cells.len())
        .map(|i| {
            let v = d.number(i)?;
            if totals.contains(&i) {
                at = v;
                return Some(Step {
                    from: 0.0,
                    to: v,
                    kind: 2,
                });
            }
            let from = at;
            at = (at + v).clamp(-1e290, 1e290);
            Some(Step {
                from,
                to: at,
                kind: usize::from(v < 0.0),
            })
        })
        .collect()
}

/// The groups that the levels of names make of the values above zero.
pub(crate) fn tree(s: &Series, options: &Options<'_>) -> Tree {
    let whole = Branch {
        name: String::new(),
        size: 0.0,
        top: 0,
        row: 0,
        parts: Vec::new(),
    };
    let mut all = vec![whole];
    let mut found: HashMap<(usize, String), usize> = HashMap::new();
    let mut tops = 0;
    let none = Data::default();
    let names = s.categories.as_ref().unwrap_or(&none);
    let format = names.format.as_deref();
    let mut before: Vec<String> = vec![String::new(); names.outer.len()];
    for row in 0..s.values.cells.len() {
        // A blank cell of a group goes on with the one above it.
        let mut fresh = false;
        for (level, cells) in names.outer.iter().enumerate() {
            let text = cell_text(cells.get(row), format, options);
            if !text.is_empty() {
                fresh |= before[level] != text;
                before[level] = text;
            } else if fresh {
                before[level].clear();
            }
        }
        let Some(size) = s.values.number(row).filter(|v| *v > 0.0) else {
            continue;
        };
        let mut at = 0;
        let mut top = None;
        all[0].size += size;
        let leaf = match names.cells.is_empty() {
            true => (row + 1).to_string(),
            false => cell_text(names.cells.get(row), format, options),
        };
        let outer = before.iter().filter(|t| !t.is_empty());
        let path: Vec<(&String, bool)> = outer
            .map(|t| (t, false))
            .chain((!leaf.is_empty()).then_some((&leaf, true)))
            .collect();
        for (name, last) in path {
            // Rows of the same name are fields of their own, groups are one.
            let known = match last {
                true => None,
                false => found.get(&(at, name.clone())).copied(),
            };
            let next = known.unwrap_or_else(|| {
                let new = all.len();
                let own = top.unwrap_or_else(|| {
                    tops += 1;
                    tops - 1
                });
                all.push(Branch {
                    name: name.clone(),
                    size: 0.0,
                    top: own,
                    row,
                    parts: Vec::new(),
                });
                all[at].parts.push(new);
                if !last {
                    found.insert((at, name.clone()), new);
                }
                new
            });
            all[next].size += size;
            top = Some(all[next].top);
            at = next;
        }
    }
    for i in 0..all.len() {
        let mut parts = std::mem::take(&mut all[i].parts);
        parts.sort_by(|a, b| all[*b].size.total_cmp(&all[*a].size));
        all[i].parts = parts;
    }
    Tree { all }
}

fn hidden(values: Vec<Cell>, format: &Option<String>, names: &Option<Data>) -> Series {
    Series {
        categories: names.clone(),
        values: Data {
            cells: values,
            format: format.clone(),
            ..Data::default()
        },
        shape: Shape {
            fill: Fill::None,
            line: Fill::None,
            ..Shape::default()
        },
        ..Series::default()
    }
}

/// A series that only shows in the legend.
fn key(index: usize, name: &str, shape: &Shape) -> Series {
    Series {
        index,
        name: Some(TextSource {
            formula: None,
            text: name.to_owned(),
        }),
        shape: shape.clone(),
        ..Series::default()
    }
}

fn columns(gap: f32, overlap: f32) -> PlotKind {
    PlotKind::Bar {
        horizontal: false,
        grouping: Grouping::Standard,
        gap: gap * 100.0,
        overlap,
    }
}

fn texts(names: impl Iterator<Item = String>) -> Data {
    Data {
        cells: names.map(Cell::Text).collect(),
        levels: 1,
        ..Data::default()
    }
}

/// A chart without its plots, which may hold a million values.
fn frame(c: &Chart) -> Chart {
    Chart {
        title: c.title.clone(),
        legend: c.legend.clone(),
        plots: Vec::new(),
        axes: c.axes.clone(),
        blanks: c.blanks,
        date1904: c.date1904,
        shape: c.shape.clone(),
        plot_shape: c.plot_shape.clone(),
        plot_layout: c.plot_layout,
        table: None,
        view: None,
        style: c.style.clone(),
    }
}

/// What stands for `chart` if it is of one of these types.
pub(crate) fn stand(chart: &Chart, options: &Options<'_>) -> Option<Stand> {
    let (plot, special) = chart.plots.iter().find_map(|p| match &p.kind {
        PlotKind::Special(s) => Some((p, s)),
        _ => None,
    })?;
    let empty = Series::default();
    let one = plot.series.first().unwrap_or(&empty);
    let format = &one.values.format;
    let mut out = frame(chart);
    if let Some(t) = &mut out.title
        && t.text.is_none()
    {
        t.text = Some(TextSource {
            formula: None,
            text: chart.title_shown().unwrap_or_default(),
        });
    }
    let first_axes: Vec<String> = plot.axes.iter().take(2).cloned().collect();
    let with = |kind: PlotKind, series: Vec<Series>| Plot {
        kind,
        series,
        axes: first_axes.clone(),
        ..Plot::default()
    };
    // The legend shows the names, not the series that only make room.
    let hide = |out: &mut Chart, from: usize, n: usize| {
        if let Some(l) = &mut out.legend {
            l.hidden.extend(from..from + n);
        }
    };
    let over = match &special.kind {
        SpecialKind::Histogram(how) | SpecialKind::Pareto(how) => {
            let show = |v: f64| (options.format)(v, format.as_deref().unwrap_or("General"));
            let mut list = match how.rule {
                BinRule::Names => by_name(one, options),
                _ => bins(&numbers(&one.values), how, &show),
            };
            let pareto = matches!(special.kind, SpecialKind::Pareto(_));
            if pareto {
                list.sort_by(|a, b| b.value.total_cmp(&a.value));
            }
            let names = Some(texts(list.iter().map(|b| b.name.clone())));
            let cells = list.iter().map(|b| Cell::Number(b.value)).collect();
            let named = how.rule == BinRule::Names;
            let mut bars = hidden(cells, &format.clone().filter(|_| named), &names);
            bars.shape = one.shape.clone();
            bars.name = one.name.clone();
            bars.index = one.index;
            bars.points = one.points.clone();
            bars.labels = one.labels.clone().or_else(|| plot.labels.clone());
            out.plots.push(with(columns(special.gap, 0.0), vec![bars]));
            let total: f64 = list.iter().map(|b| b.value.max(0.0)).sum();
            if pareto && total > 0.0 {
                let mut sum = 0.0;
                let shares = list.iter().map(|b| {
                    sum += b.value.max(0.0);
                    Cell::Number(sum / total)
                });
                let mut line = hidden(shares.collect(), &Some("0%".into()), &names);
                line.shape = Shape::default();
                line.index = one.index + 1;
                let across = "names of the shares".to_owned();
                out.axes.push(Axis {
                    id: across.clone(),
                    deleted: true,
                    ..Axis::default()
                });
                let shares = plot.axes.get(2).cloned();
                let shares = shares.unwrap_or_else(|| "shares".to_owned());
                if !out.axes.iter().any(|a| a.id == shares) {
                    out.axes.push(Axis {
                        id: shares.clone(),
                        kind: AxisKind::Value,
                        ..Axis::default()
                    });
                }
                for a in out.axes.iter_mut().filter(|a| a.id == shares) {
                    (a.min, a.max) = (a.min.or(Some(0.0)), a.max.or(Some(1.0)));
                    a.crosses = Crossing::Max;
                    a.between = Some(true);
                    if a.format.is_none() || a.format_linked {
                        a.format = Some("0%".into());
                        a.format_linked = false;
                    }
                }
                out.plots.push(Plot {
                    axes: vec![across, shares],
                    ..with(
                        PlotKind::Line {
                            grouping: Grouping::Standard,
                            markers: false,
                        },
                        vec![line],
                    )
                });
                hide(&mut out, 1, 1);
            }
            Over::Nothing
        }
        SpecialKind::Waterfall { totals, .. } => {
            let list = steps(&one.values, totals);
            let ends = |f: fn(f64, f64) -> f64| {
                let end = |s: &Option<Step>| match s {
                    Some(s) => Cell::Number(f(s.from, s.to)),
                    None => Cell::Empty,
                };
                hidden(list.iter().map(end).collect(), format, &one.categories)
            };
            let (high, low) = (ends(f64::max), ends(f64::min));
            let names = ["Increase", "Decrease", "Total"].into_iter().enumerate();
            let mut series: Vec<Series> = names.map(|(i, n)| key(i, n, &one.shape)).collect();
            series.extend([high, low]);
            out.plots.push(with(columns(special.gap, 100.0), series));
            hide(&mut out, 3, 2);
            Over::Steps(list)
        }
        SpecialKind::Boxes(look) => {
            // Rows of the same name make one box.
            let mut names: Vec<String> = Vec::new();
            let mut at: HashMap<String, usize> = HashMap::new();
            let mut values: Vec<Vec<Vec<f64>>> = Vec::new();
            for s in &plot.series {
                let mut own: Vec<Vec<f64>> = Vec::new();
                for (i, c) in s.values.cells.iter().enumerate() {
                    let Cell::Number(v) = c else { continue };
                    let name = match &s.categories {
                        Some(d) if !d.cells.is_empty() => {
                            cell_text(d.cells.get(i), d.format.as_deref(), options)
                        }
                        _ => "1".to_owned(),
                    };
                    let place = *at.entry(name.clone()).or_insert_with(|| {
                        names.push(name);
                        names.len() - 1
                    });
                    if own.len() <= place {
                        own.resize(place + 1, Vec::new());
                    }
                    if v.is_finite() {
                        own[place].push(v.clamp(-1e290, 1e290));
                    }
                }
                values.push(own);
            }
            let boxes: Vec<Vec<Option<Summary>>> = values
                .into_iter()
                .map(|own| {
                    let own = own.into_iter();
                    own.map(|v| summary(v, look.inclusive)).collect()
                })
                .collect();
            let ends = |f: fn(f64, f64) -> f64, end: fn(&Summary) -> [Option<f64>; 2]| {
                let cells = (0..names.len()).map(|i| {
                    let here = boxes.iter().filter_map(|b| b.get(i)?.as_ref());
                    let all = here.flat_map(end).flatten().reduce(f);
                    all.map_or(Cell::Empty, Cell::Number)
                });
                let cells = cells.collect();
                hidden(cells, format, &Some(texts(names.iter().cloned())))
            };
            let high = ends(f64::max, |s| [Some(s.high), s.outliers.last().copied()]);
            let low = ends(f64::min, |s| [Some(s.low), s.outliers.first().copied()]);
            let mut series: Vec<Series> = (plot.series.iter().enumerate())
                .map(|(i, s)| {
                    let name = s.name.as_ref().map(|n| n.text.clone());
                    let name = name.unwrap_or_else(|| format!("Series{}", i + 1));
                    key(s.index, &name, &s.shape)
                })
                .collect();
            let n = series.len();
            series.extend([high, low]);
            out.plots.push(with(columns(special.gap, 100.0), series));
            hide(&mut out, n, 2);
            Over::Boxes(boxes)
        }
        SpecialKind::Funnel => {
            let kind = PlotKind::Bar {
                horizontal: true,
                grouping: Grouping::Standard,
                gap: special.gap * 100.0,
                overlap: 100.0,
            };
            let mut room = hidden(vec![Cell::Empty; one.values.cells.len()], format, &None);
            room.categories = one.categories.clone();
            let across = "widths".to_owned();
            let mut plot = with(kind, vec![room]);
            plot.axes.truncate(1);
            for a in out.axes.iter_mut().filter(|a| plot.axes.contains(&a.id)) {
                a.reversed = !a.reversed;
            }
            plot.axes.push(across.clone());
            out.axes.push(Axis {
                id: across,
                kind: AxisKind::Value,
                deleted: true,
                min: Some(0.0),
                max: Some(1.0),
                ..Axis::default()
            });
            out.plots.push(plot);
            hide(&mut out, 0, 1);
            Over::Funnel
        }
        SpecialKind::Treemap { .. } | SpecialKind::Sunburst => {
            let tree = tree(one, options);
            let mut tops: Vec<&Branch> = tree.all[0].parts.iter().map(|i| &tree.all[*i]).collect();
            tops.sort_by_key(|b| b.top);
            let series = tops.iter().map(|b| key(b.top, &b.name, &one.shape));
            out.plots.push(with(columns(0.0, 0.0), series.collect()));
            Over::Tree(tree)
        }
    };
    Some(Stand { chart: out, over })
}

/// White on what is dark, black on what is light.
fn readable(on: Color) -> Color {
    let part = |shift: u32| ((on.0 >> shift) & 0xFF) as f32;
    let light = 0.299 * part(24) + 0.587 * part(16) + 0.114 * part(8);
    match light > 170.0 {
        true => Color(0x262626FF),
        false => Color(0xFFFFFFFF),
    }
}

fn darker(c: Color) -> Color {
    let part = |shift: u32| ((((c.0 >> shift) & 0xFF) as f32 * 0.72) as u32) << shift;
    Color(part(24) | part(16) | part(8) | (c.0 & 0xFF))
}

/// The font of a label on a field of the color `on`.
fn label_font<S: Shaper + ?Sized>(cx: &Ctx<S>, l: &Labels, on: Option<Color>) -> Font {
    let mut font = cx.ink.font(&l.style, 9.0, false);
    if l.style.color.is_none() {
        font.color = on.map_or(font.color, readable);
    }
    font
}

/// The color of point `i`, which is of the `kind`th sort.
fn color_of<S: Shaper + ?Sized>(cx: &Ctx<S>, s: &Series, i: usize, kind: usize) -> Option<Color> {
    let auto = crate::color::default_color(kind).resolve(cx.ink.theme);
    let all = cx.ink.fill(&s.shape.fill, Some(auto));
    let own = s.points.get(&i).map_or(&Fill::Auto, |p| &p.shape.fill);
    cx.ink.fill(own, all)
}

/// Draws what the ordinary chart in `cx` leaves out. `plot` is the one of
/// the file.
pub(crate) fn over<S: Shaper + ?Sized>(
    cx: &mut Ctx<S>,
    plot: &Plot,
    over: &Over,
    g: &Group,
    r: Rect,
) {
    let PlotKind::Special(special) = &plot.kind else {
        return;
    };
    match over {
        Over::Steps(list) => {
            cx.marks.clear();
            let SpecialKind::Waterfall { lines, .. } = special.kind else {
                return;
            };
            draw_steps(cx, plot, list, lines, special.gap, g, r);
        }
        Over::Funnel => {
            cx.marks.clear();
            draw_funnel(cx, plot, special.gap, g, r);
        }
        Over::Boxes(list) => {
            cx.marks.clear();
            if let SpecialKind::Boxes(look) = &special.kind {
                draw_boxes(cx, plot, list, look, special.gap, g, r);
            }
        }
        // The line has no points of its own.
        Over::Nothing => cx.marks.retain(|m| m.plot == 0),
        Over::Tree(_) => {}
    }
}

fn mark(cx: &mut Ctx<impl Shaper + ?Sized>, series: usize, point: usize, place: Place) {
    cx.marks.push(Mark {
        plot: 0,
        series,
        point,
        place,
    });
}

/// The box between two shares of both axes, inside the plot.
fn part_of(g: &Group, r: Rect, x: (f64, f64), y: (f64, f64)) -> Rect {
    let keep = |v: f64| v.clamp(0.0, 1.0);
    let a = g.place(r, x.0, keep(y.0));
    let b = g.place(r, x.1, keep(y.1));
    let (p, q) = (
        pt(a.0.min(b.0), a.1.min(b.1)),
        pt(a.0.max(b.0), a.1.max(b.1)),
    );
    Rect::new(p.x, p.y, q.x - p.x, q.y - p.y)
}

/// The border the file gives a point or its series.
fn border<S: Shaper + ?Sized>(cx: &mut Ctx<S>, s: &Series, i: usize, r: Rect) {
    let own = s.points.get(&i).map(|p| &p.shape);
    let shape = own.filter(|o| o.line != Fill::Auto).unwrap_or(&s.shape);
    let line = cx.ink.fill(&shape.line, None);
    let width = shape.line_width.unwrap_or(0.75) * PT;
    cx.ink.path(outline(r), line, Some(width));
}

fn draw_steps<S: Shaper + ?Sized>(
    cx: &mut Ctx<S>,
    plot: &Plot,
    list: &[Option<Step>],
    lines: bool,
    gap: f32,
    g: &Group,
    r: Rect,
) {
    let Some(s) = plot.series.first() else { return };
    let (start, width) = bar_slot(0, 1, gap * 100.0, 0.0);
    let mut before: Option<(f64, f64)> = None;
    for (i, step) in list.iter().enumerate() {
        let Some(step) = step else { continue };
        let left = g.x_at(i as f64 + 0.5 + start);
        let right = g.x_at(i as f64 + 0.5 + start + width);
        let ends = (g.y_at(step.from), g.y_at(step.to));
        let ((Some(left), Some(right)), (Some(from), Some(to))) = ((left, right), ends) else {
            continue;
        };
        if let Some((x, y)) = before.filter(|(_, y)| lines && (0.0..=1.0).contains(y)) {
            let (a, b) = (g.place(r, x, y), g.place(r, left, y));
            let gray = Color(0xBFBFBFFF);
            cx.ink
                .line(pt(a.0, a.1), pt(b.0, b.1), 0.75 * PT, Some(gray));
        }
        before = Some((right, to));
        if from.max(to) < 0.0 || from.min(to) > 1.0 {
            continue;
        }
        let rect = part_of(g, r, (left, right), (from, to));
        let fill = color_of(cx, s, i, step.kind);
        cx.ink.rect(rect, fill);
        border(cx, s, i, rect);
        mark(cx, 0, i, Place::Bar(rect));
        let Some((text, font, position)) = cx.data_label(plot, s, i, None) else {
            continue;
        };
        let half = (text.ascent + text.descent) / 2.0 + 3.0;
        // Away from where the column began.
        let up = step.to >= step.from;
        let (end, base) = match up {
            true => (rect.y, rect.y + rect.h),
            false => (rect.y + rect.h, rect.y),
        };
        let away = if up { -half } else { half };
        let y = match position {
            Some(LabelPosition::Center) => rect.y + rect.h / 2.0,
            Some(LabelPosition::InsideEnd) => end - away,
            Some(LabelPosition::InsideBase) => base + away,
            _ => end + away,
        };
        cx.put_label(Point::new(rect.x + rect.w / 2.0, y), text, font);
    }
}

fn draw_funnel<S: Shaper + ?Sized>(cx: &mut Ctx<S>, plot: &Plot, gap: f32, g: &Group, r: Rect) {
    let Some(s) = plot.series.first() else { return };
    let n = s.values.cells.len();
    let value = |i: usize| s.values.number(i).filter(|v| *v > 0.0);
    let most = (0..n).filter_map(value).fold(0.0, f64::max);
    let (start, width) = bar_slot(0, 1, gap * 100.0, 0.0);
    for i in 0..n {
        let Some(v) = value(i) else { continue };
        let near = g.x_at(i as f64 + 0.5 + start);
        let far = g.x_at(i as f64 + 0.5 + start + width);
        let (Some(near), Some(far)) = (near, far) else {
            continue;
        };
        let half = v / most / 2.0;
        let rect = part_of(g, r, (near, far), (0.5 - half, 0.5 + half));
        let fill = color_of(cx, s, i, s.index);
        cx.ink.rect(rect, fill);
        border(cx, s, i, rect);
        mark(cx, 0, i, Place::Bar(rect));
        let labels = s.labels.as_ref().or(plot.labels.as_ref());
        if let Some((text, _, _)) = cx.data_label(plot, s, i, None)
            && let Some(l) = labels
        {
            // Next to a bar too narrow for it the text is on the ground.
            let on = fill.filter(|_| text.width <= rect.w + 4.0);
            let font = label_font(cx, l, on);
            cx.put_label(center(rect), text, font);
        }
    }
}

fn draw_boxes<S: Shaper + ?Sized>(
    cx: &mut Ctx<S>,
    plot: &Plot,
    list: &[Vec<Option<Summary>>],
    look: &Boxes,
    gap: f32,
    g: &Group,
    r: Rect,
) {
    let slot = 1.0 / (list.len().max(1) as f64 * (1.0 + f64::from(gap)));
    let first = (1.0 - slot * list.len() as f64) / 2.0;
    let width = slot * 0.92;
    for (si, (s, boxes)) in plot.series.iter().zip(list).enumerate() {
        let fill = color_of(cx, s, usize::MAX, s.index);
        let auto = fill.map(darker).or(Some(Color(0x595959FF)));
        let line = cx.ink.fill(&s.shape.line, auto);
        let stroke = s.shape.line_width.unwrap_or(0.75) * PT;
        let mut means: Vec<(f64, f64)> = Vec::new();
        for (i, one) in boxes.iter().enumerate() {
            let Some(b) = one else { continue };
            let left = i as f64 + 0.5 + first + slot * si as f64 + (slot - width) / 2.0;
            let at = |share: f64| g.x_at(left + width * share).unwrap_or(0.0);
            let level = |v: f64| g.y_at(v).filter(|y| (-1e-6..=1.000_001).contains(y));
            let spot = |x: f64, y: f64| {
                let p = g.place(r, x, y.clamp(0.0, 1.0));
                pt(p.0, p.1)
            };
            let across = |cx: &mut Ctx<S>, v: f64, from: f64, to: f64| {
                if let Some(y) = level(v) {
                    cx.ink
                        .line(spot(at(from), y), spot(at(to), y), stroke, line);
                }
            };
            let share = |v: f64| g.y_at(v).unwrap_or(0.0);
            let [q1, middle, q3] = b.quarters;
            for (from, to) in [(q3, b.high), (q1, b.low)] {
                let (from_y, to_y) = (share(from), share(to));
                if from != to && from_y.min(to_y) <= 1.0 && from_y.max(to_y) >= 0.0 {
                    let (p, q) = (spot(at(0.5), from_y), spot(at(0.5), to_y));
                    cx.ink.line(p, q, stroke, line);
                    across(cx, to, 0.35, 0.65);
                }
            }
            let ends = (share(q1), share(q3));
            if ends.1 >= 0.0 && ends.0 <= 1.0 {
                let rect = part_of(g, r, (at(0.0), at(1.0)), ends);
                cx.ink.rect(rect, fill);
                cx.ink.path(outline(rect), line, Some(stroke));
                mark(cx, si, i, Place::Bar(rect));
            }
            across(cx, middle, 0.0, 1.0);
            let dot = |symbol, size: f32, fill| MarkerInk {
                symbol,
                size: size * PT,
                fill,
                line,
            };
            let mut dots = Vec::new();
            if look.mean_mark {
                dots.push((b.mean, dot(Symbol::X, 6.0, None)));
            }
            let round = |v: &f64| (*v, dot(Symbol::Circle, 4.0, fill));
            // Thousands of points on one line show no more than some.
            let some = |v: &[f64]| v.len().div_ceil(500).max(1);
            if look.inner_points {
                dots.extend(b.inner.iter().step_by(some(&b.inner)).map(round));
            }
            if look.outliers {
                dots.extend(b.outliers.iter().step_by(some(&b.outliers)).map(round));
            }
            for (v, m) in dots {
                if let Some(y) = level(v) {
                    cx.symbol(spot(at(0.5), y), &m);
                }
            }
            if let Some(y) = level(b.mean) {
                means.push(g.place(r, at(0.5), y));
            }
            let labels = s.labels.as_ref().or(plot.labels.as_ref());
            if let Some(l) = labels.filter(|l| l.value) {
                let font = label_font(cx, l, None);
                let code = l.format.as_deref().or(s.values.format.as_deref());
                for v in [b.low, q1, middle, q3, b.high] {
                    let Some(y) = level(v) else { continue };
                    let text = (cx.options.format)(v, code.unwrap_or("General"));
                    let text = cx.ink.shape(&text, &font);
                    let mut p = spot(at(1.0), y);
                    p.x += text.width / 2.0 + 3.0;
                    cx.put_label(p, text, font);
                }
            }
        }
        if look.mean_line && means.len() > 1 {
            let mut path = Vec::new();
            for (i, p) in means.into_iter().enumerate() {
                let p = pt(p.0, p.1);
                path.push(match i {
                    0 => PathCmd::MoveTo(p),
                    _ => PathCmd::LineTo(p),
                });
            }
            cx.ink.path(path, line, Some(1.5 * PT));
        }
    }
}

/// Draws a treemap or a sunburst into `area`.
pub(crate) fn fields<S: Shaper + ?Sized>(cx: &mut Ctx<S>, plot: &Plot, tree: &Tree, area: Rect) {
    let (PlotKind::Special(special), Some(s)) = (&plot.kind, plot.series.first()) else {
        return;
    };
    if tree.all[0].size <= 0.0 || area.w < 2.0 || area.h < 2.0 {
        return;
    }
    let mut left = MAX_FIELDS;
    match special.kind {
        SpecialKind::Treemap { heads } => {
            let tiles = Tiles {
                plot,
                s,
                tree,
                heads,
            };
            tiles.draw(cx, 0, area, 0, &mut left);
        }
        SpecialKind::Sunburst => {
            let depth = depth(tree, 0).max(1);
            let radius = area.w.min(area.h) / 2.0;
            let rings = Rings {
                plot,
                s,
                tree,
                center: center(area),
                ring: radius / (depth + 1) as f32,
            };
            rings.draw(cx, 0, (0.0, 2.0 * PI), 1, &mut left);
        }
        _ => {}
    }
}

fn depth(tree: &Tree, of: usize) -> usize {
    let parts = tree.all[of].parts.iter();
    parts.map(|p| depth(tree, *p) + 1).max().unwrap_or(0)
}

/// The text of a field: its name, its size, or both.
fn field_text<S: Shaper + ?Sized>(cx: &Ctx<S>, l: &Labels, s: &Series, b: &Branch) -> String {
    let mut parts = Vec::new();
    if let (true, Some(n)) = (l.series, &s.name) {
        parts.push(n.text.clone());
    }
    if l.category {
        parts.push(b.name.clone());
    }
    if l.value {
        let code = l.format.as_deref().or(s.values.format.as_deref());
        parts.push((cx.options.format)(b.size, code.unwrap_or("General")));
    }
    parts.join(l.separator.as_deref().unwrap_or(", "))
}

struct Tiles<'a> {
    plot: &'a Plot,
    s: &'a Series,
    tree: &'a Tree,
    heads: Heads,
}

/// Divides `area` by `sizes`, the largest first, into fields that are as
/// near to squares as they can be.
pub(crate) fn squares(sizes: &[f64], area: Rect) -> Vec<Rect> {
    let mut out = Vec::with_capacity(sizes.len());
    let mut rest = area;
    let mut left: f64 = sizes.iter().sum();
    let mut from = 0;
    while from < sizes.len() && left > 0.0 {
        let short = f64::from(rest.w.min(rest.h)).max(1e-6);
        let per = f64::from(rest.w) * f64::from(rest.h) / left;
        // The worst shape in a row with this sum.
        let worst = |sum: f64, large: f64, small: f64| {
            let thick = sum * per / short;
            let long = |v: f64| v * per / thick;
            (long(large) / thick).max(thick / long(small))
        };
        let (mut to, mut sum) = (from + 1, sizes[from]);
        while to < sizes.len() {
            let more = sum + sizes[to];
            if worst(more, sizes[from], sizes[to]) > worst(sum, sizes[from], sizes[to - 1]) {
                break;
            }
            sum = more;
            to += 1;
        }
        let share = (sum / left) as f32;
        let mut done = 0.0f64;
        for v in &sizes[from..to] {
            let (a, b) = ((done / sum) as f32, ((done + v) / sum) as f32);
            done += v;
            out.push(match rest.w >= rest.h {
                true => Rect::new(
                    rest.x,
                    rest.y + rest.h * a,
                    rest.w * share,
                    rest.h * (b - a),
                ),
                false => Rect::new(
                    rest.x + rest.w * a,
                    rest.y,
                    rest.w * (b - a),
                    rest.h * share,
                ),
            });
        }
        rest = match rest.w >= rest.h {
            true => inset(rest, rest.w * share, 0.0, 0.0, 0.0),
            false => inset(rest, 0.0, rest.h * share, 0.0, 0.0),
        };
        left = sizes[to..].iter().sum();
        from = to;
    }
    out.resize(sizes.len(), Rect::new(rest.x, rest.y, 0.0, 0.0));
    out
}

impl Tiles<'_> {
    fn draw<S: Shaper + ?Sized>(
        &self,
        cx: &mut Ctx<S>,
        of: usize,
        area: Rect,
        level: usize,
        left: &mut usize,
    ) {
        let all = &self.tree.all;
        let parts = &all[of].parts;
        let parts = &parts[..parts.len().min(*left)];
        *left -= parts.len();
        let sizes: Vec<f64> = parts.iter().map(|p| all[*p].size).collect();
        for (p, tile) in parts.iter().zip(squares(&sizes, area)) {
            let b = &all[*p];
            if tile.w < 0.5 || tile.h < 0.5 {
                continue;
            }
            if b.parts.is_empty() {
                let color = color_of(cx, self.s, b.row, b.top);
                let field = inset(tile, 0.75, 0.75, 0.75, 0.75);
                cx.ink.rect(field, color);
                border(cx, self.s, b.row, field);
                mark(cx, 0, b.row, Place::Bar(field));
                self.name(cx, b, field, color, false);
                continue;
            }
            let color = color_of(cx, self.s, usize::MAX, b.top);
            let mut inner = tile;
            if level == 0 && self.heads == Heads::Banner {
                let font = cx.ink.font(&TextStyle::default(), 9.0, false);
                let high = cx.ink.line_height(&font) + 4.0;
                if high * 2.0 < tile.h {
                    let head = Rect::new(tile.x, tile.y, tile.w, high);
                    let head = inset(head, 0.75, 0.75, 0.75, 0.75);
                    cx.ink.rect(head, color);
                    self.name(cx, b, head, color, true);
                    inner = inset(tile, 0.0, high, 0.0, 0.0);
                }
            }
            self.draw(cx, *p, inner, level + 1, left);
            if level == 0 && self.heads == Heads::Over {
                self.name(cx, b, tile, color, true);
            }
        }
    }

    /// The name of a group is at the top, that of a field at the bottom.
    fn name<S: Shaper + ?Sized>(
        &self,
        cx: &mut Ctx<S>,
        b: &Branch,
        r: Rect,
        on: Option<Color>,
        head: bool,
    ) {
        let Some(l) = self.s.labels.as_ref().or(self.plot.labels.as_ref()) else {
            return;
        };
        let text = field_text(cx, l, self.s, b);
        if text.is_empty() {
            return;
        }
        let font = label_font(cx, l, on);
        let line = cx.ink.line_height(&font);
        let room = r.w - 2.0 * PAD;
        if r.h < line || room < font.size {
            return;
        }
        let text = cx.ink.fit(&text, &font, room);
        let y = match head {
            true => r.y + (PAD / 2.0).min((r.h - line) / 2.0) + text.ascent,
            false => r.y + r.h - PAD / 2.0 - text.descent,
        };
        // A group's name lies over its first field, which has its own below.
        cx.ink.text(r.x + PAD, y, text, &font);
    }
}

struct Rings<'a> {
    plot: &'a Plot,
    s: &'a Series,
    tree: &'a Tree,
    center: Point,
    /// How wide a ring is, and the hole in the middle.
    ring: f32,
}

impl Rings<'_> {
    fn draw<S: Shaper + ?Sized>(
        &self,
        cx: &mut Ctx<S>,
        of: usize,
        (start, sweep): (f32, f32),
        level: usize,
        left: &mut usize,
    ) {
        let all = &self.tree.all;
        let whole = &all[of];
        let (inner, outer) = (self.ring * level as f32, self.ring * (level + 1) as f32);
        let mut done = 0.0f64;
        for p in &whole.parts {
            if *left == 0 {
                return;
            }
            *left -= 1;
            let b = &all[*p];
            let from = start + sweep * (done / whole.size) as f32;
            done += b.size;
            let part = sweep * (b.size / whole.size) as f32;
            let leaf = b.parts.is_empty();
            let row = if leaf { b.row } else { usize::MAX };
            let color = color_of(cx, self.s, row, b.top);
            let mut path = Vec::new();
            arc(&mut path, self.center, outer, from, from + part, true);
            let full = part > 2.0 * PI - 1e-4;
            if full {
                path.push(PathCmd::Close);
            }
            arc(&mut path, self.center, inner, from + part, from, full);
            path.push(PathCmd::Close);
            cx.ink.path(path.clone(), color, None);
            let ground = cx.ink.theme.light1;
            let shape = &self.s.shape;
            let line = cx.ink.fill(&shape.line, Some(ground));
            let width = shape.line_width.unwrap_or(1.5) * PT;
            cx.ink.path(path, line, Some(width));
            if leaf {
                let place = Place::Slice {
                    center: self.center,
                    inner,
                    outer,
                    start: from.to_degrees(),
                    sweep: part.to_degrees(),
                };
                mark(cx, 0, b.row, place);
            }
            self.name(cx, b, (inner, outer), from + part / 2.0, part, color);
            self.draw(cx, *p, (from, part), level + 1, left);
        }
    }

    /// The name runs from the middle outwards, never upside down.
    fn name<S: Shaper + ?Sized>(
        &self,
        cx: &mut Ctx<S>,
        b: &Branch,
        (inner, outer): (f32, f32),
        middle: f32,
        sweep: f32,
        on: Option<Color>,
    ) {
        let Some(l) = self.s.labels.as_ref().or(self.plot.labels.as_ref()) else {
            return;
        };
        let text = field_text(cx, l, self.s, b);
        let font = label_font(cx, l, on);
        let r = (inner + outer) / 2.0;
        let line = cx.ink.line_height(&font);
        if text.is_empty() || r * sweep < line * 0.9 || outer - inner < font.size * 1.5 {
            return;
        }
        let text = cx.ink.fit(&text, &font, outer - inner - PAD);
        let at = Point::new(
            self.center.x + r * middle.sin(),
            self.center.y - r * middle.cos(),
        );
        let turn = middle.to_degrees();
        let turn = if turn < 180.0 {
            turn - 90.0
        } else {
            turn - 270.0
        };
        cx.ink.turned(at, 0.5, turn, text, &font);
    }
}
