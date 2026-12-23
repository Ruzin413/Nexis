//! Every kind of chart Office offers, made from a table of cells.

use crate::color::{ChartColor, ColorMod, ThemeSlot};
use crate::model::*;
use crate::special::{BinRule, Bins, Boxes, Heads, Special, SpecialKind};

/// A kind of chart as people choose it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Column(Stacking),
    Column3d(Stacking),
    /// Columns in rows one behind the other.
    ColumnDeep,
    Bar(Stacking),
    Bar3d(Stacking),
    Line(Stacking),
    LineMarkers(Stacking),
    Line3d,
    Pie,
    Pie3d,
    PieOfPie,
    BarOfPie,
    Doughnut,
    Area(Stacking),
    Area3d(Stacking),
    Scatter,
    ScatterSmoothMarkers,
    ScatterSmooth,
    ScatterLinesMarkers,
    ScatterLines,
    Bubble,
    Bubble3d,
    /// High, low, close.
    Stock,
    /// Open, high, low, close.
    StockOpen,
    /// The same two with the volume as columns.
    StockVolume,
    StockVolumeOpen,
    Surface,
    SurfaceWire,
    Contour,
    ContourWire,
    Radar,
    RadarMarkers,
    RadarFilled,
    ColumnLine,
    /// The line with an axis of its own on the right.
    ColumnLineSecond,
    AreaColumn,
    Histogram,
    Pareto,
    BoxWhisker,
    Waterfall,
    Funnel,
    Treemap,
    Sunburst,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stacking {
    /// Side by side; lines and areas each on its own.
    Beside,
    Stacked,
    Percent,
}
use Stacking::{Beside, Percent, Stacked};

/// The kinds in the groups they are offered in, each with its name.
pub const KINDS: [(&str, &[(Kind, &str)]); 10] = [
    (
        "Column",
        &[
            (Kind::Column(Beside), "Clustered Column"),
            (Kind::Column(Stacked), "Stacked Column"),
            (Kind::Column(Percent), "100% Stacked Column"),
            (Kind::Column3d(Beside), "3-D Clustered Column"),
            (Kind::Column3d(Stacked), "3-D Stacked Column"),
            (Kind::Column3d(Percent), "3-D 100% Stacked Column"),
            (Kind::ColumnDeep, "3-D Column"),
        ],
    ),
    (
        "Line",
        &[
            (Kind::Line(Beside), "Line"),
            (Kind::Line(Stacked), "Stacked Line"),
            (Kind::Line(Percent), "100% Stacked Line"),
            (Kind::LineMarkers(Beside), "Line with Markers"),
            (Kind::LineMarkers(Stacked), "Stacked Line with Markers"),
            (Kind::LineMarkers(Percent), "100% Stacked Line with Markers"),
            (Kind::Line3d, "3-D Line"),
        ],
    ),
    (
        "Pie",
        &[
            (Kind::Pie, "Pie"),
            (Kind::Pie3d, "3-D Pie"),
            (Kind::PieOfPie, "Pie of Pie"),
            (Kind::BarOfPie, "Bar of Pie"),
            (Kind::Doughnut, "Doughnut"),
        ],
    ),
    (
        "Bar",
        &[
            (Kind::Bar(Beside), "Clustered Bar"),
            (Kind::Bar(Stacked), "Stacked Bar"),
            (Kind::Bar(Percent), "100% Stacked Bar"),
            (Kind::Bar3d(Beside), "3-D Clustered Bar"),
            (Kind::Bar3d(Stacked), "3-D Stacked Bar"),
            (Kind::Bar3d(Percent), "3-D 100% Stacked Bar"),
        ],
    ),
    (
        "Area",
        &[
            (Kind::Area(Beside), "Area"),
            (Kind::Area(Stacked), "Stacked Area"),
            (Kind::Area(Percent), "100% Stacked Area"),
            (Kind::Area3d(Beside), "3-D Area"),
            (Kind::Area3d(Stacked), "3-D Stacked Area"),
            (Kind::Area3d(Percent), "3-D 100% Stacked Area"),
        ],
    ),
    (
        "Scatter",
        &[
            (Kind::Scatter, "Scatter"),
            (Kind::ScatterSmoothMarkers, "Smooth Lines and Markers"),
            (Kind::ScatterSmooth, "Smooth Lines"),
            (Kind::ScatterLinesMarkers, "Straight Lines and Markers"),
            (Kind::ScatterLines, "Straight Lines"),
            (Kind::Bubble, "Bubble"),
            (Kind::Bubble3d, "3-D Bubble"),
        ],
    ),
    (
        "Stock",
        &[
            (Kind::Stock, "High-Low-Close"),
            (Kind::StockOpen, "Open-High-Low-Close"),
            (Kind::StockVolume, "Volume-High-Low-Close"),
            (Kind::StockVolumeOpen, "Volume-Open-High-Low-Close"),
        ],
    ),
    (
        "Surface",
        &[
            (Kind::Surface, "3-D Surface"),
            (Kind::SurfaceWire, "Wireframe 3-D Surface"),
            (Kind::Contour, "Contour"),
            (Kind::ContourWire, "Wireframe Contour"),
        ],
    ),
    (
        "Radar",
        &[
            (Kind::Radar, "Radar"),
            (Kind::RadarMarkers, "Radar with Markers"),
            (Kind::RadarFilled, "Filled Radar"),
        ],
    ),
    (
        "Combo",
        &[
            (Kind::ColumnLine, "Column and Line"),
            (Kind::ColumnLineSecond, "Column and Line on a Second Axis"),
            (Kind::AreaColumn, "Stacked Area and Column"),
        ],
    ),
];

