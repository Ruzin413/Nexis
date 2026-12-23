//! Reads a DrawingML chart part (`c:chartSpace`).

use std::borrow::Cow;

use crate::color::{BaseColor, ChartColor, ColorMod, ThemeSlot};
use crate::model::*;
use crate::xml::{self, Node, number};
use crate::{Color, Error};

const MAX_SERIES: usize = 4096;
/// Points kept over all series.
const MAX_CELLS: usize = 1_500_000;

/// Reads a chart part such as `xl/charts/chart1.xml`. Fails only when the
/// part is not XML or not a chart; chart types that are not drawn become
/// [`PlotKind::Unsupported`].
pub fn read(bytes: &[u8]) -> Result<Chart, Error> {
    let xml = decode(bytes)?;
    let root = xml::parse(&xml)?;
    if root.name != "chartSpace" {
        return Err(Error::NotAChart);
    }
    Ok(read_node(&root))
}

pub(crate) fn read_node(root: &Node) -> Chart {
    if root.tag.starts_with("cx:") {
        return crate::special::read_part(root, MAX_CELLS);
    }
    let mut r = Reader {
        cells: MAX_CELLS,
        series: MAX_SERIES,
    };
    r.chart(root)
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Cow<'_, str>, Error> {
    let wide = |le: bool| {
        let units = bytes[2..].as_chunks::<2>().0.iter().map(|b| match le {
            true => u16::from_le_bytes(*b),
            false => u16::from_be_bytes(*b),
        });
        char::decode_utf16(units)
            .collect::<Result<String, _>>()
            .map_err(|_| Error::Encoding)
    };
    match bytes {
        [0xFF, 0xFE, ..] => Ok(Cow::Owned(wide(true)?)),
        [0xFE, 0xFF, ..] => Ok(Cow::Owned(wide(false)?)),
        _ => {
            let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
            let text = std::str::from_utf8(bytes).map_err(|_| Error::Encoding)?;
            Ok(Cow::Borrowed(text))
        }
    }
}

struct Reader {
    cells: usize,
    series: usize,
}

impl Reader {
    fn chart(&mut self, root: &Node) -> Chart {
        let mut out = Chart {
            date1904: root.flag("date1904").unwrap_or(false),
            shape: shape(root),
            style: text_style(root.child("txPr")),
            ..Chart::default()
        };
        let Some(chart) = root.child("chart") else {
            return out;
        };
        out.blanks = match chart.val("dispBlanksAs").as_deref() {
            Some("zero") => Blanks::Zero,
            Some("span") => Blanks::Span,
            _ => Blanks::Gap,
        };
        if let Some(area) = chart.child("plotArea") {
            out.plot_layout = layout(area);
            out.plot_shape = shape(area);
            self.plot_area(area, &mut out);
            out.table = area.child("dTable").map(data_table);
        }
        out.view = chart.child("view3D").map(|v| {
            let turn = |name, usual| v.num(name).unwrap_or(usual).clamp(-360.0, 360.0) as f32;
            View3d {
                tilt: turn("rotX", 0.0),
                turn: turn("rotY", 0.0),
                right_angles: v.flag("rAngAx").unwrap_or(true),
            }
        });
        out.title = chart.child("title").map(title);
        let removed = chart.flag("autoTitleDeleted").unwrap_or(false);
        let mut series = out.plots.iter().flat_map(|p| &p.series);
        if out.title.is_none()
            && !removed
            && let (Some(only), None) = (series.next(), series.next())
            && only.name.is_some()
        {
            // Office titles a chart of one named series by itself.
            out.title = Some(Title::default());
        }
        out.legend = chart.child("legend").map(legend);
        out
    }

