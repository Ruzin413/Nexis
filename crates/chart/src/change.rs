//! Changes to a chart at a click: its parts, its look and its colors, and
//! rows that become the series.

use crate::color::{ChartColor, ColorMod, ThemeSlot, default_color};
use crate::kinds::{Look, letters};
use crate::model::*;

/// What is shown beside the data, or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Title,
    AxisTitles,
    /// The value beside every point.
    Labels,
    /// The numbers below the chart.
    Table,
    Gridlines,
}

/// The lines through the points that are offered.
pub static TREND_LINES: [(&str, Option<Trend>); 5] = [
    ("None", None),
    ("Linear", Some(trend(TrendKind::Linear, 0.0))),
    ("Exponential", Some(trend(TrendKind::Exponential, 0.0))),
    (
        "Linear, Two Points Ahead",
        Some(trend(TrendKind::Linear, 2.0)),
    ),
    (
        "Average of Two Points",
        Some(trend(TrendKind::MovingAverage(2), 0.0)),
    ),
];

const fn trend(kind: TrendKind, forward: f64) -> Trend {
    Trend {
        kind,
        forward,
        backward: 0.0,
        intercept: None,
        show_equation: false,
        show_fit: false,
        name: None,
        shape: Shape {
            fill: Fill::Auto,
            line: Fill::Auto,
            line_width: Some(1.5),
            dash: Dash::RoundDot,
        },
    }
}

/// A look for the whole chart; its colors are apart.
#[derive(Debug)]
pub struct Style {
    pub name: &'static str,
    /// Behind the chart; `None` lets the slide or page show.
    paper: Option<(ThemeSlot, f32)>,
    /// Letters are light.
    pub dark: bool,
    pub gridlines: bool,
    pub labels: bool,
    /// The numbers beside the value axis.
    values: bool,
    /// Percent of a bar between two.
    pub gap: f32,
    /// Bars are drawn as their outline.
    pub hollow: bool,
}

impl Style {
    pub fn paper_color(&self) -> Option<ChartColor> {
        self.paper.map(|(slot, share)| shade_of(slot, share))
    }
}

const PLAIN: Style = Style {
    name: "Plain",
    paper: None,
    dark: false,
    gridlines: true,
    labels: false,
    values: true,
    gap: 150.0,
    hollow: false,
};

pub static STYLES: [Style; 8] = [
    PLAIN,
    Style {
        name: "Without Lines",
        gridlines: false,
        ..PLAIN
    },
    Style {
        name: "Numbers on the Points",
        gridlines: false,
        labels: true,
        values: false,
        gap: 80.0,
        ..PLAIN
    },
    Style {
        name: "Light Paper",
        paper: Some((ThemeSlot::Light2, 0.2)),
        gap: 100.0,
        ..PLAIN
    },
    Style {
        name: "Outlines",
        hollow: true,
        ..PLAIN
    },
    Style {
        name: "Close Together",
        gap: 30.0,
        ..PLAIN
    },
    Style {
        name: "Dark",
        paper: Some((ThemeSlot::Dark1, 0.75)),
        dark: true,
        ..PLAIN
    },
    Style {
        name: "Dark, Numbers on the Points",
        paper: Some((ThemeSlot::Dark2, 1.0)),
        dark: true,
        gridlines: false,
        labels: true,
        values: false,
        gap: 80.0,
        ..PLAIN
    },
];

/// The colors of the series, by turns of the theme's: the first is Office's
/// own.
pub static COLORS: [(&str, &[u8]); 10] = [
    ("Colorful 1", &[]),
    ("Colorful 2", &[1, 3, 5]),
    ("Colorful 3", &[0, 2, 4]),
    ("Colorful 4", &[5, 4, 3, 2, 1, 0]),
    ("One Color 1", &[0]),
    ("One Color 2", &[1]),
    ("One Color 3", &[2]),
    ("One Color 4", &[3]),
    ("One Color 5", &[4]),
    ("One Color 6", &[5]),
];

