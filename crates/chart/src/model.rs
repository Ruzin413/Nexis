//! What a chart is made of, as its file states it. Sizes are in points.

use std::collections::{BTreeMap, HashSet};

use crate::color::ChartColor;

/// The most points one series may have: the rows of a worksheet.
pub const MAX_POINTS: usize = 1_048_576;

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Cell {
    #[default]
    Empty,
    Number(f64),
    Text(String),
}

/// A row or column of values, and the cells it came from.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Data {
    /// As written in the file, such as `Sheet1!$B$2:$B$5`. None for values
    /// typed into the chart itself.
    pub formula: Option<String>,
    pub cells: Vec<Cell>,
    /// The number format of the source cells.
    pub format: Option<String>,
    /// Columns (or rows) of a multi-level category range; otherwise 1.
    /// `cells` holds the innermost level only.
    pub levels: usize,
}

impl Data {
    /// The value to plot: text counts as zero, as in Excel, and what cannot
    /// be plotted is missing.
    pub fn number(&self, i: usize) -> Option<f64> {
        match self.cells.get(i)? {
            Cell::Number(v) if v.is_finite() => Some(v.clamp(-1e290, 1e290)),
            Cell::Text(_) => Some(0.0),
            _ => None,
        }
    }
}

/// A title or name: its text, and the cells it came from if any.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TextSource {
    pub formula: Option<String>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Fill {
    /// Not stated: Office's default for the part.
    #[default]
    Auto,
    None,
    Solid(ChartColor),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Shape {
    pub fill: Fill,
    pub line: Fill,
    pub line_width: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct TextStyle {
    pub size: Option<f32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub color: Option<ChartColor>,
    pub font: Option<String>,
    /// Degrees clockwise. None lets the layout choose.
    pub angle: Option<f32>,
}

/// A place given by hand, in fractions of the chart.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct ManualLayout {
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub w: Option<f32>,
    pub h: Option<f32>,
    /// For the plot: the place is of the plot without its axis labels.
    pub inner: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Title {
    /// None: named after the only series, or a placeholder.
    pub text: Option<TextSource>,
    pub style: TextStyle,
    pub overlay: bool,
    pub layout: ManualLayout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LegendPosition {
    #[default]
    Right,
    Left,
    Top,
    Bottom,
    TopRight,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Legend {
    pub position: LegendPosition,
    pub overlay: bool,
    pub style: TextStyle,
    pub layout: ManualLayout,
    /// Entries left out, by their place in the legend.
    pub hidden: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Grouping {
    /// Side by side for bars; each on its own for lines and areas.
    #[default]
    Standard,
    Stacked,
    /// Stacked, as shares of 100%.
    Percent,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlotKind {
    /// Columns, or bars when `horizontal`. `gap` and `overlap` are percent
    /// of a bar's width.
    Bar {
        horizontal: bool,
        grouping: Grouping,
        gap: f32,
        overlap: f32,
    },
    Line {
        grouping: Grouping,
        markers: bool,
    },
    Area {
        grouping: Grouping,
    },
    /// `start` is in degrees clockwise from the top.
    Pie {
        start: f32,
    },
    /// `hole` is the share of the radius, 0 to 1.
    Doughnut {
        start: f32,
        hole: f32,
    },
    Scatter {
        lines: bool,
        smooth: bool,
    },
    /// A type this crate does not draw, by its name in the file, such as
    /// `radarChart`. Its series are still read.
    Unsupported(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Symbol {
    Circle,
    Square,
    Diamond,
    Triangle,
    X,
    Star,
    Plus,
    Dot,
    Dash,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub enum MarkerSymbol {
    #[default]
    Auto,
    None,
    Shape(Symbol),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Marker {
    pub symbol: MarkerSymbol,
    pub size: Option<f32>,
    pub shape: Shape,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelPosition {
    BestFit,
    Center,
    InsideEnd,
    InsideBase,
    OutsideEnd,
    Left,
    Right,
    Above,
    Below,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Labels {
    pub value: bool,
    pub category: bool,
    pub series: bool,
    pub percent: bool,
    pub separator: Option<String>,
    pub position: Option<LabelPosition>,
    pub format: Option<String>,
    pub style: TextStyle,
    /// Text typed over the label.
    pub text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct PointStyle {
    pub shape: Shape,
    pub marker: Option<Marker>,
    /// Percent of the radius a pie slice is pulled out.
    pub explosion: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Series {
    /// Picks the default colour.
    pub index: usize,
    pub name: Option<TextSource>,
    /// Category names, or the X values of a scatter chart.
    pub categories: Option<Data>,
    /// Values, or the Y values of a scatter chart.
    pub values: Data,
    pub shape: Shape,
    pub invert_negative: bool,
    pub smooth: bool,
    pub marker: Option<Marker>,
    pub explosion: f32,
    pub points: BTreeMap<usize, PointStyle>,
    pub labels: Option<Labels>,
    /// Labels of single points; None for a deleted one.
    pub point_labels: BTreeMap<usize, Option<Labels>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plot {
    pub kind: PlotKind,
    /// The file asks for a 3-D look; it is drawn flat.
    pub three_d: bool,
    /// Colour each point of a single series differently.
    pub vary_colors: bool,
    pub series: Vec<Series>,
    pub labels: Option<Labels>,
    /// Ids of the axes it is drawn on.
    pub axes: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AxisKind {
    #[default]
    Category,
    /// Drawn like a category axis, evenly spaced.
    Date,
    Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Crossing {
    /// At zero, or the end nearest to it.
    #[default]
    Auto,
    Min,
    Max,
    At(f64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TickMark {
    None,
    #[default]
    Outside,
    Inside,
    Cross,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TickLabels {
    #[default]
    NextToAxis,
    Low,
    High,
    None,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Axis {
    pub id: String,
    pub kind: AxisKind,
    pub deleted: bool,
    pub title: Option<Title>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub major_unit: Option<f64>,
    pub log_base: Option<f64>,
    pub reversed: bool,
    pub format: Option<String>,
    /// Use the source cells' format instead of `format`.
    pub format_linked: bool,
    /// None: no gridlines.
    pub major_gridlines: Option<Shape>,
    pub major_ticks: TickMark,
    pub labels: TickLabels,
    /// Where this axis crosses the other one.
    pub crosses: Crossing,
    /// For a value axis: points sit in the middle of their category, not on
    /// its edge. None when the file does not say.
    pub between: Option<bool>,
    /// Show every n-th category.
    pub label_skip: Option<usize>,
    pub shape: Shape,
    pub style: TextStyle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Blanks {
    #[default]
    Gap,
    Zero,
    /// Lines join the points on both sides.
    Span,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Chart {
    pub title: Option<Title>,
    pub legend: Option<Legend>,
    /// Usually one; more when types are combined. Drawn in order.
    pub plots: Vec<Plot>,
    pub axes: Vec<Axis>,
    pub blanks: Blanks,
    pub date1904: bool,
    /// The whole chart's background and border.
    pub shape: Shape,
    pub plot_shape: Shape,
    pub plot_layout: ManualLayout,
    pub style: TextStyle,
}

/// Cells a chart takes data from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Reference {
    /// Without a leading `=`.
    pub formula: String,
    /// More than 1 for categories that span several columns or rows.
    pub levels: usize,
}

impl Chart {
    /// The types in this chart that are not drawn.
    pub fn unsupported(&self) -> impl Iterator<Item = &str> {
        self.plots.iter().filter_map(|p| match &p.kind {
            PlotKind::Unsupported(name) => Some(name.as_str()),
            _ => None,
        })
    }

    /// Every range the chart uses, each once.
    pub fn references(&self) -> Vec<Reference> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let mut add = |formula: &Option<String>, levels: usize| {
            let Some(formula) = formula else { return };
            if seen.insert(formula.clone()) {
                out.push(Reference {
                    formula: formula.clone(),
                    levels,
                });
            }
        };
        let titles = self.axes.iter().filter_map(|a| a.title.as_ref());
        for t in self.title.iter().chain(titles) {
            if let Some(text) = &t.text {
                add(&text.formula, 1);
            }
        }
        for s in self.plots.iter().flat_map(|p| &p.series) {
            if let Some(name) = &s.name {
                add(&name.formula, 1);
            }
            for d in s.categories.iter().chain([&s.values]) {
                add(&d.formula, d.levels.max(1));
            }
        }
        out
    }

    /// Replaces the stored values of every part of the chart that uses
    /// `formula` with the cells of that range, row by row. Pass errors and
    /// blanks as [`Cell::Empty`]. `text` turns a number into the text a name
    /// or title shows. Returns whether the chart uses the range.
    pub fn set_data(
        &mut self,
        formula: &str,
        rows: &[Vec<Cell>],
        text: &dyn Fn(f64) -> String,
    ) -> bool {
        let mut used = false;
        let mut name = |t: &mut TextSource| {
            if t.formula.as_deref() == Some(formula) {
                used = true;
                let words: Vec<String> = rows
                    .iter()
                    .flatten()
                    .take(256)
                    .filter_map(|c| match c {
                        Cell::Empty => None,
                        Cell::Number(v) => Some(text(*v)),
                        Cell::Text(s) => Some(s.clone()),
                    })
                    .collect();
                t.text = words.join(" ");
            }
        };
        let titles = self.axes.iter_mut().filter_map(|a| a.title.as_mut());
        for t in self.title.iter_mut().chain(titles) {
            t.text.iter_mut().for_each(&mut name);
        }
        let mut data_used = false;
        for s in self.plots.iter_mut().flat_map(|p| &mut p.series) {
            s.name.iter_mut().for_each(&mut name);
            for d in s.categories.iter_mut().chain([&mut s.values]) {
                if d.formula.as_deref() == Some(formula) {
                    data_used = true;
                    d.cells = innermost(rows, d.levels);
                }
            }
        }
        used || data_used
    }
}

/// The cells of a range in order; of several levels only the innermost.
fn innermost(rows: &[Vec<Cell>], levels: usize) -> Vec<Cell> {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    if levels <= 1 {
        return rows.iter().flatten().take(MAX_POINTS).cloned().collect();
    }
    if columns == levels {
        let last = |r: &Vec<Cell>| r.get(levels - 1).cloned().unwrap_or_default();
        return rows.iter().take(MAX_POINTS).map(last).collect();
    }
    let last = rows.last().map(Vec::as_slice).unwrap_or_default();
    last.iter().take(MAX_POINTS).cloned().collect()
}