    fn plot_area(&mut self, area: &Node, out: &mut Chart) {
        for n in &area.children {
            match n.name {
                "catAx" | "dateAx" | "valAx" | "serAx" => {
                    if out.axes.len() < 16 {
                        out.axes.push(axis(n));
                    }
                }
                // The newer chart parts (waterfall, treemap and so on).
                "plotAreaRegion" => {
                    for s in n.all("series").take(64) {
                        let name = s.attr("layoutId").unwrap_or_else(|| "chartex".into());
                        out.plots.push(Plot {
                            kind: PlotKind::Unsupported(name),
                            ..Plot::default()
                        });
                    }
                }
                name if name.ends_with("Chart") && out.plots.len() < 64 => {
                    let plot = self.plot(n);
                    out.plots.push(plot);
                }
                _ => {}
            }
        }
        // A 3-D plot without a depth axis names a third one, "0", anyway.
        let known = |id: &String| out.axes.iter().any(|a| a.id == *id);
        for p in &mut out.plots {
            p.axes.retain(known);
        }
    }

    fn plot(&mut self, n: &Node) -> Plot {
        let grouping = match n.val("grouping").as_deref() {
            Some("stacked") => Grouping::Stacked,
            Some("percentStacked") => Grouping::Percent,
            _ => Grouping::Standard,
        };
        let num = |name, default: f64, min: f64, max: f64| {
            n.num(name).unwrap_or(default).clamp(min, max) as f32
        };
        let start = num("firstSliceAng", 0.0, 0.0, 360.0);
        let kind = match n.name {
            "barChart" | "bar3DChart" => PlotKind::Bar {
                horizontal: n.val("barDir").as_deref() == Some("bar"),
                grouping,
                gap: num("gapWidth", 150.0, 0.0, 500.0),
                overlap: num(
                    "overlap",
                    // 3-D bars have no overlap setting; stacks line up.
                    if n.name == "bar3DChart" && grouping != Grouping::Standard {
                        100.0
                    } else {
                        0.0
                    },
                    -100.0,
                    100.0,
                ),
            },
            "lineChart" | "line3DChart" => PlotKind::Line {
                grouping,
                markers: n.flag("marker").unwrap_or(false),
            },
            "areaChart" | "area3DChart" => PlotKind::Area { grouping },
            "pieChart" | "pie3DChart" => PlotKind::Pie { start },
            "doughnutChart" => PlotKind::Doughnut {
                start,
                hole: num("holeSize", 10.0, 1.0, 90.0) / 100.0,
            },
            "scatterChart" => {
                let style = n.val("scatterStyle").unwrap_or_default();
                PlotKind::Scatter {
                    lines: !matches!(style.as_str(), "none" | "marker"),
                    smooth: style.starts_with("smooth"),
                }
            }
            "bubbleChart" => PlotKind::Bubble {
                scale: num("bubbleScale", 100.0, 0.0, 300.0) / 100.0,
                by_width: n.val("sizeRepresents").as_deref() == Some("w"),
            },
            "radarChart" => {
                let style = n.val("radarStyle").unwrap_or_default();
                PlotKind::Radar {
                    markers: style == "marker",
                    filled: style == "filled",
                }
            }
            "stockChart" => PlotKind::Stock,
            "surfaceChart" | "surface3DChart" => PlotKind::Surface {
                wireframe: n.flag("wireframe").unwrap_or(false),
            },
            "ofPieChart" => PlotKind::OfPie {
                bar: n.val("ofPieType").as_deref() == Some("bar"),
                gap: num("gapWidth", 150.0, 0.0, 500.0),
                second: num("secondPieSize", 75.0, 5.0, 200.0) / 100.0,
                split: split(n),
            },
            other => PlotKind::Unsupported(other.chars().take(64).collect()),
        };
        let round = matches!(
            kind,
            PlotKind::Pie { .. } | PlotKind::Doughnut { .. } | PlotKind::OfPie { .. }
        );
        let mut series: Vec<(f64, Series)> = Vec::new();
        for s in n.all("ser") {
            if self.series == 0 {
                break;
            }
            self.series -= 1;
            let order = s.num("order").unwrap_or(series.len() as f64);
            let read = self.read_series(s, series.len());
            series.push((order, read));
        }
        series.sort_by(|a, b| a.0.total_cmp(&b.0));
        Plot {
            kind,
            three_d: n.name.contains("3D") || n.flag("bubble3D").unwrap_or(false),
            deep: n.name == "bar3DChart" && n.val("grouping").as_deref() == Some("standard"),
            high_low: n.child("hiLowLines").map(shape),
            drop_lines: n.child("dropLines").map(shape),
            up_down: n.child("upDownBars").map(|b| UpDown {
                gap: b.num("gapWidth").unwrap_or(150.0).clamp(0.0, 500.0) as f32,
                up: b.child("upBars").map(shape).unwrap_or_default(),
                down: b.child("downBars").map(shape).unwrap_or_default(),
            }),
            vary_colors: n.flag("varyColors").unwrap_or(round),
            series: series.into_iter().map(|(_, s)| s).collect(),
            labels: n.child("dLbls").and_then(labels),
            axes: n
                .all("axId")
                .take(3)
                .filter_map(|a| a.attr("val"))
                .collect(),
        }
    }