/// The kinds that only workbooks offer.
pub const SHEET_KINDS: [(&str, &[(Kind, &str)]); 3] = [
    (
        "Hierarchy",
        &[(Kind::Treemap, "Treemap"), (Kind::Sunburst, "Sunburst")],
    ),
    (
        "Statistical",
        &[
            (Kind::Histogram, "Histogram"),
            (Kind::Pareto, "Pareto"),
            (Kind::BoxWhisker, "Box and Whisker"),
        ],
    ),
    (
        "Waterfall",
        &[(Kind::Waterfall, "Waterfall"), (Kind::Funnel, "Funnel")],
    ),
];

/// A column (or row) of the table: its heading and its cells.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Column {
    pub name: Option<TextSource>,
    pub data: Data,
}

/// What a chart is made from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    /// Category names, or the X values of a scatter or bubble chart.
    pub labels: Option<Column>,
    pub columns: Vec<Column>,
}

/// What the program a chart is for wants of a new one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// Points: 12 on slides, 9 or 10 on paper and sheets.
    pub text_size: f32,
    /// A white box with a border around it.
    pub framed: bool,
}

fn grey(share: f32) -> ChartColor {
    ChartColor {
        base: crate::color::BaseColor::Theme(ThemeSlot::Dark1),
        mods: vec![
            ColorMod::LumMod(share),
            // As the file has it: 1 - 0.65 is not quite 0.35.
            ColorMod::LumOff(((1.0 - share) * 100.0).round() / 100.0),
        ],
    }
}

fn hair_line() -> Shape {
    Shape {
        fill: Fill::Auto,
        line: Fill::Solid(grey(0.15)),
        line_width: Some(0.75),
        ..Shape::default()
    }
}

impl Stacking {
    fn grouping(self) -> Grouping {
        match self {
            Beside => Grouping::Standard,
            Stacked => Grouping::Stacked,
            Percent => Grouping::Percent,
        }
    }
}

const X: &str = "500000001";
const Y: &str = "500000002";
const X2: &str = "500000003";
const Y2: &str = "500000004";
const DEPTH: &str = "500000005";