/// The color of the series (or the slice) `i` of `count` in one of
/// [`COLORS`].
pub fn color_of(set: usize, i: usize, count: usize) -> ChartColor {
    let turns = COLORS.get(set).map_or(&[][..], |c| c.1);
    let Some(accent) = turns.get(i % turns.len().max(1)) else {
        return default_color(i);
    };
    let mut color = ChartColor::theme(ThemeSlot::Accent(*accent));
    let (step, steps) = match turns {
        // From dark to light over all there are.
        [_] => (i % count.max(1), count.max(1)),
        _ => (i / turns.len() % 3, 3),
    };
    if turns.len() == 1 && steps > 1 {
        let share = step as f32 / (steps - 1) as f32;
        if share < 0.5 {
            color.mods = vec![ColorMod::LumMod(hundredths(0.5 + share))];
        } else {
            let keep = hundredths(1.0 - (share - 0.5) * 1.2);
            color.mods = lighter(keep);
        }
    } else if step == 1 {
        color.mods = vec![ColorMod::LumMod(0.6)];
    } else if step == 2 {
        color.mods = lighter(0.6);
    }
    color
}

/// As a file has it.
fn hundredths(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

fn lighter(keep: f32) -> Vec<ColorMod> {
    match keep < 1.0 {
        true => vec![
            ColorMod::LumMod(keep),
            ColorMod::LumOff(hundredths(1.0 - keep)),
        ],
        false => Vec::new(),
    }
}

fn shade_of(slot: ThemeSlot, share: f32) -> ChartColor {
    let mut c = ChartColor::theme(slot);
    c.mods = lighter(share);
    c
}

/// Cells in a row or a column of a sheet.
#[derive(Clone, Debug, PartialEq)]
struct Cells {
    sheet: String,
    /// Column and row of the first and the last.
    from: (usize, usize),
    to: (usize, usize),
}

impl Cells {
    /// `Sheet1!$B$2:$B$5`
    fn parse(formula: &str) -> Option<Cells> {
        let (sheet, cells) = formula.rsplit_once('!')?;
        let one = |s: &str| {
            let s = s.replace('$', "");
            let digits = s.find(|c: char| c.is_ascii_digit())?;
            let (column, row) = s.split_at(digits);
            if column.is_empty() || column.len() > 3 {
                return None;
            }
            let column = column.bytes().try_fold(0usize, |n, b| {
                let b = b.to_ascii_uppercase();
                b.is_ascii_uppercase()
                    .then(|| n * 26 + usize::from(b - b'A') + 1)
            })?;
            Some((column - 1, row.parse::<usize>().ok()?.checked_sub(1)?))
        };
        let (from, to) = match cells.split_once(':') {
            Some((a, b)) => (one(a)?, one(b)?),
            None => (one(cells)?, one(cells)?),
        };
        let line = from.0 == to.0 || from.1 == to.1;
        (line && from.0 <= to.0 && from.1 <= to.1).then(|| Cells {
            sheet: sheet.to_string(),
            from,
            to,
        })
    }

    fn at(&self, i: usize, across: bool) -> Option<(usize, usize)> {
        let at = match across {
            true => (self.from.0 + i, self.from.1),
            false => (self.from.0, self.from.1 + i),
        };
        (at.0 <= self.to.0 && at.1 <= self.to.1).then_some(at)
    }
}

/// The cells at these places as one range, when they follow each other.
fn joined(sheet: &str, places: &[(usize, usize)]) -> Option<String> {
    let (first, last) = (places.first()?, places.last()?);
    let on = |by: (usize, usize)| {
        places
            .windows(2)
            .all(|w| (w[0].0 + by.0, w[0].1 + by.1) == w[1])
    };
    if places.len() > 1 && !on((1, 0)) && !on((0, 1)) {
        return None;
    }
    let name = |p: &(usize, usize)| format!("${}${}", letters(p.0), p.1 + 1);
    Some(match places.len() {
        1 => format!("{sheet}!{}", name(first)),
        _ => format!("{sheet}!{}:{}", name(first), name(last)),
    })
}

impl Chart {
    fn series_mut(&mut self) -> impl Iterator<Item = &mut Series> {
        self.plots.iter_mut().flat_map(|p| &mut p.series)
    }

    /// The first two axes of those that are shown: for the names and for the
    /// values, or X and Y.
    fn main_axes(&self) -> Vec<usize> {
        let shown = self.axes.iter().enumerate();
        let shown = shown.filter(|(_, a)| a.kind != AxisKind::Series);
        shown.map(|(i, _)| i).take(2).collect()
    }

    fn value_axis(&self) -> Option<usize> {
        self.main_axes().get(1).copied()
    }

    pub fn has_axes(&self) -> bool {
        !self.axes.is_empty()
    }

    pub fn shows(&self, part: Part) -> bool {
        match part {
            Part::Title => self.title.is_some(),
            Part::AxisTitles => {
                let main = self.main_axes();
                !main.is_empty() && main.iter().any(|i| self.axes[*i].title.is_some())
            }
            Part::Labels => {
                let mut all = self.plots.iter().flat_map(|p| &p.series).peekable();
                all.peek().is_some() && all.all(|s| s.labels.is_some())
            }
            Part::Table => self.table.is_some(),
            Part::Gridlines => self
                .value_axis()
                .is_some_and(|i| self.axes[i].major_gridlines.is_some()),
        }
    }

    /// The color of the letters: that of others there are.
    fn letters_color(&self) -> Option<ChartColor> {
        let title = self.title.as_ref().map(|t| &t.style);
        let legend = self.legend.as_ref().map(|l| &l.style);
        let all = title.into_iter().chain(legend).chain([&self.style]);
        let axes = self.axes.iter().map(|a| &a.style);
        all.chain(axes).find_map(|s| s.color.clone())
    }

    fn words(&self, size: f32) -> TextStyle {
        let gray = shade_of(ThemeSlot::Dark1, 0.65);
        TextStyle {
            size: Some(size),
            bold: Some(false),
            color: Some(self.letters_color().unwrap_or(gray)),
            ..TextStyle::default()
        }
    }

    /// Shows a part, or hides it.
    pub fn show(&mut self, part: Part, on: bool, look: &Look) {
        let title = |text: &str, size: f32, c: &Chart| Title {
            text: Some(TextSource {
                formula: None,
                text: text.into(),
            }),
            style: c.words(size),
            ..Title::default()
        };
        if self.shows(part) == on {
            return;
        }
        match part {
            Part::Title => {
                let new = title("Chart Title", (look.text_size * 1.5).round(), self);
                self.title = on.then_some(new);
            }
            Part::AxisTitles => {
                for i in self.main_axes() {
                    let new = title("Axis Title", look.text_size, self);
                    self.axes[i].title = on.then_some(new);
                }
            }
            Part::Labels => {
                for s in self.series_mut() {
                    s.point_labels.clear();
                    s.labels = on.then(|| {
                        s.labels.take().unwrap_or(Labels {
                            value: true,
                            ..Labels::default()
                        })
                    });
                }
            }
            Part::Table => {
                self.table = on.then(|| DataTable {
                    across: true,
                    down: true,
                    outline: true,
                    keys: true,
                    ..DataTable::default()
                })
            }
            Part::Gridlines => {
                let line = Shape {
                    line: Fill::Solid(shade_of(ThemeSlot::Dark1, 0.15)),
                    line_width: Some(0.75),
                    ..Shape::default()
                };
                if let Some(i) = self.value_axis() {
                    self.axes[i].major_gridlines = on.then_some(line);
                }
            }
        }
    }

    pub fn set_legend(&mut self, place: Option<LegendPosition>, look: &Look) {
        let style = self.words(look.text_size);
        self.legend = place.map(|position| Legend {
            position,
            layout: ManualLayout::default(),
            ..self.legend.take().unwrap_or(Legend {
                style,
                ..Legend::default()
            })
        });
    }

    /// Whether lines through the points of a series can be drawn.
    pub fn takes_trends(&self) -> bool {
        let takes = |p: &Plot| match &p.kind {
            _ if p.three_d => false,
            PlotKind::Bar { grouping, .. } | PlotKind::Line { grouping, .. } => {
                *grouping == Grouping::Standard
            }
            PlotKind::Area { grouping } => *grouping == Grouping::Standard,
            PlotKind::Scatter { .. } | PlotKind::Bubble { .. } | PlotKind::Stock => true,
            _ => false,
        };
        self.plots.iter().any(takes)
    }

    /// The one of [`TREND_LINES`] that every series has.
    pub fn trend_line(&self) -> Option<usize> {
        let mut all = self.plots.iter().flat_map(|p| &p.series);
        let of = |s: &Series| {
            TREND_LINES
                .iter()
                .position(|(_, t)| match (t, &s.trends[..]) {
                    (None, []) => true,
                    (Some(t), [own]) => (own.kind, own.forward) == (t.kind, t.forward),
                    _ => false,
                })
        };
        let first = of(all.next()?)?;
        all.all(|s| of(s) == Some(first)).then_some(first)
    }

    /// Draws one of [`TREND_LINES`] through the points of every series.
    pub fn set_trend_line(&mut self, which: usize) {
        if let Some((_, t)) = TREND_LINES.get(which) {
            for s in self.series_mut() {
                s.trends = t.clone().into_iter().collect();
            }
        }
    }

    /// Gives the chart one of [`STYLES`]. What it says and its colors stay.
    pub fn set_style(&mut self, which: usize, look: &Look) {
        let Some(style) = STYLES.get(which) else {
            return;
        };
        self.shape = Shape {
            fill: style.paper_color().map_or(Fill::None, Fill::Solid),
            line: Fill::None,
            ..Shape::default()
        };
        self.plot_shape = Shape {
            fill: Fill::None,
            line: Fill::None,
            ..Shape::default()
        };
        let ink = match style.dark {
            true => ChartColor::theme(ThemeSlot::Light1),
            false => shade_of(ThemeSlot::Dark1, 0.65),
        };
        let mut line = ink.clone();
        if style.dark {
            line.mods = vec![ColorMod::Alpha(0.25)];
        } else {
            line.mods = lighter(0.15);
        }
        let line = Shape {
            line: Fill::Solid(line),
            line_width: Some(0.75),
            ..Shape::default()
        };
        self.style.color = Some(ink.clone());
        let titles = self.axes.iter_mut().filter_map(|a| a.title.as_mut());
        for t in self.title.iter_mut().chain(titles) {
            t.style.color = Some(ink.clone());
        }
        if let Some(l) = &mut self.legend {
            l.style.color = Some(ink.clone());
        }
        if let Some(t) = &mut self.table {
            t.style.color = Some(ink.clone());
        }
        for a in &mut self.axes {
            a.style.color = Some(ink.clone());
        }
        self.show(Part::Labels, style.labels, look);
        for s in self.series_mut() {
            if let Some(l) = &mut s.labels {
                l.style.color = Some(ink.clone());
            }
        }
        if let Some(i) = self.value_axis() {
            self.axes[i].major_gridlines = style.gridlines.then(|| line.clone());
            // Two of values, X and Y, both need their numbers.
            if self.axes.iter().any(|a| a.kind != AxisKind::Value) {
                self.axes[i].labels = match style.values {
                    true => TickLabels::NextToAxis,
                    false => TickLabels::None,
                };
            }
        }
        for p in &mut self.plots {
            let PlotKind::Bar { gap, .. } = &mut p.kind else {
                continue;
            };
            *gap = style.gap;
            for s in &mut p.series {
                let now = match (&s.shape.fill, &s.shape.line) {
                    (Fill::Solid(c), _) | (Fill::None, Fill::Solid(c)) => c.clone(),
                    _ => default_color(s.index),
                };
                s.shape = match style.hollow {
                    true => Shape {
                        fill: Fill::None,
                        line: Fill::Solid(now),
                        line_width: Some(2.0),
                        ..Shape::default()
                    },
                    false if now == default_color(s.index) => Shape::default(),
                    false => Shape {
                        fill: Fill::Solid(now),
                        ..Shape::default()
                    },
                };
            }
        }
    }

    /// Gives the series, or the slices of a pie, one of [`COLORS`].
    pub fn set_colors(&mut self, set: usize) {
        let count = self.plots.iter().map(|p| p.series.len()).sum();
        let mut at = 0;
        for p in &mut self.plots {
            let lines = matches!(
                p.kind,
                PlotKind::Line { .. }
                    | PlotKind::Scatter { .. }
                    | PlotKind::Stock
                    | PlotKind::Radar { filled: false, .. }
            ) && !p.three_d;
            let round = matches!(
                p.kind,
                PlotKind::Pie { .. } | PlotKind::Doughnut { .. } | PlotKind::OfPie { .. }
            );
            let slices = round || (p.vary_colors && p.series.len() == 1);
            for s in &mut p.series {
                let color = |i, n| match set {
                    0 => Fill::Auto,
                    _ => Fill::Solid(color_of(set, i, n)),
                };
                if slices {
                    let n = s.values.cells.len();
                    // A file with thousands of slices has no use for that
                    // many colors.
                    for i in 0..n.min(200) {
                        s.points.entry(i).or_default().shape.fill = color(i, n);
                    }
                    if set == 0 {
                        s.points.retain(|_, p| *p != PointStyle::default());
                    }
                    continue;
                }
                let own = color(at, count);
                at += 1;
                for p in s.points.values_mut() {
                    p.shape.fill = Fill::Auto;
                }
                if lines {
                    // Points without a line between them keep none.
                    if s.shape.line != Fill::None {
                        s.shape.line = own.clone();
                    }
                    if let Some(m) = &mut s.marker {
                        (m.shape.fill, m.shape.line) = (own.clone(), own);
                    }
                } else if s.shape.fill == Fill::None {
                    s.shape.line = match own {
                        Fill::Auto => Fill::Solid(default_color(s.index)),
                        own => own,
                    };
                } else {
                    s.shape.fill = own;
                }
            }
        }
    }

    /// Makes the names the series and the series the names. Says why when
    /// that cannot be.
    pub fn switch_rows(&mut self) -> Result<(), &'static str> {
        const NOT_ONE: &str = "The numbers of this chart are not one table.";
        let [plot] = &mut self.plots[..] else {
            return Err("A chart of two kinds cannot be turned.");
        };
        let old = &plot.series;
        let first = old.first().ok_or(NOT_ONE)?;
        let names = first.categories.as_ref();
        let count = old.iter().map(|s| s.values.cells.len()).max().unwrap_or(0);
        let same = |s: &Series| s.sizes.is_none() && s.categories.as_ref() == names;
        if count == 0 || names.is_some_and(|n| n.levels > 1) || !old.iter().all(same) {
            return Err(NOT_ONE);
        }
        // More series than a sheet has columns, or a chart can show.
        if count > 255 {
            return Err("A chart can have at most 255 series.");
        }
        let range = |d: &Data| d.formula.as_deref().and_then(Cells::parse);
        let from = names.and_then(range);
        let heads: Vec<Option<Cells>> = old
            .iter()
            .map(|s| Cells::parse(s.name.as_ref()?.formula.as_deref()?))
            .collect();
        let columns: Vec<Option<Cells>> = old.iter().map(|s| range(&s.values)).collect();
        // One number each says nothing of the direction; the names do.
        let long = columns.iter().chain([&from]).flatten();
        let mut long = long.filter(|c| c.from != c.to);
        let across = long.next().is_some_and(|c| c.from.1 == c.to.1);
        let place = |c: &Option<Cells>, i: usize| c.as_ref()?.at(i, across);
        let row = |cells: &[Option<Cells>], i: usize| {
            let sheet = &cells.first()?.as_ref()?.sheet;
            if !cells.iter().flatten().all(|c| c.sheet == *sheet) {
                return None;
            }
            let places: Option<Vec<_>> = cells.iter().map(|c| place(c, i)).collect();
            joined(sheet, &places?)
        };
        let text = |c: Option<&Cell>| match c {
            Some(Cell::Text(t)) => t.clone(),
            Some(Cell::Number(v)) => crate::format_number(*v, "General"),
            _ => String::new(),
        };
        let categories = old.iter().any(|s| s.name.is_some()).then(|| Data {
            formula: row(&heads, 0),
            cells: old
                .iter()
                .map(|s| Cell::Text(s.name.as_ref().map_or(String::new(), |n| n.text.clone())))
                .collect(),
            format: None,
            levels: 1,
            ..Data::default()
        });
        let labels = old.iter().all(|s| s.labels.is_some());
        let labels = first.labels.clone().filter(|_| labels);
        let new: Vec<Series> = (0..count)
            .map(|i| {
                let dress = old.get(i).cloned().unwrap_or(Series {
                    labels: labels.clone(),
                    marker: first.marker.clone(),
                    smooth: first.smooth,
                    shape: Shape {
                        line_width: first.shape.line_width,
                        ..Shape::default()
                    },
                    ..Series::default()
                });
                let name = names.map(|n| TextSource {
                    formula: row(std::slice::from_ref(&from), i),
                    text: text(n.cells.get(i)),
                });
                Series {
                    index: i,
                    name,
                    categories: categories.clone(),
                    values: Data {
                        formula: row(&columns, i),
                        cells: old
                            .iter()
                            .map(|s| s.values.cells.get(i).cloned().unwrap_or_default())
                            .collect(),
                        format: first.values.format.clone(),
                        levels: 1,
                        ..Data::default()
                    },
                    points: Default::default(),
                    point_labels: Default::default(),
                    ..dress
                }
            })
            .collect();
        plot.series = new;
        Ok(())
    }
}

#[cfg(test)]
#[path = "change_tests.rs"]
mod tests;