    fn read_series(&mut self, n: &Node, at: usize) -> Series {
        let mut out = Series {
            index: n.num("idx").map_or(at, |v| v.clamp(0.0, 1e6) as usize),
            name: n.child("tx").and_then(text_source),
            categories: n
                .child("cat")
                .or_else(|| n.child("xVal"))
                .map(|d| self.data(d)),
            values: n
                .child("val")
                .or_else(|| n.child("yVal"))
                .map(|d| self.data(d))
                .unwrap_or_default(),
            sizes: n.child("bubbleSize").map(|d| self.data(d)),
            trends: n.all("trendline").take(16).filter_map(trend).collect(),
            errors: n
                .all("errBars")
                .take(2)
                .filter_map(|e| self.error_bars(e))
                .collect(),
            shape: shape(n),
            invert_negative: n.flag("invertIfNegative").unwrap_or(false),
            smooth: n.flag("smooth").unwrap_or(false),
            marker: n.child("marker").map(marker),
            explosion: explosion(n).unwrap_or(0.0),
            // Deleted labels also turn off the chart type's own.
            labels: n.child("dLbls").map(|l| labels(l).unwrap_or_default()),
            ..Series::default()
        };
        for p in n.all("dPt") {
            let Some(i) = index(p.val("idx")) else {
                continue;
            };
            out.points.insert(
                i,
                PointStyle {
                    shape: shape(p),
                    marker: p.child("marker").map(marker),
                    explosion: explosion(p),
                },
            );
        }
        for l in n.child("dLbls").iter().flat_map(|l| l.all("dLbl")) {
            if let Some(i) = index(l.val("idx")) {
                out.point_labels.insert(i, labels(l));
            }
        }
        out
    }

    fn error_bars(&mut self, n: &Node) -> Option<ErrorBars> {
        let side = n.val("errBarType").unwrap_or_default();
        let val = n.num("val").unwrap_or(0.0);
        let size = match n.val("errValType")?.as_str() {
            "fixedVal" => ErrorSize::Fixed(val),
            "percentage" => ErrorSize::Percent(val),
            "stdDev" => ErrorSize::Deviation(val),
            "stdErr" => ErrorSize::StandardError,
            "cust" => ErrorSize::Custom {
                plus: n.child("plus").map(|d| self.data(d)).unwrap_or_default(),
                minus: n.child("minus").map(|d| self.data(d)).unwrap_or_default(),
            },
            _ => return None,
        };
        Some(ErrorBars {
            across: n.val("errDir").as_deref() == Some("x"),
            plus: side != "minus",
            minus: side != "plus",
            caps: !n.flag("noEndCap").unwrap_or(false),
            size,
            shape: shape(n),
        })
    }