impl Kind {
    pub fn name(self) -> &'static str {
        let mut all = KINDS.iter().chain(&SHEET_KINDS).flat_map(|g| g.1);
        all.find(|k| k.0 == self).map_or("", |k| k.1)
    }

    /// Columns of numbers one series takes.
    fn takes(self) -> usize {
        match self {
            Kind::Bubble | Kind::Bubble3d => 2,
            _ => 1,
        }
    }

    fn scatter(self) -> bool {
        use Kind::*;
        matches!(
            self,
            Scatter
                | ScatterSmoothMarkers
                | ScatterSmooth
                | ScatterLinesMarkers
                | ScatterLines
                | Bubble
                | Bubble3d
        )
    }

    fn round(self) -> bool {
        use Kind::*;
        matches!(self, Pie | Pie3d | PieOfPie | BarOfPie | Doughnut)
    }

    /// Whether the chart shows one series only.
    fn one_series(self) -> bool {
        use Kind::*;
        match self {
            Doughnut => false,
            Histogram | Pareto | Waterfall | Funnel | Treemap | Sunburst => true,
            _ => self.round(),
        }
    }

    /// Whether the first column holds X values rather than names.
    pub fn wants_numbers(self) -> bool {
        self.scatter()
    }

    /// How many of `n` series go to the first plot of a kind with two.
    fn first_plot(self, n: usize) -> usize {
        match self {
            Kind::ColumnLine | Kind::ColumnLineSecond => n.saturating_sub(1).max(1),
            // The last ones are columns, as in Office.
            Kind::AreaColumn => n.div_ceil(2),
            Kind::StockVolume | Kind::StockVolumeOpen => 1,
            _ => n,
        }
    }

    /// The parts of a chart of this kind for `n` series: what draws them and
    /// how many of them.
    fn plots(self, n: usize) -> Vec<(Plot, usize)> {
        use Kind as K;
        let bar = |horizontal, s: Stacking| PlotKind::Bar {
            horizontal,
            grouping: s.grouping(),
            gap: match s {
                Beside => 219.0,
                _ => 150.0,
            },
            overlap: match s {
                Beside => -27.0,
                _ => 100.0,
            },
        };
        let line = |s: Stacking| PlotKind::Line {
            grouping: s.grouping(),
            // Each series says whether it has them; in depth there are none.
            markers: self != K::Line3d,
        };
        let of_pie = |bar| PlotKind::OfPie {
            bar,
            gap: 100.0,
            second: 0.75,
            split: Split::Auto,
        };
        let scatter = |smooth| PlotKind::Scatter {
            lines: true,
            smooth,
        };
        let special = |kind, gap| PlotKind::Special(Special { kind, gap });
        let kind = match self {
            K::Column(s) | K::Column3d(s) => bar(false, s),
            K::ColumnDeep => bar(false, Beside),
            K::Bar(s) => PlotKind::Bar {
                horizontal: true,
                grouping: s.grouping(),
                gap: if s == Beside { 182.0 } else { 150.0 },
                overlap: if s == Beside { 0.0 } else { 100.0 },
            },
            K::Bar3d(s) => bar(true, s),
            K::Line(s) | K::LineMarkers(s) => line(s),
            K::Line3d => line(Beside),
            K::Pie | K::Pie3d => PlotKind::Pie { start: 0.0 },
            K::PieOfPie => of_pie(false),
            K::BarOfPie => of_pie(true),
            K::Doughnut => PlotKind::Doughnut {
                start: 0.0,
                hole: 0.75,
            },
            K::Area(s) | K::Area3d(s) => PlotKind::Area {
                grouping: s.grouping(),
            },
            K::Scatter | K::ScatterLinesMarkers | K::ScatterLines => scatter(false),
            K::ScatterSmoothMarkers | K::ScatterSmooth => scatter(true),
            K::Bubble | K::Bubble3d => PlotKind::Bubble {
                scale: 1.0,
                by_width: false,
            },
            K::Stock | K::StockOpen | K::StockVolume | K::StockVolumeOpen => PlotKind::Stock,
            K::Surface | K::Contour => PlotKind::Surface { wireframe: false },
            K::SurfaceWire | K::ContourWire => PlotKind::Surface { wireframe: true },
            K::Radar => PlotKind::Radar {
                markers: true,
                filled: false,
            },
            K::RadarMarkers => PlotKind::Radar {
                markers: true,
                filled: false,
            },
            K::RadarFilled => PlotKind::Radar {
                markers: false,
                filled: true,
            },
            K::ColumnLine | K::ColumnLineSecond => bar(false, Beside),
            K::AreaColumn => PlotKind::Area {
                grouping: Grouping::Stacked,
            },
            K::Histogram => special(SpecialKind::Histogram(Bins::default()), 0.0),
            K::Pareto => special(
                SpecialKind::Pareto(Bins {
                    rule: BinRule::Names,
                    ..Bins::default()
                }),
                0.0,
            ),
            K::BoxWhisker => special(SpecialKind::Boxes(Boxes::default()), 1.0),
            K::Waterfall => special(
                SpecialKind::Waterfall {
                    totals: Vec::new(),
                    lines: true,
                },
                0.5,
            ),
            K::Funnel => special(SpecialKind::Funnel, 0.06),
            K::Treemap => special(SpecialKind::Treemap { heads: Heads::Over }, 0.0),
            K::Sunburst => special(SpecialKind::Sunburst, 0.0),
        };
        let three_d = matches!(
            self,
            K::Column3d(_)
                | K::ColumnDeep
                | K::Bar3d(_)
                | K::Line3d
                | K::Pie3d
                | K::Area3d(_)
                | K::Bubble3d
                | K::Surface
                | K::SurfaceWire
        );
        let mut axes = vec![X.to_string(), Y.to_string()];
        if matches!(self, K::ColumnDeep | K::Line3d | K::Area3d(Beside))
            || matches!(kind, PlotKind::Surface { .. })
        {
            axes.push(DEPTH.into());
        }
        match self {
            K::Pareto => axes.push(Y2.into()),
            K::Funnel => axes.truncate(1),
            _ if self.round() || matches!(self, K::Treemap | K::Sunburst) => axes.clear(),
            _ => {}
        }
        // Their names or values are part of how they are read.
        let labels = match self {
            K::Waterfall | K::Funnel => Some(Labels {
                value: true,
                ..Labels::default()
            }),
            K::Treemap | K::Sunburst => Some(Labels {
                category: true,
                ..Labels::default()
            }),
            _ => None,
        };
        let mut first = Plot {
            kind,
            three_d,
            deep: self == K::ColumnDeep,
            vary_colors: self.round(),
            axes,
            labels,
            ..Plot::default()
        };
        let at = self.first_plot(n).min(n);
        let second = |kind, own_axis: bool| Plot {
            kind,
            axes: match own_axis {
                true => vec![X2.into(), Y2.into()],
                false => vec![X.into(), Y.into()],
            },
            ..Plot::default()
        };
        let line_shape = || Shape {
            fill: Fill::Auto,
            line: Fill::Solid(grey(0.65)),
            line_width: Some(0.75),
            ..Shape::default()
        };
        let boxes = || UpDown {
            gap: 150.0,
            up: Shape {
                fill: Fill::Solid(ChartColor::theme(ThemeSlot::Light1)),
                ..line_shape()
            },
            down: Shape {
                fill: Fill::Solid(grey(0.65)),
                ..line_shape()
            },
        };
        let stock = |mut p: Plot, open: bool| {
            p.high_low = Some(line_shape());
            p.up_down = open.then(boxes);
            p
        };
        match self {
            K::Stock => vec![(stock(first, false), n)],
            K::StockOpen => vec![(stock(first, true), n)],
            K::StockVolume | K::StockVolumeOpen => {
                first.kind = bar(false, Beside);
                let prices = second(PlotKind::Stock, true);
                vec![
                    (first, at),
                    (stock(prices, self == K::StockVolumeOpen), n - at),
                ]
            }
            K::ColumnLine => vec![(first, at), (second(line(Beside), false), n - at)],
            K::ColumnLineSecond => vec![(first, at), (second(line(Beside), true), n - at)],
            K::AreaColumn => vec![(first, at), (second(bar(false, Beside), false), n - at)],
            _ => vec![(first, n)],
        }
    }

    /// How a new series of this kind looks beyond its colour.
    fn dress(self, s: &mut Series, p: &Plot) {
        use Kind as K;
        let none = || {
            Some(Marker {
                symbol: MarkerSymbol::None,
                ..Marker::default()
            })
        };
        let dot = || {
            Some(Marker {
                symbol: MarkerSymbol::Shape(Symbol::Circle),
                size: Some(5.0),
                shape: Shape::default(),
            })
        };
        s.marker = None;
        s.smooth = false;
        s.shape.line = Fill::Auto;
        s.shape.line_width = None;
        match p.kind {
            PlotKind::Line { .. } if !p.three_d => {
                s.shape.line_width = Some(2.25);
                s.marker = match self {
                    K::LineMarkers(_) => dot(),
                    _ => none(),
                };
            }
            PlotKind::Scatter { .. } => {
                s.smooth = matches!(self, K::ScatterSmooth | K::ScatterSmoothMarkers);
                s.shape.line_width = Some(1.5);
                s.marker = match self {
                    K::ScatterLines | K::ScatterSmooth => none(),
                    _ => dot(),
                };
                if self == K::Scatter {
                    s.shape.line = Fill::None;
                }
            }
            PlotKind::Radar { filled: false, .. } => {
                s.shape.line_width = Some(2.25);
                s.marker = match self {
                    K::RadarMarkers => dot(),
                    _ => none(),
                };
            }
            PlotKind::Stock => {
                s.shape.line = Fill::None;
                s.shape.line_width = Some(1.5);
                s.marker = none();
            }
            PlotKind::Pie { .. } | PlotKind::Doughnut { .. } | PlotKind::OfPie { .. } => {
                // White gaps between the slices.
                s.shape.line = Fill::Solid(ChartColor::theme(ThemeSlot::Light1));
                s.shape.line_width = Some(1.5);
            }
            _ => {}
        }
    }

    fn axes(self, plots: &[Plot], look: &Look) -> Vec<Axis> {
        let style = || TextStyle {
            size: Some(look.text_size),
            color: Some(grey(0.65)),
            ..TextStyle::default()
        };
        let mut out: Vec<Axis> = Vec::new();
        for p in plots {
            for (i, id) in p.axes.iter().enumerate() {
                if out.iter().any(|a| a.id == *id) {
                    continue;
                }
                let kind = match i {
                    0 if self.scatter() => AxisKind::Value,
                    0 => AxisKind::Category,
                    1 => AxisKind::Value,
                    // The shares of a Pareto chart.
                    _ if id == Y2 => AxisKind::Value,
                    _ => AxisKind::Series,
                };
                let value = i == 1 || id == Y2;
                let second = id == Y2 || id == X2;
                let radar = matches!(p.kind, PlotKind::Radar { .. });
                let line = Shape {
                    fill: Fill::None,
                    ..hair_line()
                };
                out.push(Axis {
                    id: id.clone(),
                    kind,
                    // The second set shares the names below.
                    deleted: id == X2,
                    format: Some("General".into()),
                    format_linked: true,
                    major_gridlines: ((value && !second)
                        || (kind == AxisKind::Value && i == 0)
                        || (radar && i == 0))
                        .then(hair_line),
                    major_ticks: TickMark::None,
                    crosses: match id == Y2 {
                        true => Crossing::Max,
                        false => Crossing::Auto,
                    },
                    between: (kind == AxisKind::Value).then(|| {
                        !self.scatter()
                            && !matches!(p.kind, PlotKind::Area { .. } | PlotKind::Surface { .. })
                    }),
                    shape: match value && !radar {
                        true => Shape {
                            fill: Fill::None,
                            line: Fill::None,
                            line_width: None,
                            ..Shape::default()
                        },
                        false => line,
                    },
                    style: style(),
                    ..Axis::default()
                });
            }
        }
        // Columns between the marks; the areas beside them give way.
        if self == Kind::AreaColumn {
            for a in out.iter_mut().filter(|a| a.kind == AxisKind::Value) {
                a.between = Some(true);
            }
        }
        out
    }

    /// A chart of this kind from `table`. A pie takes the first column only.
    pub fn chart(self, table: &Table, look: &Look) -> Chart {
        let own = |c: &Column, i: usize| Series {
            index: i,
            name: c.name.clone(),
            categories: table.labels.as_ref().map(|l| l.data.clone()),
            values: c.data.clone(),
            ..Series::default()
        };
        let mut all: Vec<Series> = Vec::new();
        for (i, c) in table.columns.chunks(self.takes()).enumerate() {
            let mut s = own(&c[0], i);
            if self.takes() == 2 {
                s.sizes = c.get(1).map(|c| c.data.clone());
            }
            all.push(s);
        }
        if self.one_series() {
            all.truncate(1);
        }
        self.arrange(all, look)
    }

    /// A chart of this kind with these series.
    fn arrange(self, all: Vec<Series>, look: &Look) -> Chart {
        let one = all.len() == 1;
        let named = all.first().is_some_and(|s| s.name.is_some());
        let mut left = all.into_iter();
        let mut plots = Vec::new();
        for (mut p, n) in self.plots(left.len()) {
            p.series = left.by_ref().take(n).collect();
            // Boxes beside each other never overlap, and the file cannot say so.
            if let (true, PlotKind::Bar { overlap, .. }) = (p.three_d, &mut p.kind) {
                *overlap = overlap.max(0.0);
            }
            let bare = p.clone_empty();
            for s in &mut p.series {
                self.dress(s, &bare);
            }
            if !p.series.is_empty() {
                plots.push(p);
            }
        }
        if matches!(self, Kind::Stock | Kind::StockVolume)
            && let Some(close) = plots.last_mut().and_then(|p| p.series.last_mut())
        {
            // Without boxes a tick shows where a day ended.
            close.marker = Some(Marker {
                symbol: MarkerSymbol::Shape(Symbol::Dot),
                size: Some(7.0),
                shape: Shape::default(),
            });
        }
        let text = |size: f32| TextStyle {
            size: Some(size),
            bold: Some(false),
            color: Some(grey(0.65)),
            ..TextStyle::default()
        };
        let boxed = match look.framed {
            true => Shape {
                fill: Fill::Solid(ChartColor::theme(ThemeSlot::Light1)),
                ..hair_line()
            },
            false => Shape {
                fill: Fill::None,
                line: Fill::None,
                line_width: None,
                ..Shape::default()
            },
        };
        let special = plots.iter().any(|p| matches!(p.kind, PlotKind::Special(_)));
        let legend = match self {
            Kind::Waterfall | Kind::Treemap => Some(LegendPosition::Top),
            _ if special => None,
            _ => (!one || self.round()).then_some(LegendPosition::Bottom),
        };
        Chart {
            title: (!one || named || special).then(|| Title {
                style: text((look.text_size * 1.5).round()),
                ..Title::default()
            }),
            legend: legend.map(|position| Legend {
                position,
                style: TextStyle {
                    bold: None,
                    ..text(look.text_size)
                },
                ..Legend::default()
            }),
            axes: self.axes(&plots, look),
            view: plots.iter().find_map(View3d::usual),
            plots,
            shape: boxed,
            style: TextStyle {
                size: Some(look.text_size),
                ..TextStyle::default()
            },
            ..Chart::default()
        }
    }

    /// The kind of a chart, if it is one of these.
    pub fn of(c: &Chart) -> Option<Kind> {
        use Kind as K;
        let stacking = |g: Grouping| match g {
            Grouping::Standard => Beside,
            Grouping::Stacked => Stacked,
            Grouping::Percent => Percent,
        };
        let line = |p: &Plot| matches!(p.kind, PlotKind::Line { .. });
        let column = |p: &Plot| {
            matches!(
                p.kind,
                PlotKind::Bar {
                    horizontal: false,
                    ..
                }
            )
        };
        let p = match c.plots.as_slice() {
            [p] => p,
            [a, b] if column(a) && line(b) && a.axes == b.axes => return Some(K::ColumnLine),
            [a, b] if column(a) && line(b) => return Some(K::ColumnLineSecond),
            [a, b] if column(a) && b.kind == PlotKind::Stock => {
                return Some(match b.up_down {
                    Some(_) => K::StockVolumeOpen,
                    None => K::StockVolume,
                });
            }
            [a, b] if matches!(a.kind, PlotKind::Area { .. }) && column(b) => {
                return Some(K::AreaColumn);
            }
            _ => return None,
        };
        let marked = |all: bool| {
            let shows = |s: &Series| match s.marker.as_ref().map(|m| &m.symbol) {
                None => all,
                Some(MarkerSymbol::None) => false,
                Some(_) => true,
            };
            p.series.iter().any(shows)
        };
        Some(match &p.kind {
            PlotKind::Bar { .. } if p.deep => K::ColumnDeep,
            PlotKind::Bar {
                horizontal,
                grouping,
                ..
            } => match (horizontal, p.three_d) {
                (false, false) => K::Column(stacking(*grouping)),
                (false, true) => K::Column3d(stacking(*grouping)),
                (true, false) => K::Bar(stacking(*grouping)),
                (true, true) => K::Bar3d(stacking(*grouping)),
            },
            PlotKind::Line { .. } if p.three_d => K::Line3d,
            PlotKind::Line { grouping, markers } => match marked(*markers) {
                true => K::LineMarkers(stacking(*grouping)),
                false => K::Line(stacking(*grouping)),
            },
            PlotKind::Area { grouping } => match p.three_d {
                true => K::Area3d(stacking(*grouping)),
                false => K::Area(stacking(*grouping)),
            },
            PlotKind::Pie { .. } => match p.three_d {
                true => K::Pie3d,
                false => K::Pie,
            },
            PlotKind::Doughnut { .. } => K::Doughnut,
            PlotKind::OfPie { bar, .. } => match bar {
                true => K::BarOfPie,
                false => K::PieOfPie,
            },
            PlotKind::Scatter { lines, .. } => {
                let bare = |s: &Series| s.shape.line == Fill::None;
                let lines = *lines && !p.series.iter().all(bare);
                let smooth = p.series.iter().any(|s| s.smooth);
                match (lines, smooth, marked(true)) {
                    (false, ..) => K::Scatter,
                    (_, true, true) => K::ScatterSmoothMarkers,
                    (_, true, false) => K::ScatterSmooth,
                    (_, false, true) => K::ScatterLinesMarkers,
                    _ => K::ScatterLines,
                }
            }
            PlotKind::Bubble { .. } => match p.three_d {
                true => K::Bubble3d,
                false => K::Bubble,
            },
            PlotKind::Stock => match p.up_down {
                Some(_) => K::StockOpen,
                None => K::Stock,
            },
            PlotKind::Surface { wireframe } => match (p.three_d, wireframe) {
                (true, false) => K::Surface,
                (true, true) => K::SurfaceWire,
                (false, false) => K::Contour,
                (false, true) => K::ContourWire,
            },
            PlotKind::Radar { filled: true, .. } => K::RadarFilled,
            PlotKind::Radar { markers, .. } => match marked(*markers) {
                true => K::RadarMarkers,
                false => K::Radar,
            },
            PlotKind::Special(s) => match s.kind {
                SpecialKind::Histogram(_) => K::Histogram,
                SpecialKind::Pareto(_) => K::Pareto,
                SpecialKind::Boxes(_) => K::BoxWhisker,
                SpecialKind::Waterfall { .. } => K::Waterfall,
                SpecialKind::Funnel => K::Funnel,
                SpecialKind::Treemap { .. } => K::Treemap,
                SpecialKind::Sunburst => K::Sunburst,
            },
            PlotKind::Unsupported(_) => return None,
        })
    }

    /// The same data, names, colours, title and legend as another kind.
    pub fn apply(self, c: &Chart, look: &Look) -> Chart {
        let mut all: Vec<Series> = Vec::new();
        for s in c.plots.iter().flat_map(|p| &p.series) {
            let mut s = s.clone();
            // Looks of single points and labels belong to the old kind.
            s.points.clear();
            s.explosion = 0.0;
            if self.takes() == 1 {
                s.sizes = None;
            }
            if c.is_special() {
                s.labels = None;
            }
            if let Some(l) = &mut s.labels {
                l.position = None;
            }
            for l in s.point_labels.values_mut().flatten() {
                l.position = None;
            }
            all.push(s);
        }
        if self.one_series() && !self.round() {
            all.truncate(1);
        }
        let labels = c.plots.first().filter(|_| !c.is_special());
        let labels = labels.and_then(|p| p.labels.clone());
        let mut new = self.arrange(all, look);
        let other = new.is_special() || c.is_special();
        for p in &mut new.plots {
            let old = labels.clone().map(|l| Labels {
                position: None,
                percent: l.percent && self.round(),
                ..l
            });
            p.labels = old.or(p.labels.take());
        }
        let legend = match other {
            true => new.legend.take(),
            false => c.legend.clone(),
        };
        let titles: Vec<Option<Title>> = [AxisKind::Category, AxisKind::Value]
            .iter()
            .map(|k| c.axes.iter().find(|a| a.kind == *k)?.title.clone())
            .collect();
        for (a, title) in new.axes.iter_mut().zip(titles) {
            a.title = title;
        }
        // A table stands under names of categories only.
        let table = !self.round() && !self.scatter() && !other;
        let table = c.table.clone().filter(|_| table);
        Chart {
            title: c.title.clone(),
            legend,
            shape: c.shape.clone(),
            style: c.style.clone(),
            table: table.or(new.table.take()),
            blanks: c.blanks,
            date1904: c.date1904,
            ..new
        }
    }

    /// Cells to begin with, headings first, as Office gives them.
    pub fn sample(self) -> Vec<Vec<Cell>> {
        let t = |s: &str| Cell::Text(s.into());
        let rows = |head: &[&str], names: &[&str], cells: &[&[f64]]| {
            let head = head.iter().map(|h| t(h)).collect();
            let body = cells.iter().enumerate().map(|(i, r)| {
                let numbers = r.iter().map(|v| Cell::Number(*v));
                names
                    .get(i)
                    .map(|n| t(n))
                    .into_iter()
                    .chain(numbers)
                    .collect()
            });
            std::iter::once(head).chain(body).collect()
        };
        let days = ["Mon", "Tue", "Wed", "Thu", "Fri"];
        match self {
            Kind::Pie | Kind::Pie3d | Kind::PieOfPie | Kind::BarOfPie | Kind::Doughnut => rows(
                &["", "Sales"],
                &["1st Qtr", "2nd Qtr", "3rd Qtr", "4th Qtr"],
                &[&[8.2], &[3.2], &[1.4], &[1.2]],
            ),
            Kind::Bubble | Kind::Bubble3d => rows(
                &["X-Values", "Y-Values", "Size"],
                &[],
                &[&[0.7, 2.7, 10.0], &[1.8, 3.2, 4.0], &[2.6, 0.8, 8.0]],
            ),
            k if k.scatter() => rows(
                &["X-Values", "Y-Values"],
                &[],
                &[&[0.7, 2.7], &[1.8, 3.2], &[2.6, 0.8]],
            ),
            Kind::Stock => rows(
                &["", "High", "Low", "Close"],
                &days,
                &[
                    &[55.0, 11.0, 32.0],
                    &[57.0, 12.0, 35.0],
                    &[57.0, 13.0, 34.0],
                    &[58.0, 11.0, 35.0],
                    &[58.0, 25.0, 43.0],
                ],
            ),
            Kind::StockOpen => rows(
                &["", "Open", "High", "Low", "Close"],
                &days,
                &[
                    &[44.0, 55.0, 11.0, 25.0],
                    &[25.0, 57.0, 12.0, 38.0],
                    &[38.0, 57.0, 13.0, 50.0],
                    &[50.0, 58.0, 11.0, 35.0],
                    &[34.0, 58.0, 25.0, 43.0],
                ],
            ),
            Kind::StockVolume => rows(
                &["", "Volume", "High", "Low", "Close"],
                &days,
                &[
                    &[70.0, 55.0, 11.0, 32.0],
                    &[120.0, 57.0, 12.0, 35.0],
                    &[150.0, 57.0, 13.0, 34.0],
                    &[135.0, 58.0, 11.0, 35.0],
                    &[148.0, 58.0, 25.0, 43.0],
                ],
            ),
            Kind::StockVolumeOpen => rows(
                &["", "Volume", "Open", "High", "Low", "Close"],
                &days,
                &[
                    &[70.0, 44.0, 55.0, 11.0, 25.0],
                    &[120.0, 25.0, 57.0, 12.0, 38.0],
                    &[150.0, 38.0, 57.0, 13.0, 50.0],
                    &[135.0, 50.0, 58.0, 11.0, 35.0],
                    &[148.0, 34.0, 58.0, 25.0, 43.0],
                ],
            ),
            Kind::Radar | Kind::RadarMarkers | Kind::RadarFilled => rows(
                &["", "Series 1", "Series 2"],
                &days,
                &[
                    &[32.0, 12.0],
                    &[32.0, 12.0],
                    &[28.0, 12.0],
                    &[12.0, 21.0],
                    &[15.0, 28.0],
                ],
            ),
            _ => rows(
                &["", "Series 1", "Series 2", "Series 3"],
                &["Category 1", "Category 2", "Category 3", "Category 4"],
                &[
                    &[4.3, 2.4, 2.0],
                    &[2.5, 4.4, 2.0],
                    &[3.5, 1.8, 3.0],
                    &[4.5, 2.8, 5.0],
                ],
            ),
        }
    }
}