    /// `c:cat`, `c:val`, `c:xVal` or `c:yVal`.
    fn data(&mut self, n: &Node) -> Data {
        let mut out = Data {
            levels: 1,
            ..Data::default()
        };
        let Some(source) = n.children.iter().find(|c| {
            matches!(
                c.name,
                "numRef" | "strRef" | "multiLvlStrRef" | "numLit" | "strLit"
            )
        }) else {
            return out;
        };
        out.formula = formula(source);
        let numeric = source.name.starts_with("num");
        let cache = ["numCache", "strCache", "multiLvlStrCache"]
            .iter()
            .find_map(|c| source.child(c))
            .unwrap_or(source);
        out.format = cache.child("formatCode").map(|f| f.text.clone());
        out.levels = cache.all("lvl").count().clamp(1, 16);
        // The first level is the one next to the axis.
        let points = cache.child("lvl").unwrap_or(cache);
        let last = points
            .all("pt")
            .filter_map(|p| index(p.attr("idx")))
            .max()
            .map_or(0, |i| i + 1);
        // A long count with few points is a whole column: only the points
        // count.
        let stated = index(cache.val("ptCount")).filter(|n| *n <= 4096);
        let len = last.max(stated.unwrap_or(0)).min(self.cells);
        self.cells -= len;
        out.cells = vec![Cell::Empty; len];
        for p in points.all("pt") {
            let (Some(i), Some(v)) = (index(p.attr("idx")), p.child("v")) else {
                continue;
            };
            if let Some(cell) = out.cells.get_mut(i) {
                *cell = match numeric {
                    true => number(&v.text).map_or(Cell::Empty, Cell::Number),
                    false => Cell::Text(v.text.clone()),
                };
            }
        }
        out
    }
}

fn index(v: Option<String>) -> Option<usize> {
    let i: usize = v?.trim().parse().ok()?;
    (i <= MAX_POINTS).then_some(i)
}

pub(crate) fn formula(source: &Node) -> Option<String> {
    let f = source.child("f")?.text.trim();
    let f = f.strip_prefix('=').unwrap_or(f);
    (!f.is_empty()).then(|| f.to_string())
}

fn split(n: &Node) -> Split {
    let at = n.num("splitPos").unwrap_or(0.0);
    match n.val("splitType").as_deref() {
        Some("pos") => Split::Last(at.clamp(0.0, 1e6) as usize),
        Some("val") => Split::Below(at),
        Some("percent") => Split::Share(at / 100.0),
        Some("cust") => {
            let points = n.child("custSplit").into_iter();
            let points = points.flat_map(|c| c.all("secondPiePt"));
            Split::Points(points.filter_map(|p| index(p.attr("val"))).collect())
        }
        _ => Split::Auto,
    }
}

fn trend(n: &Node) -> Option<Trend> {
    let small = |name| n.num(name).unwrap_or(2.0).clamp(2.0, 255.0) as u8;
    let on = |name| n.flag(name).unwrap_or(false);
    Some(Trend {
        kind: match n.val("trendlineType")?.as_str() {
            "exp" => TrendKind::Exponential,
            "log" => TrendKind::Logarithmic,
            "power" => TrendKind::Power,
            "poly" => TrendKind::Polynomial(small("order").min(6)),
            "movingAvg" => TrendKind::MovingAverage(small("period")),
            _ => TrendKind::Linear,
        },
        forward: n.num("forward").unwrap_or(0.0).max(0.0),
        backward: n.num("backward").unwrap_or(0.0).max(0.0),
        intercept: n.num("intercept"),
        show_equation: on("dispEq"),
        show_fit: on("dispRSqr"),
        name: n.child("name").map(|t| t.text.clone()),
        shape: shape(n),
    })
}

fn data_table(n: &Node) -> DataTable {
    let on = |name| n.flag(name).unwrap_or(false);
    DataTable {
        across: on("showHorzBorder"),
        down: on("showVertBorder"),
        outline: on("showOutline"),
        keys: on("showKeys"),
        style: text_style(n.child("txPr")),
    }
}

fn explosion(n: &Node) -> Option<f32> {
    n.num("explosion").map(|v| v.clamp(0.0, 400.0) as f32)
}

/// `c:tx`: rich text, a reference to a cell, or a plain value.
fn text_source(n: &Node) -> Option<TextSource> {
    if let Some(rich) = n.child("rich") {
        return Some(TextSource {
            formula: None,
            text: rich_text(rich),
        });
    }
    if let Some(r) = n.child("strRef") {
        let words: Vec<&str> = r
            .child("strCache")
            .iter()
            .flat_map(|c| c.all("pt"))
            .filter_map(|p| Some(p.child("v")?.text.as_str()))
            .take(256)
            .collect();
        return Some(TextSource {
            formula: formula(r),
            text: words.join(" "),
        });
    }
    n.child("v").map(|v| TextSource {
        formula: None,
        text: v.text.clone(),
    })
}

pub(crate) fn rich_text(n: &Node) -> String {
    let paragraphs: Vec<String> = n
        .all("p")
        .map(|p| {
            let mut out = String::new();
            for r in &p.children {
                match r.name {
                    "br" => out.push('\n'),
                    _ => out.push_str(r.child("t").map_or("", |t| &t.text)),
                }
            }
            out
        })
        .collect();
    paragraphs.join("\n")
}

/// From `c:txPr`, or the `c:rich` of a title.
pub(crate) fn text_style(n: Option<&Node>) -> TextStyle {
    let Some(n) = n else {
        return TextStyle::default();
    };
    let paragraph = n.child("p");
    let default = paragraph.and_then(|p| p.path(&["pPr", "defRPr"]));
    let run = paragraph
        .and_then(|p| p.child("r"))
        .and_then(|r| r.child("rPr"));
    let nodes = || [run, default].into_iter().flatten();
    let attr = |name: &str| nodes().find_map(|p| p.attr(name));
    let flag = |name: &str| attr(name).map(|v| matches!(v.as_str(), "1" | "true"));
    let angle = n
        .child("bodyPr")
        .and_then(|b| number(&b.attr("rot")?))
        .map(|v| v / 60000.0)
        // Office writes -1000 degrees for "choose for me".
        .filter(|v| v.abs() <= 90.0);
    TextStyle {
        size: attr("sz")
            .and_then(|v| number(&v))
            .map(|v| (v / 100.0).clamp(1.0, 400.0) as f32),
        bold: flag("b"),
        italic: flag("i"),
        color: nodes().find_map(|p| match fill(p) {
            Fill::Solid(c) => Some(c),
            _ => None,
        }),
        font: nodes()
            .find_map(|p| p.child("latin")?.attr("typeface"))
            .filter(|f| !f.starts_with('+')),
        angle: angle.map(|v| v as f32),
    }
}

fn title(n: &Node) -> Title {
    let rich = n.path(&["tx", "rich"]).or_else(|| n.child("txPr"));
    Title {
        text: n
            .child("tx")
            .and_then(text_source)
            .filter(|t| t.formula.is_some() || !t.text.is_empty()),
        style: text_style(rich),
        overlay: n.flag("overlay").unwrap_or(false),
        layout: layout(n),
    }
}

fn legend(n: &Node) -> Legend {
    Legend {
        position: match n.val("legendPos").as_deref() {
            Some("l") => LegendPosition::Left,
            Some("t") => LegendPosition::Top,
            Some("b") => LegendPosition::Bottom,
            Some("tr") => LegendPosition::TopRight,
            _ => LegendPosition::Right,
        },
        overlay: n.flag("overlay").unwrap_or(false),
        style: text_style(n.child("txPr")),
        layout: layout(n),
        hidden: n
            .all("legendEntry")
            .filter(|e| e.flag("delete") == Some(true))
            .filter_map(|e| index(e.val("idx")))
            .collect(),
    }
}

fn layout(n: &Node) -> ManualLayout {
    let Some(m) = n.path(&["layout", "manualLayout"]) else {
        return ManualLayout::default();
    };
    let get = |name: &str, mode: &str| {
        // Without "edge" the numbers are offsets from the automatic place.
        let edge = mode.is_empty() || m.val(mode).as_deref() == Some("edge");
        let v = m.num(name).filter(|v| edge && (0.0..=1.0).contains(v))?;
        Some(v as f32)
    };
    ManualLayout {
        x: get("x", "xMode"),
        y: get("y", "yMode"),
        w: get("w", ""),
        h: get("h", ""),
        inner: m.val("layoutTarget").as_deref() == Some("inner"),
    }
}