impl Plot {
    /// The same without its series.
    fn clone_empty(&self) -> Plot {
        Plot {
            kind: self.kind.clone(),
            three_d: self.three_d,
            ..Plot::default()
        }
    }
}

/// A column's letters in a sheet, from 0.
pub(crate) fn letters(mut col: usize) -> String {
    let mut out = Vec::new();
    loop {
        out.push(b'A' + (col % 26) as u8);
        match (col / 26).checked_sub(1) {
            Some(next) => col = next,
            None => break,
        }
    }
    out.iter().rev().map(|b| *b as char).collect()
}

impl Table {
    /// The table in the top left corner of the sheet `sheet`: headings in
    /// the first row, names or X values in the first column.
    pub fn from_rows(rows: &[Vec<Cell>], sheet: &str) -> Table {
        let width = rows.iter().map(Vec::len).max().unwrap_or(0);
        let last = rows.len().max(2);
        let sheet = match sheet.chars().all(|c| c.is_ascii_alphanumeric()) {
            true => sheet.to_string(),
            false => format!("'{}'", sheet.replace('\'', "''")),
        };
        let column = |i: usize| {
            let l = letters(i);
            let cell = |r: &Vec<Cell>| r.get(i).cloned().unwrap_or_default();
            let name = match rows.first().map(cell) {
                Some(Cell::Text(t)) if !t.is_empty() => t,
                Some(Cell::Number(v)) => crate::format_number(v, "General"),
                _ => String::new(),
            };
            Column {
                name: (!name.is_empty()).then(|| TextSource {
                    formula: Some(format!("{sheet}!${l}$1")),
                    text: name,
                }),
                data: Data {
                    formula: Some(format!("{sheet}!${l}$2:${l}${last}")),
                    cells: rows.iter().skip(1).map(cell).collect(),
                    levels: 1,
                    ..Data::default()
                },
            }
        };
        Table {
            labels: (width > 0).then(|| column(0)),
            columns: (1..width).map(column).collect(),
        }
    }
}