fn axis(n: &Node) -> Axis {
    let scaling = n.child("scaling");
    let limit = |name| scaling.and_then(|s: &Node| s.num(name));
    let tick = match n.val("majorTickMark").as_deref() {
        Some("none") => TickMark::None,
        Some("in") => TickMark::Inside,
        Some("cross") => TickMark::Cross,
        _ => TickMark::Outside,
    };
    let format = n.child("numFmt");
    Axis {
        id: n.val("axId").unwrap_or_default(),
        kind: match n.name {
            "valAx" => AxisKind::Value,
            "dateAx" => AxisKind::Date,
            "serAx" => AxisKind::Series,
            _ => AxisKind::Category,
        },
        deleted: n.flag("delete").unwrap_or(false),
        title: n.child("title").map(title),
        min: limit("min"),
        max: limit("max"),
        major_unit: n.num("majorUnit").filter(|v| *v > 0.0),
        minor_unit: n.num("minorUnit").filter(|v| *v > 0.0),
        log_base: limit("logBase").filter(|v| (2.0..=1000.0).contains(v)),
        reversed: scaling.and_then(|s| s.val("orientation")).as_deref() == Some("maxMin"),
        format: format.and_then(|f| f.attr("formatCode")),
        format_linked: format
            .and_then(|f| f.attr("sourceLinked"))
            .is_none_or(|v| matches!(v.as_str(), "1" | "true")),
        major_gridlines: n.child("majorGridlines").map(shape),
        minor_gridlines: n.child("minorGridlines").map(shape),
        major_ticks: tick,
        labels: match n.val("tickLblPos").as_deref() {
            Some("low") => TickLabels::Low,
            Some("high") => TickLabels::High,
            Some("none") => TickLabels::None,
            _ => TickLabels::NextToAxis,
        },
        crosses: match (n.num("crossesAt"), n.val("crosses").as_deref()) {
            (Some(v), _) => Crossing::At(v),
            (_, Some("min")) => Crossing::Min,
            (_, Some("max")) => Crossing::Max,
            _ => Crossing::Auto,
        },
        between: n.val("crossBetween").map(|v| v != "midCat"),
        label_skip: index(n.val("tickLblSkip")).filter(|v| *v > 0),
        shape: shape(n),
        style: text_style(n.child("txPr")),
    }
}

fn marker(n: &Node) -> Marker {
    let symbol = match n.val("symbol").as_deref() {
        Some("none") => MarkerSymbol::None,
        Some("circle") => MarkerSymbol::Shape(Symbol::Circle),
        Some("square") => MarkerSymbol::Shape(Symbol::Square),
        Some("diamond") => MarkerSymbol::Shape(Symbol::Diamond),
        Some("triangle") => MarkerSymbol::Shape(Symbol::Triangle),
        Some("x") => MarkerSymbol::Shape(Symbol::X),
        Some("star") => MarkerSymbol::Shape(Symbol::Star),
        Some("plus") => MarkerSymbol::Shape(Symbol::Plus),
        Some("dot") => MarkerSymbol::Shape(Symbol::Dot),
        Some("dash") => MarkerSymbol::Shape(Symbol::Dash),
        _ => MarkerSymbol::Auto,
    };
    Marker {
        symbol,
        size: n.num("size").map(|v| v.clamp(2.0, 72.0) as f32),
        shape: shape(n),
    }
}

/// `c:dLbls` or `c:dLbl`; None when it says there are no labels.
fn labels(n: &Node) -> Option<Labels> {
    if n.flag("delete") == Some(true) {
        return None;
    }
    let on = |name| n.flag(name).unwrap_or(false);
    Some(Labels {
        value: on("showVal"),
        category: on("showCatName"),
        series: on("showSerName"),
        percent: on("showPercent"),
        size: on("showBubbleSize"),
        separator: n.child("separator").map(|s| s.text.clone()),
        position: match n.val("dLblPos").as_deref() {
            Some("bestFit") => Some(LabelPosition::BestFit),
            Some("ctr") => Some(LabelPosition::Center),
            Some("inEnd") => Some(LabelPosition::InsideEnd),
            Some("inBase") => Some(LabelPosition::InsideBase),
            Some("outEnd") => Some(LabelPosition::OutsideEnd),
            Some("l") => Some(LabelPosition::Left),
            Some("r") => Some(LabelPosition::Right),
            Some("t") => Some(LabelPosition::Above),
            Some("b") => Some(LabelPosition::Below),
            _ => None,
        },
        format: n
            .child("numFmt")
            .filter(|f| !matches!(f.attr("sourceLinked").as_deref(), Some("1" | "true")))
            .and_then(|f| f.attr("formatCode")),
        style: text_style(n.child("txPr")),
        text: n
            .path(&["tx", "rich"])
            .map(rich_text)
            .filter(|t| !t.is_empty()),
    })
}

/// The `c:spPr` of `n`.
pub(crate) fn shape(n: &Node) -> Shape {
    let Some(p) = n.child("spPr") else {
        return Shape::default();
    };
    let line = p.child("ln");
    Shape {
        fill: fill(p),
        line: line.map(fill).unwrap_or_default(),
        line_width: line
            .and_then(|l| number(&l.attr("w")?))
            .map(|w| (w / 12700.0).clamp(0.0, 1584.0) as f32),
        dash: match line.and_then(|l| l.val("prstDash")).as_deref() {
            Some("sysDot") => Dash::RoundDot,
            Some("dot" | "sysDash") => Dash::SquareDot,
            Some("dash") => Dash::Dash,
            Some("dashDot" | "sysDashDot") => Dash::DashDot,
            Some("lgDash") => Dash::LongDash,
            Some("lgDashDot") => Dash::LongDashDot,
            Some("lgDashDotDot" | "sysDashDotDot") => Dash::LongDashDotDot,
            _ => Dash::Solid,
        },
    }
}

fn fill(n: &Node) -> Fill {
    for c in &n.children {
        let color = match c.name {
            "noFill" => return Fill::None,
            "solidFill" => color(c),
            // Drawn as one colour.
            "gradFill" => c.path(&["gsLst", "gs"]).and_then(color),
            "pattFill" => c.child("fgClr").and_then(color),
            _ => continue,
        };
        return color.map_or(Fill::Auto, Fill::Solid);
    }
    Fill::Auto
}

fn color(n: &Node) -> Option<ChartColor> {
    let c = n.children.iter().find(|c| c.name.ends_with("Clr"))?;
    let val = c.attr("val").unwrap_or_default();
    let hex = |s: &str| match s.len() {
        6 => u32::from_str_radix(s, 16)
            .ok()
            .map(|v| BaseColor::Fixed(Color(v << 8 | 0xFF))),
        _ => None,
    };
    let base = match c.name {
        "srgbClr" => hex(&val)?,
        "sysClr" => hex(&c.attr("lastClr").unwrap_or_default()).unwrap_or(BaseColor::Theme(
            if val == "window" {
                ThemeSlot::Light1
            } else {
                ThemeSlot::Dark1
            },
        )),
        "schemeClr" => BaseColor::Theme(match val.as_str() {
            "tx1" | "dk1" => ThemeSlot::Dark1,
            "bg1" | "lt1" => ThemeSlot::Light1,
            "tx2" | "dk2" => ThemeSlot::Dark2,
            "bg2" | "lt2" => ThemeSlot::Light2,
            "hlink" => ThemeSlot::Link,
            "folHlink" => ThemeSlot::FollowedLink,
            other => match other.strip_prefix("accent")?.parse::<u8>().ok()? {
                i @ 1..=6 => ThemeSlot::Accent(i - 1),
                _ => return None,
            },
        }),
        "prstClr" => BaseColor::Fixed(Color(match val.as_str() {
            "black" => 0x000000FF,
            "white" => 0xFFFFFFFF,
            "red" => 0xFF0000FF,
            "green" => 0x008000FF,
            "blue" => 0x0000FFFF,
            "yellow" => 0xFFFF00FF,
            "orange" => 0xFFA500FF,
            "purple" => 0x800080FF,
            "gray" | "grey" => 0x808080FF,
            _ => return None,
        })),
        _ => return None,
    };
    let mods = c
        .children
        .iter()
        .take(16)
        .filter_map(|m| {
            let v = number(m.attr("val")?.trim_end_matches('%'))?;
            let v = (v / 100_000.0).clamp(-10.0, 10.0) as f32;
            Some(match m.name {
                "lumMod" => ColorMod::LumMod(v),
                "lumOff" => ColorMod::LumOff(v),
                "satMod" => ColorMod::SatMod(v),
                "tint" => ColorMod::Tint(v),
                "shade" => ColorMod::Shade(v),
                "alpha" => ColorMod::Alpha(v),
                _ => return None,
            })
        })
        .collect();
    Some(ChartColor { base, mods })
}
