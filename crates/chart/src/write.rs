//! Writes a chart part.
//!
//! [`write`] makes a new part. [`update`] changes one: an element is written
//! anew only where the chart differs from what the part says, and everything
//! else, also what this crate does not know, keeps its text. For that every
//! element goes through [`rebuild`] with the children the file format allows
//! in it, in their order.

use std::fmt::Write;

use crate::Error;
use crate::color::{BaseColor, ChartColor, ColorMod, ThemeSlot};
use crate::model::*;
use crate::read::{decode, read_node};
use crate::xml::{self, Node};

pub(crate) const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
const ROOT: &str = "c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"";

/// A chart part, such as `ppt/charts/chart1.xml`.
pub fn write(chart: &Chart) -> String {
    if chart.is_special() {
        return crate::special::write_part(chart);
    }
    format!("{HEAD}{}", chart_space(None, chart))
}

/// The part `old` changed to show `chart`, keeping what is the same.
pub fn update(old: &[u8], chart: &Chart) -> Result<String, Error> {
    let xml = decode(old)?;
    let root = xml::parse(&xml)?;
    if root.name != "chartSpace" {
        return Err(Error::NotAChart);
    }
    // What is written names its elements `c:` and `a:`.
    let names = ["xmlns:c", "xmlns:a"];
    if chart.is_special()
        || !root.tag.starts_with("c:")
        || names.iter().any(|n| !root.tag.contains(n))
    {
        return Ok(write(chart));
    }
    let before = read_node(&root);
    Ok(format!(
        "{HEAD}{}",
        chart_space(Some((&root, &before)), chart)
    ))
}

/// An element of the old part and what it says.
type Old<'a, T> = Option<(&'a Node<'a>, &'a T)>;

enum Part {
    /// As the old part has it, or nothing.
    Keep,
    /// This text; empty for no such element.
    Is(String),
}
use Part::{Is, Keep};

/// `Keep` when the old part says the same.
fn part<T>(old: Old<T>, same: impl Fn(&T) -> bool, new: impl FnOnce() -> String) -> Part {
    match old {
        Some((_, o)) if same(o) => Keep,
        _ => Is(new()),
    }
}

/// Writes the element `tag` with the children `order` names.
fn rebuild(
    tag: &str,
    old: Option<&Node>,
    order: &[&str],
    mut child: impl FnMut(&str) -> Part,
) -> String {
    let mut out = format!("<{}>", old.map_or(tag, |n| n.tag));
    for name in order {
        match child(name) {
            Is(text) => out.push_str(&text),
            Keep => {
                for c in old.iter().flat_map(|n| n.all(name)) {
                    out.push_str(c.raw);
                }
            }
        }
    }
    let name = old.map_or(tag, |n| n.tag);
    let name = name.split(char::is_whitespace).next().unwrap_or(name);
    let _ = write!(out, "</{name}>");
    out
}

pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => {
                let _ = write!(out, "&#{};", c as u32);
            }
            // Not allowed in XML at all.
            '\0'..='\x1F' | '\u{FFFE}' | '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

pub(crate) fn num(v: f64) -> String {
    if v != 0.0 && !(1e-5..1e15).contains(&v.abs()) {
        format!("{v:E}")
    } else {
        v.to_string()
    }
}

fn val(name: &str, v: impl std::fmt::Display) -> String {
    format!("<c:{name} val=\"{v}\"/>")
}

fn on(name: &str, v: bool) -> String {
    val(name, u8::from(v))
}

fn chart_space(old: Old<Chart>, c: &Chart) -> String {
    const ORDER: [&str; 14] = [
        "date1904",
        "lang",
        "roundedCorners",
        "AlternateContent",
        "style",
        "clrMapOvr",
        "pivotSource",
        "protection",
        "chart",
        "spPr",
        "txPr",
        "externalData",
        "printSettings",
        "userShapes",
    ];
    let node = old.map(|o| o.0);
    let mut out = rebuild(ROOT, node, &ORDER, |name| match name {
        "date1904" => part(old, |o| o.date1904 == c.date1904, || on(name, c.date1904)),
        "roundedCorners" if old.is_none() => Is(on(name, false)),
        "chart" => {
            let old = old.and_then(|(n, o)| Some((n.child("chart")?, o)));
            Is(chart_element(old, c))
        }
        "spPr" => shape_part(old, |o| &o.shape, &c.shape),
        "txPr" => part(old, |o| o.style == c.style, || text_props(&c.style)),
        _ => Keep,
    });
    if let Some(ext) = node.and_then(|n| n.child("extLst"))
        && let Some(end) = out.rfind("</")
    {
        out.insert_str(end, ext.raw);
    }
    out
}

fn chart_element(old: Old<Chart>, c: &Chart) -> String {
    const ORDER: [&str; 13] = [
        "title",
        "autoTitleDeleted",
        "pivotFmts",
        "view3D",
        "floor",
        "sideWall",
        "backWall",
        "plotArea",
        "legend",
        "plotVisOnly",
        "dispBlanksAs",
        "showDLblsOverMax",
        "extLst",
    ];
    rebuild("c:chart", old.map(|o| o.0), &ORDER, |name| match name {
        // A chart of one named series has a title without saying so.
        "title" => part(
            old,
            |o| o.title == c.title,
            || c.title.as_ref().map_or(String::new(), title),
        ),
        "autoTitleDeleted" => part(
            old,
            |o| o.title.is_some() == c.title.is_some(),
            || on(name, c.title.is_none()),
        ),
        "view3D" => part(old, |o| view_3d(o) == view_3d(c), || view_3d(c)),
        "floor" | "sideWall" | "backWall" if view_3d(c).is_empty() => Is(String::new()),
        "plotArea" => {
            let old = old.and_then(|(n, o)| Some((n.child("plotArea")?, o)));
            Is(plot_area(old, c))
        }
        "legend" => part(
            old,
            |o| o.legend == c.legend,
            || {
                let node = old.and_then(|(n, o)| Some((n.child("legend")?, o.legend.as_ref()?)));
                c.legend.as_ref().map_or(String::new(), |l| legend(node, l))
            },
        ),
        "plotVisOnly" if old.is_none() => Is(on(name, true)),
        "dispBlanksAs" => part(
            old,
            |o| o.blanks == c.blanks,
            || {
                let how = match c.blanks {
                    Blanks::Gap => "gap",
                    Blanks::Zero => "zero",
                    Blanks::Span => "span",
                };
                val(name, how)
            },
        ),
        _ => Keep,
    })
}

/// How a 3-D chart is looked at; empty for a flat one.
fn view_3d(c: &Chart) -> String {
    let Some(usual) = c.plots.iter().find_map(View3d::usual) else {
        return String::new();
    };
    let v = c.view.unwrap_or(usual);
    format!(
        "<c:view3D>{}{}{}</c:view3D>",
        val("rotX", v.tilt.round()),
        val("rotY", v.turn.round()),
        on("rAngAx", v.right_angles)
    )
}

fn plot_area(old: Old<Chart>, c: &Chart) -> String {
    let node = old.map(|o| o.0);
    let mut out = format!("<{}>", node.map_or("c:plotArea", |n| n.tag));
    let mut add = |name: &str, p: Part| match p {
        Is(text) => out.push_str(&text),
        Keep => {
            for n in node.iter().flat_map(|n| n.all(name)) {
                out.push_str(n.raw);
            }
        }
    };
    add(
        "layout",
        part(
            old,
            |o| o.plot_layout == c.plot_layout,
            || layout(&c.plot_layout),
        ),
    );
    let mut plots = node
        .into_iter()
        .flat_map(|n| n.children.iter().filter(|n| n.name.ends_with("Chart")));
    let mut first = 0;
    for (i, p) in c.plots.iter().enumerate() {
        let was = plots
            .next()
            .zip(old.and_then(|(_, o)| o.plots.get(i)))
            .filter(|(n, _)| n.name == plot_name(p));
        let text = match was {
            Some((n, o)) if o == p => n.raw.to_string(),
            _ => plot(was, p, first),
        };
        add("", Is(text));
        first += p.series.len();
    }
    for a in &c.axes {
        let was = old.and_then(|(n, o)| {
            let was = o.axes.iter().find(|b| b.id == a.id && b.kind == a.kind)?;
            let id = |n: &&Node| n.name.ends_with("Ax") && n.val("axId").as_ref() == Some(&a.id);
            Some((n.children.iter().find(id)?, was))
        });
        let text = match was {
            Some((n, o)) if o == a => n.raw.to_string(),
            _ => axis(was, a, c),
        };
        add("", Is(text));
    }
    add(
        "dTable",
        part(
            old,
            |o| o.table == c.table,
            || c.table.as_ref().map_or(String::new(), data_table),
        ),
    );
    add("spPr", shape_part(old, |o| &o.plot_shape, &c.plot_shape));
    add("extLst", Keep);
    out.push_str("</");
    let name = node.map_or("c:plotArea", |n| n.tag);
    out.push_str(name.split(char::is_whitespace).next().unwrap_or(name));
    out.push('>');
    out
}

fn plot_name(p: &Plot) -> &str {
    match (&p.kind, p.three_d) {
        (PlotKind::Bar { .. }, false) => "barChart",
        (PlotKind::Bar { .. }, true) => "bar3DChart",
        (PlotKind::Line { .. }, false) => "lineChart",
        (PlotKind::Line { .. }, true) => "line3DChart",
        (PlotKind::Area { .. }, false) => "areaChart",
        (PlotKind::Area { .. }, true) => "area3DChart",
        (PlotKind::Pie { .. }, false) => "pieChart",
        (PlotKind::Pie { .. }, true) => "pie3DChart",
        (PlotKind::Surface { .. }, false) => "surfaceChart",
        (PlotKind::Surface { .. }, true) => "surface3DChart",
        (PlotKind::Doughnut { .. }, _) => "doughnutChart",
        (PlotKind::OfPie { .. }, _) => "ofPieChart",
        (PlotKind::Scatter { .. }, _) => "scatterChart",
        (PlotKind::Bubble { .. }, _) => "bubbleChart",
        (PlotKind::Radar { .. }, _) => "radarChart",
        (PlotKind::Stock, _) => "stockChart",
        (PlotKind::Unsupported(name), _) => name,
        // These have a part of another format.
        (PlotKind::Special(_), _) => "barChart",
    }
}

/// A chart type with its series; `first` is the first one's place in the
/// whole chart.
fn plot(old: Old<Plot>, p: &Plot, first: usize) -> String {
    const ORDER: [&str; 32] = [
        "barDir",
        "ofPieType",
        "grouping",
        "scatterStyle",
        "radarStyle",
        "wireframe",
        "varyColors",
        "ser",
        "dLbls",
        "bubble3D",
        "bubbleScale",
        "showNegBubbles",
        "sizeRepresents",
        "dropLines",
        "hiLowLines",
        "upDownBars",
        "gapWidth",
        "splitType",
        "splitPos",
        "custSplit",
        "secondPieSize",
        "overlap",
        "serLines",
        "gapDepth",
        "shape",
        "marker",
        "smooth",
        "bandFmts",
        "firstSliceAng",
        "holeSize",
        "axId",
        "extLst",
    ];
    if let PlotKind::Unsupported(_) = p.kind {
        return old.map_or(String::new(), |o| o.0.raw.to_string());
    }
    let node = old.map(|o| o.0);
    // What the kind itself says.
    let kind = |text: String| part(old, |o| o.kind == p.kind && o.deep == p.deep, || text);
    let tag = format!("c:{}", plot_name(p));
    let group = |g: &Grouping| match g {
        Grouping::Stacked => "stacked",
        Grouping::Percent => "percentStacked",
        Grouping::Standard if matches!(p.kind, PlotKind::Bar { .. }) && !p.deep => "clustered",
        Grouping::Standard => "standard",
    };
    rebuild(&tag, node, &ORDER, |name| match (name, &p.kind) {
        ("varyColors", PlotKind::Stock | PlotKind::Surface { .. }) => Keep,
        ("varyColors", _) => part(
            old,
            |o| o.vary_colors == p.vary_colors,
            || on(name, p.vary_colors),
        ),
        ("ser", _) => {
            let mut out = String::new();
            // The order of the files counts over the whole chart.
            let same = |o: &Plot| {
                let ids = |p: &Plot| p.series.iter().map(|s| s.index).collect::<Vec<_>>();
                ids(o) == ids(p)
            };
            let ordered = old.is_some_and(|(_, o)| same(o));
            for (i, s) in p.series.iter().enumerate() {
                let was = old.and_then(|(n, o)| {
                    let was = o.series.iter().find(|b| b.index == s.index)?;
                    let id = |n: &&Node| n.num("idx") == Some(s.index as f64);
                    Some((n.all("ser").find(id)?, was))
                });
                match was {
                    Some((n, o)) if o == s && ordered => out.push_str(n.raw),
                    _ => {
                        let order = (!ordered || was.is_none()).then_some(first + i);
                        out.push_str(&series(was, s, p, order));
                    }
                }
            }
            Is(out)
        }
        ("dLbls", PlotKind::Surface { .. }) => Keep,
        ("dLbls", _) => part(
            old,
            |o| o.labels == p.labels,
            || p.labels.as_ref().map_or(String::new(), |l| labels(l, &[])),
        ),
        ("dropLines", _) => lines(name, old, |o| &o.drop_lines, &p.drop_lines),
        ("hiLowLines", _) => lines(name, old, |o| &o.high_low, &p.high_low),
        ("upDownBars", _) => part(
            old,
            |o| o.up_down == p.up_down,
            || p.up_down.as_ref().map_or(String::new(), up_down),
        ),
        ("axId", PlotKind::Pie { .. } | PlotKind::Doughnut { .. } | PlotKind::OfPie { .. }) => Keep,
        ("axId", _) => part(
            old,
            |o| o.axes == p.axes,
            || {
                let mut out: String = p.axes.iter().map(|a| val("axId", escape(a))).collect();
                if p.axes.len() == 2 && p.three_d && !matches!(p.kind, PlotKind::Bubble { .. }) {
                    out += &val("axId", 0);
                }
                out
            },
        ),
        ("barDir", PlotKind::Bar { horizontal, .. }) => {
            kind(val(name, if *horizontal { "bar" } else { "col" }))
        }
        (
            "grouping",
            PlotKind::Bar { grouping, .. }
            | PlotKind::Line { grouping, .. }
            | PlotKind::Area { grouping },
        ) => kind(val(name, group(grouping))),
        ("gapWidth", PlotKind::Bar { gap, .. } | PlotKind::OfPie { gap, .. }) => {
            kind(val(name, gap.round()))
        }
        ("overlap", PlotKind::Bar { overlap, .. }) if !p.three_d => {
            kind(val(name, overlap.round()))
        }
        ("marker", PlotKind::Line { markers, .. }) if !p.three_d => kind(on(name, *markers)),
        ("scatterStyle", PlotKind::Scatter { lines, smooth }) => kind(val(
            name,
            match (lines, smooth) {
                (_, true) => "smoothMarker",
                (true, _) => "lineMarker",
                _ => "marker",
            },
        )),
        ("bubble3D", PlotKind::Bubble { .. }) => {
            part(old, |o| o.three_d == p.three_d, || on(name, p.three_d))
        }
        ("bubbleScale", PlotKind::Bubble { scale, .. }) => kind(val(name, (scale * 100.0).round())),
        ("showNegBubbles", PlotKind::Bubble { .. }) if old.is_none() => Is(on(name, false)),
        ("sizeRepresents", PlotKind::Bubble { by_width, .. }) => {
            kind(val(name, if *by_width { "w" } else { "area" }))
        }
        ("radarStyle", PlotKind::Radar { markers, filled }) => kind(val(
            name,
            match (markers, filled) {
                (_, true) => "filled",
                (true, _) => "marker",
                _ => "standard",
            },
        )),
        ("wireframe", PlotKind::Surface { wireframe }) => kind(on(name, *wireframe)),
        ("ofPieType", PlotKind::OfPie { bar, .. }) => {
            kind(val(name, if *bar { "bar" } else { "pie" }))
        }
        ("secondPieSize", PlotKind::OfPie { second, .. }) => {
            kind(val(name, (second * 100.0).round()))
        }
        ("splitType", PlotKind::OfPie { split, .. }) => kind(match split {
            Split::Auto => String::new(),
            Split::Last(_) => val(name, "pos"),
            Split::Below(_) => val(name, "val"),
            Split::Share(_) => val(name, "percent"),
            Split::Points(_) => val(name, "cust"),
        }),
        ("splitPos", PlotKind::OfPie { split, .. }) => kind(match split {
            Split::Last(n) => val(name, n),
            Split::Below(v) => val(name, num(*v)),
            Split::Share(v) => val(name, num(v * 100.0)),
            _ => String::new(),
        }),
        ("custSplit", PlotKind::OfPie { split, .. }) => kind(match split {
            Split::Points(points) => {
                let points = points.iter().map(|i| val("secondPiePt", i));
                format!("<c:custSplit>{}</c:custSplit>", points.collect::<String>())
            }
            _ => String::new(),
        }),
        ("serLines", PlotKind::OfPie { .. }) if old.is_none() => Is("<c:serLines/>".into()),
        ("firstSliceAng", PlotKind::Pie { start }) if !p.three_d => kind(val(name, start.round())),
        ("firstSliceAng", PlotKind::Doughnut { start, .. }) => kind(val(name, start.round())),
        ("holeSize", PlotKind::Doughnut { hole, .. }) => kind(val(name, (hole * 100.0).round())),
        _ => Keep,
    })
}

fn lines(
    name: &str,
    old: Old<Plot>,
    of: impl Fn(&Plot) -> &Option<Shape>,
    new: &Option<Shape>,
) -> Part {
    part(
        old,
        |o| of(o) == new,
        || {
            new.as_ref().map_or(String::new(), |s| {
                format!("<c:{name}>{}</c:{name}>", shape(None, s))
            })
        },
    )
}

fn up_down(b: &UpDown) -> String {
    format!(
        "<c:upDownBars>{}<c:upBars>{}</c:upBars><c:downBars>{}</c:downBars></c:upDownBars>",
        val("gapWidth", b.gap.round()),
        shape(None, &b.up),
        shape(None, &b.down)
    )
}

fn series(old: Old<Series>, s: &Series, p: &Plot, order: Option<usize>) -> String {
    const ORDER: [&str; 21] = [
        "idx",
        "order",
        "tx",
        "spPr",
        "invertIfNegative",
        "pictureOptions",
        "marker",
        "explosion",
        "dPt",
        "dLbls",
        "trendline",
        "errBars",
        "cat",
        "xVal",
        "val",
        "yVal",
        "smooth",
        "shape",
        "bubbleSize",
        "bubble3D",
        "extLst",
    ];
    use PlotKind as K;
    let node = old.map(|o| o.0);
    let xy = matches!(p.kind, K::Scatter { .. } | K::Bubble { .. });
    let round = matches!(p.kind, K::Pie { .. } | K::Doughnut { .. } | K::OfPie { .. });
    let lined = matches!(
        p.kind,
        K::Line { .. } | K::Scatter { .. } | K::Radar { .. } | K::Stock
    );
    let surface = matches!(p.kind, K::Surface { .. });
    let trends = !p.three_d
        && matches!(
            p.kind,
            K::Bar { .. }
                | K::Line { .. }
                | K::Area { .. }
                | K::Scatter { .. }
                | K::Bubble { .. }
                | K::Stock
        );
    rebuild("c:ser", node, &ORDER, |name| match name {
        "idx" if node.is_none() => Is(val(name, s.index)),
        "order" => order.map_or(Keep, |o| Is(val(name, o))),
        "tx" => part(
            old,
            |o| o.name == s.name,
            || {
                let name = s.name.as_ref().map(|t| match &t.formula {
                    Some(f) => str_ref(f, [t.text.as_str()].into_iter()),
                    None => format!("<c:v>{}</c:v>", escape(&t.text)),
                });
                name.map_or(String::new(), |n| format!("<c:tx>{n}</c:tx>"))
            },
        ),
        "spPr" => shape_part(old, |o| &o.shape, &s.shape),
        "invertIfNegative" if matches!(p.kind, K::Bar { .. } | K::Bubble { .. }) => part(
            old,
            |o| o.invert_negative == s.invert_negative,
            || on(name, s.invert_negative),
        ),
        "marker" if lined => part(
            old,
            |o| o.marker == s.marker,
            || s.marker.as_ref().map_or(String::new(), marker),
        ),
        "explosion" if round => part(
            old,
            |o| o.explosion == s.explosion,
            || match s.explosion {
                0.0 => String::new(),
                v => val(name, v.round()),
            },
        ),
        "dPt" if !surface => part(
            old,
            |o| o.points == s.points,
            || {
                let was = old.map(|o| o.0);
                s.points
                    .iter()
                    .map(|(i, p)| {
                        let id = |n: &&Node| n.num("idx") == Some(*i as f64);
                        let node = was.and_then(|n| n.all("dPt").find(id));
                        let before = old.and_then(|(_, o)| o.points.get(i));
                        point(node.zip(before), *i, p)
                    })
                    .collect()
            },
        ),
        "dLbls" if !surface => part(
            old,
            |o| o.labels == s.labels && o.point_labels == s.point_labels,
            || {
                let own: Vec<_> = s
                    .point_labels
                    .iter()
                    .map(|(i, l)| (*i, l.as_ref()))
                    .collect();
                match &s.labels {
                    None if own.is_empty() => String::new(),
                    None => labels(&Labels::default(), &own),
                    Some(l) => labels(l, &own),
                }
            },
        ),
        "trendline" if trends => part(
            old,
            |o| o.trends == s.trends,
            || s.trends.iter().map(trend).collect(),
        ),
        "errBars" if trends => part(
            old,
            |o| o.errors == s.errors,
            || s.errors.iter().map(|e| error_bars(e, xy)).collect(),
        ),
        "cat" | "xVal" if (name == "xVal") == xy => part(
            old,
            |o| o.categories == s.categories,
            || {
                let d = s
                    .categories
                    .as_ref()
                    .filter(|d| !d.cells.is_empty() || d.formula.is_some());
                d.map_or(String::new(), |d| data(name, d, false))
            },
        ),
        "val" | "yVal" if (name == "yVal") == xy => part(
            old,
            |o| o.values == s.values,
            || data(name, &s.values, true),
        ),
        "bubbleSize" if matches!(p.kind, K::Bubble { .. }) => part(
            old,
            |o| o.sizes == s.sizes,
            || {
                s.sizes
                    .as_ref()
                    .map_or(String::new(), |d| data(name, d, true))
            },
        ),
        "bubble3D" if matches!(p.kind, K::Bubble { .. }) => Is(on(name, p.three_d)),
        "smooth" if matches!(p.kind, K::Line { .. } | K::Scatter { .. }) => {
            part(old, |o| o.smooth == s.smooth, || on(name, s.smooth))
        }
        _ => Keep,
    })
}

/// The cells as text, for a name or labels.
fn str_ref<'a>(formula: &str, cells: impl Iterator<Item = &'a str>) -> String {
    let mut points = String::new();
    let mut n = 0;
    for (i, text) in cells.enumerate() {
        let _ = write!(
            points,
            "<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>",
            escape(text)
        );
        n = i + 1;
    }
    format!(
        "<c:strRef><c:f>{}</c:f><c:strCache>{}{points}</c:strCache></c:strRef>",
        escape(formula),
        val("ptCount", n)
    )
}

fn data(name: &str, d: &Data, numbers: bool) -> String {
    let has = |f: fn(&Cell) -> bool| d.cells.iter().any(f);
    let numeric =
        numbers || (has(|c| matches!(c, Cell::Number(_))) && !has(|c| matches!(c, Cell::Text(_))));
    let mut cache = String::new();
    let levels = d.levels > 1 && d.formula.is_some();
    if let (true, false, Some(code)) = (numeric, levels, &d.format) {
        let _ = write!(cache, "<c:formatCode>{}</c:formatCode>", escape(code));
    }
    cache += &val("ptCount", d.cells.len());
    if levels {
        cache.push_str("<c:lvl>");
    }
    for (i, c) in d.cells.iter().enumerate() {
        let v = match c {
            Cell::Number(v) if v.is_finite() => num(*v),
            Cell::Text(t) if !numeric => escape(t),
            _ => continue,
        };
        let _ = write!(cache, "<c:pt idx=\"{i}\"><c:v>{v}</c:v></c:pt>");
    }
    if levels {
        cache.push_str("</c:lvl>");
    }
    let kind = match (numeric, levels) {
        (_, true) => "multiLvlStr",
        (true, _) => "num",
        _ => "str",
    };
    match &d.formula {
        Some(f) => format!(
            "<c:{name}><c:{kind}Ref><c:f>{}</c:f><c:{kind}Cache>{cache}</c:{kind}Cache></c:{kind}Ref></c:{name}>",
            escape(f)
        ),
        None => format!("<c:{name}><c:{kind}Lit>{cache}</c:{kind}Lit></c:{name}>"),
    }
}

fn point(old: Old<PointStyle>, i: usize, p: &PointStyle) -> String {
    const ORDER: [&str; 8] = [
        "idx",
        "invertIfNegative",
        "marker",
        "bubble3D",
        "explosion",
        "spPr",
        "pictureOptions",
        "extLst",
    ];
    rebuild("c:dPt", old.map(|o| o.0), &ORDER, |name| match name {
        "idx" => Is(val(name, i)),
        "marker" => part(
            old,
            |o| o.marker == p.marker,
            || p.marker.as_ref().map_or(String::new(), marker),
        ),
        "bubble3D" if old.is_none() => Is(on(name, false)),
        "explosion" => part(
            old,
            |o| o.explosion == p.explosion,
            || p.explosion.map_or(String::new(), |v| val(name, v.round())),
        ),
        "spPr" => shape_part(old, |o| &o.shape, &p.shape),
        _ => Keep,
    })
}

fn marker(m: &Marker) -> String {
    let symbol = match m.symbol {
        MarkerSymbol::Auto => "",
        MarkerSymbol::None => "none",
        MarkerSymbol::Shape(s) => match s {
            Symbol::Circle => "circle",
            Symbol::Square => "square",
            Symbol::Diamond => "diamond",
            Symbol::Triangle => "triangle",
            Symbol::X => "x",
            Symbol::Star => "star",
            Symbol::Plus => "plus",
            Symbol::Dot => "dot",
            Symbol::Dash => "dash",
        },
    };
    let symbol = match symbol {
        "" => String::new(),
        s => val("symbol", s),
    };
    let size = m.size.map_or(String::new(), |v| val("size", v.round()));
    format!(
        "<c:marker>{symbol}{size}{}</c:marker>",
        shape(None, &m.shape)
    )
}

fn labels(l: &Labels, own: &[(usize, Option<&Labels>)]) -> String {
    let mut out = String::from("<c:dLbls>");
    for (i, l) in own {
        out += "<c:dLbl>";
        out += &val("idx", i);
        match l {
            Some(l) => out += &label(l),
            None => out += &on("delete", true),
        }
        out += "</c:dLbl>";
    }
    if own.is_empty() && *l == Labels::default() {
        out += &on("delete", true);
    } else {
        out += &label(&Labels {
            text: None,
            ..l.clone()
        });
    }
    out + "</c:dLbls>"
}

/// What a label shows and how.
fn label(l: &Labels) -> String {
    let mut out = String::new();
    if let Some(text) = &l.text {
        let _ = write!(out, "<c:tx>{}</c:tx>", rich(text, &l.style));
    }
    if let Some(f) = &l.format {
        let _ = write!(
            out,
            "<c:numFmt formatCode=\"{}\" sourceLinked=\"0\"/>",
            escape(f)
        );
    }
    if l.text.is_none() {
        out += &text_props(&l.style);
    }
    if let Some(p) = l.position {
        out += &val(
            "dLblPos",
            match p {
                LabelPosition::BestFit => "bestFit",
                LabelPosition::Center => "ctr",
                LabelPosition::InsideEnd => "inEnd",
                LabelPosition::InsideBase => "inBase",
                LabelPosition::OutsideEnd => "outEnd",
                LabelPosition::Left => "l",
                LabelPosition::Right => "r",
                LabelPosition::Above => "t",
                LabelPosition::Below => "b",
            },
        );
    }
    out += &on("showLegendKey", false);
    out += &on("showVal", l.value);
    out += &on("showCatName", l.category);
    out += &on("showSerName", l.series);
    out += &on("showPercent", l.percent);
    out += &on("showBubbleSize", l.size);
    if let Some(s) = &l.separator {
        let _ = write!(out, "<c:separator>{}</c:separator>", escape(s));
    }
    out
}

fn trend(t: &Trend) -> String {
    let (kind, more) = match t.kind {
        TrendKind::Linear => ("linear", String::new()),
        TrendKind::Exponential => ("exp", String::new()),
        TrendKind::Logarithmic => ("log", String::new()),
        TrendKind::Power => ("power", String::new()),
        TrendKind::Polynomial(n) => ("poly", val("order", n)),
        TrendKind::MovingAverage(n) => ("movingAvg", val("period", n)),
    };
    let name = t.name.as_ref();
    let name = name.map_or(String::new(), |n| format!("<c:name>{}</c:name>", escape(n)));
    let some = |name, v: f64| match v > 0.0 {
        true => val(name, num(v)),
        false => String::new(),
    };
    format!(
        "<c:trendline>{name}{}{}{more}{}{}{}{}{}</c:trendline>",
        shape(None, &t.shape),
        val("trendlineType", kind),
        some("forward", t.forward),
        some("backward", t.backward),
        t.intercept
            .map_or(String::new(), |v| val("intercept", num(v))),
        on("dispRSqr", t.show_fit),
        on("dispEq", t.show_equation),
    )
}

fn error_bars(e: &ErrorBars, xy: bool) -> String {
    let side = match (e.plus, e.minus) {
        (true, false) => "plus",
        (false, true) => "minus",
        _ => "both",
    };
    let (kind, size) = match &e.size {
        ErrorSize::Fixed(v) => ("fixedVal", val("val", num(*v))),
        ErrorSize::Percent(v) => ("percentage", val("val", num(*v))),
        ErrorSize::Deviation(v) => ("stdDev", val("val", num(*v))),
        ErrorSize::StandardError => ("stdErr", String::new()),
        ErrorSize::Custom { plus, minus } => (
            "cust",
            data("plus", plus, true) + &data("minus", minus, true),
        ),
    };
    let way = match (xy, e.across) {
        (false, false) => String::new(),
        (_, across) => val("errDir", if across { "x" } else { "y" }),
    };
    format!(
        "<c:errBars>{way}{}{}{}{size}{}</c:errBars>",
        val("errBarType", side),
        val("errValType", kind),
        on("noEndCap", !e.caps),
        shape(None, &e.shape)
    )
}

fn data_table(t: &DataTable) -> String {
    format!(
        "<c:dTable>{}{}{}{}{}</c:dTable>",
        on("showHorzBorder", t.across),
        on("showVertBorder", t.down),
        on("showOutline", t.outline),
        on("showKeys", t.keys),
        text_props(&t.style)
    )
}

/// The other axis `a` crosses, and whether `a` stands up.
fn partner<'a>(a: &Axis, c: &'a Chart) -> (Option<&'a str>, bool) {
    let Some(p) = c.plots.iter().find(|p| p.axes.contains(&a.id)) else {
        return (None, a.kind == AxisKind::Value);
    };
    let (first, other) = (p.axes.first(), p.axes.get(1));
    let is_first = first == Some(&a.id);
    // The depth crosses the second axis too.
    let cross = if is_first || a.kind == AxisKind::Series {
        other
    } else {
        first
    };
    let flat = matches!(
        p.kind,
        PlotKind::Bar {
            horizontal: true,
            ..
        }
    );
    (cross.map(String::as_str), is_first == flat)
}

fn axis(old: Old<Axis>, a: &Axis, c: &Chart) -> String {
    const ORDER: [&str; 29] = [
        "axId",
        "scaling",
        "delete",
        "axPos",
        "majorGridlines",
        "minorGridlines",
        "title",
        "numFmt",
        "majorTickMark",
        "minorTickMark",
        "tickLblPos",
        "spPr",
        "txPr",
        "crossAx",
        "crosses",
        "crossesAt",
        "crossBetween",
        "auto",
        "lblAlgn",
        "lblOffset",
        "tickLblSkip",
        "tickMarkSkip",
        "noMultiLvlLbl",
        "baseTimeUnit",
        "majorUnit",
        "majorTimeUnit",
        "minorUnit",
        "minorTimeUnit",
        "dispUnits",
    ];
    let tag = match a.kind {
        AxisKind::Value => "c:valAx",
        AxisKind::Date => "c:dateAx",
        AxisKind::Category => "c:catAx",
        AxisKind::Series => "c:serAx",
    };
    let node = old.map(|o| o.0);
    let (cross, up) = partner(a, c);
    let number = |name: &str, v: Option<f64>| v.map_or(String::new(), |v| val(name, num(v)));
    let grid = |name: &str, g: &Option<Shape>| {
        let g = g.as_ref();
        g.map_or(String::new(), |s| {
            format!("<c:{name}>{}</c:{name}>", shape(None, s))
        })
    };
    let mut out = rebuild(tag, node, &ORDER, |name| match name {
        "axId" => Is(val(name, escape(&a.id))),
        "scaling" => part(
            old,
            |o| (o.min, o.max, o.log_base, o.reversed) == (a.min, a.max, a.log_base, a.reversed),
            || {
                let way = if a.reversed { "maxMin" } else { "minMax" };
                format!(
                    "<c:scaling>{}{}{}{}</c:scaling>",
                    number("logBase", a.log_base),
                    val("orientation", way),
                    number("max", a.max),
                    number("min", a.min)
                )
            },
        ),
        "delete" => part(old, |o| o.deleted == a.deleted, || on(name, a.deleted)),
        "axPos" if old.is_none() => {
            let far = a.crosses == Crossing::Max;
            Is(val(
                name,
                match (up, far) {
                    (true, false) => "l",
                    (true, true) => "r",
                    (false, false) => "b",
                    (false, true) => "t",
                },
            ))
        }
        "majorGridlines" => part(
            old,
            |o| o.major_gridlines == a.major_gridlines,
            || grid(name, &a.major_gridlines),
        ),
        "minorGridlines" => part(
            old,
            |o| o.minor_gridlines == a.minor_gridlines,
            || grid(name, &a.minor_gridlines),
        ),
        "title" => part(
            old,
            |o| o.title == a.title,
            || a.title.as_ref().map_or(String::new(), title),
        ),
        "numFmt" => part(
            old,
            |o| o.format == a.format && o.format_linked == a.format_linked,
            || {
                format!(
                    "<c:numFmt formatCode=\"{}\" sourceLinked=\"{}\"/>",
                    escape(a.format.as_deref().unwrap_or("General")),
                    u8::from(a.format_linked)
                )
            },
        ),
        "majorTickMark" => part(
            old,
            |o| o.major_ticks == a.major_ticks,
            || {
                val(
                    name,
                    match a.major_ticks {
                        TickMark::None => "none",
                        TickMark::Outside => "out",
                        TickMark::Inside => "in",
                        TickMark::Cross => "cross",
                    },
                )
            },
        ),
        "minorTickMark" if old.is_none() => Is(val(name, "none")),
        "tickLblPos" => part(
            old,
            |o| o.labels == a.labels,
            || {
                val(
                    name,
                    match a.labels {
                        TickLabels::NextToAxis => "nextTo",
                        TickLabels::Low => "low",
                        TickLabels::High => "high",
                        TickLabels::None => "none",
                    },
                )
            },
        ),
        "spPr" => shape_part(old, |o| &o.shape, &a.shape),
        "txPr" => part(old, |o| o.style == a.style, || text_props(&a.style)),
        "crossAx" if old.is_none() => Is(cross.map_or(String::new(), |id| val(name, escape(id)))),
        "crosses" => part(
            old,
            |o| o.crosses == a.crosses,
            || match a.crosses {
                Crossing::Auto => val(name, "autoZero"),
                Crossing::Min => val(name, "min"),
                Crossing::Max => val(name, "max"),
                Crossing::At(v) => val("crossesAt", num(v)),
            },
        ),
        "crossesAt" => match old {
            Some((_, o)) if o.crosses == a.crosses => Keep,
            _ => Is(String::new()),
        },
        "crossBetween" if a.kind == AxisKind::Value => part(
            old,
            |o| o.between == a.between,
            || {
                let mid = a.between == Some(false);
                val(name, if mid { "midCat" } else { "between" })
            },
        ),
        "auto" if old.is_none() && matches!(a.kind, AxisKind::Category | AxisKind::Date) => {
            Is(on(name, true))
        }
        "lblAlgn" if old.is_none() && a.kind == AxisKind::Category => Is(val(name, "ctr")),
        "lblOffset" if old.is_none() && matches!(a.kind, AxisKind::Category | AxisKind::Date) => {
            Is(val(name, 100))
        }
        "tickLblSkip" if matches!(a.kind, AxisKind::Category | AxisKind::Series) => part(
            old,
            |o| o.label_skip == a.label_skip,
            || a.label_skip.map_or(String::new(), |n| val(name, n)),
        ),
        "noMultiLvlLbl" if old.is_none() && a.kind == AxisKind::Category => Is(on(name, false)),
        "majorUnit" if matches!(a.kind, AxisKind::Value | AxisKind::Date) => part(
            old,
            |o| o.major_unit == a.major_unit,
            || number(name, a.major_unit),
        ),
        "minorUnit" if matches!(a.kind, AxisKind::Value | AxisKind::Date) => part(
            old,
            |o| o.minor_unit == a.minor_unit,
            || number(name, a.minor_unit),
        ),
        _ => Keep,
    });
    if let Some(ext) = node.and_then(|n| n.child("extLst"))
        && let Some(end) = out.rfind("</")
    {
        out.insert_str(end, ext.raw);
    }
    out
}

fn title(t: &Title) -> String {
    let (text, props) = match &t.text {
        Some(s) => match &s.formula {
            Some(f) => (
                format!("<c:tx>{}</c:tx>", str_ref(f, [s.text.as_str()].into_iter())),
                text_props(&t.style),
            ),
            None => (
                format!("<c:tx>{}</c:tx>", rich(&s.text, &t.style)),
                String::new(),
            ),
        },
        None => (String::new(), text_props(&t.style)),
    };
    format!(
        "<c:title>{text}{}{}{props}</c:title>",
        layout(&t.layout),
        on("overlay", t.overlay)
    )
}

fn legend(old: Old<Legend>, l: &Legend) -> String {
    const ORDER: [&str; 7] = [
        "legendPos",
        "legendEntry",
        "layout",
        "overlay",
        "spPr",
        "txPr",
        "extLst",
    ];
    rebuild("c:legend", old.map(|o| o.0), &ORDER, |name| match name {
        "legendPos" => part(
            old,
            |o| o.position == l.position,
            || {
                val(
                    name,
                    match l.position {
                        LegendPosition::Right => "r",
                        LegendPosition::Left => "l",
                        LegendPosition::Top => "t",
                        LegendPosition::Bottom => "b",
                        LegendPosition::TopRight => "tr",
                    },
                )
            },
        ),
        "legendEntry" => part(
            old,
            |o| o.hidden == l.hidden,
            || {
                let entry = |i: &usize| {
                    let (i, gone) = (val("idx", i), on("delete", true));
                    format!("<c:legendEntry>{i}{gone}</c:legendEntry>")
                };
                l.hidden.iter().map(entry).collect()
            },
        ),
        // A place by hand belongs to the side the legend was at.
        "layout" => part(
            old,
            |o| o.layout == l.layout && o.position == l.position,
            || layout(&l.layout),
        ),
        "overlay" => part(old, |o| o.overlay == l.overlay, || on(name, l.overlay)),
        "txPr" => part(old, |o| o.style == l.style, || text_props(&l.style)),
        _ => Keep,
    })
}

fn layout(m: &ManualLayout) -> String {
    if *m == ManualLayout::default() {
        return "<c:layout/>".into();
    }
    let mut out = String::from("<c:layout><c:manualLayout>");
    if m.inner {
        out += &val("layoutTarget", "inner");
    }
    for (name, v) in [("xMode", m.x), ("yMode", m.y)] {
        if v.is_some() {
            out += &val(name, "edge");
        }
    }
    for (name, v) in [("x", m.x), ("y", m.y), ("w", m.w), ("h", m.h)] {
        if let Some(v) = v {
            out += &val(name, v);
        }
    }
    out + "</c:manualLayout></c:layout>"
}

fn shape_part<T>(old: Old<T>, of: impl Fn(&T) -> &Shape, new: &Shape) -> Part {
    part(
        old,
        |o| of(o) == new,
        || {
            let old = old.and_then(|(n, o)| Some((n.child("spPr")?, of(o))));
            shape(old, new)
        },
    )
}

const FILLS: [&str; 6] = [
    "noFill",
    "solidFill",
    "gradFill",
    "blipFill",
    "pattFill",
    "grpFill",
];

pub(crate) fn shape_xml(s: &Shape) -> String {
    shape(None, s)
}

/// `c:spPr`, or nothing when all is left to Office.
fn shape(old: Old<Shape>, s: &Shape) -> String {
    if old.is_none() && *s == Shape::default() {
        return String::new();
    }
    const ORDER: [&str; 15] = [
        "xfrm",
        "custGeom",
        "prstGeom",
        "noFill",
        "solidFill",
        "gradFill",
        "blipFill",
        "pattFill",
        "grpFill",
        "ln",
        "effectLst",
        "effectDag",
        "scene3d",
        "sp3d",
        "extLst",
    ];
    rebuild("c:spPr", old.map(|o| o.0), &ORDER, |name| match name {
        "ln" => part(
            old,
            |o| (&o.line, o.line_width, o.dash) == (&s.line, s.line_width, s.dash),
            || line(old, s),
        ),
        name if FILLS.contains(&name) => fills(old, |o| &o.fill, &s.fill, name),
        _ => Keep,
    })
}

/// The fill in the place of the first of [`FILLS`], unless it stays.
fn fills(old: Old<Shape>, of: impl Fn(&Shape) -> &Fill, new: &Fill, name: &str) -> Part {
    match old {
        Some((_, o)) if of(o) == new => Keep,
        _ if name == FILLS[0] => Is(fill(new)),
        _ => Is(String::new()),
    }
}

fn line(old: Old<Shape>, s: &Shape) -> String {
    if s.line == Fill::Auto && s.line_width.is_none() && s.dash == Dash::Solid {
        return String::new();
    }
    const ORDER: [&str; 14] = [
        "noFill",
        "solidFill",
        "gradFill",
        "blipFill",
        "pattFill",
        "grpFill",
        "prstDash",
        "custDash",
        "round",
        "bevel",
        "miter",
        "headEnd",
        "tailEnd",
        "extLst",
    ];
    let old = old.and_then(|(n, o)| Some((n.child("ln")?, o)));
    let inner = rebuild("a:ln", old.map(|o| o.0), &ORDER, |name| match name {
        name if FILLS.contains(&name) => fills(old, |o| &o.line, &s.line, name),
        "custDash" => part(old, |o| o.dash == s.dash, String::new),
        "prstDash" => part(old, |o| o.dash == s.dash, || dash(s.dash)),
        "round" if old.is_none() && s.line_width.is_some() => Is("<a:round/>".into()),
        _ => Keep,
    });
    if old.is_some_and(|(_, o)| o.line_width == s.line_width) {
        return inner;
    }
    let body = inner.split_once('>').map_or("", |(_, b)| b);
    let body = body.strip_suffix("</a:ln>").unwrap_or("");
    let width = s.line_width.map_or(String::new(), |w| {
        format!(" w=\"{}\" cap=\"rnd\"", (w * 12700.0).round())
    });
    format!("<a:ln{width}>{body}</a:ln>")
}

fn dash(d: Dash) -> String {
    let name = match d {
        Dash::Solid => return String::new(),
        Dash::RoundDot => "sysDot",
        Dash::SquareDot => "sysDash",
        Dash::Dash => "dash",
        Dash::DashDot => "dashDot",
        Dash::LongDash => "lgDash",
        Dash::LongDashDot => "lgDashDot",
        Dash::LongDashDotDot => "lgDashDotDot",
    };
    format!("<a:prstDash val=\"{name}\"/>")
}

fn fill(f: &Fill) -> String {
    match f {
        Fill::Auto => String::new(),
        Fill::None => "<a:noFill/>".into(),
        Fill::Solid(c) => format!("<a:solidFill>{}</a:solidFill>", color(c)),
    }
}

fn color(c: &ChartColor) -> String {
    let mut mods = String::new();
    for m in &c.mods {
        let (name, v) = match m {
            ColorMod::LumMod(v) => ("lumMod", v),
            ColorMod::LumOff(v) => ("lumOff", v),
            ColorMod::SatMod(v) => ("satMod", v),
            ColorMod::Tint(v) => ("tint", v),
            ColorMod::Shade(v) => ("shade", v),
            ColorMod::Alpha(v) => ("alpha", v),
        };
        let _ = write!(mods, "<a:{name} val=\"{}\"/>", (v * 100_000.0).round());
    }
    match c.base {
        BaseColor::Fixed(rgba) => {
            let alpha = rgba.0 & 0xFF;
            if alpha != 0xFF {
                let share = (alpha as f64 / 255.0 * 100_000.0).round();
                let _ = write!(mods, "<a:alpha val=\"{share}\"/>");
            }
            format!("<a:srgbClr val=\"{:06X}\">{mods}</a:srgbClr>", rgba.0 >> 8)
        }
        BaseColor::Theme(slot) => {
            let name = match slot {
                ThemeSlot::Dark1 => "tx1",
                ThemeSlot::Light1 => "bg1",
                ThemeSlot::Dark2 => "tx2",
                ThemeSlot::Light2 => "bg2",
                ThemeSlot::Accent(i) => [
                    "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
                ][i as usize % 6],
                ThemeSlot::Link => "hlink",
                ThemeSlot::FollowedLink => "folHlink",
            };
            format!("<a:schemeClr val=\"{name}\">{mods}</a:schemeClr>")
        }
    }
}

/// `a:defRPr` or `a:rPr`.
pub(crate) fn run_props(tag: &str, s: &TextStyle) -> String {
    let mut out = format!("<a:{tag}");
    if let Some(v) = s.size {
        let _ = write!(out, " sz=\"{}\"", (v * 100.0).round());
    }
    for (name, v) in [("b", s.bold), ("i", s.italic)] {
        if let Some(v) = v {
            let _ = write!(out, " {name}=\"{}\"", u8::from(v));
        }
    }
    out.push('>');
    if let Some(c) = &s.color {
        out += &fill(&Fill::Solid(c.clone()));
    }
    if let Some(f) = &s.font {
        let f = escape(f);
        for script in ["latin", "ea", "cs"] {
            let _ = write!(out, "<a:{script} typeface=\"{f}\"/>");
        }
    }
    let _ = write!(out, "</a:{tag}>");
    out
}

fn body(s: &TextStyle) -> String {
    let turn = s.angle.map_or(String::new(), |a| {
        format!(" rot=\"{}\" vert=\"horz\"", (a * 60_000.0).round())
    });
    format!("<a:bodyPr{turn}/><a:lstStyle/>")
}

/// `c:txPr`, or nothing when all is left to Office.
fn text_props(s: &TextStyle) -> String {
    if *s == TextStyle::default() {
        return String::new();
    }
    format!(
        "<c:txPr>{}<a:p><a:pPr>{}</a:pPr><a:endParaRPr lang=\"en-US\"/></a:p></c:txPr>",
        body(s),
        run_props("defRPr", s)
    )
}

pub(crate) fn rich(text: &str, s: &TextStyle) -> String {
    let mut out = format!("<c:rich>{}", body(s));
    for line in text.split('\n') {
        let _ = write!(
            out,
            "<a:p><a:pPr>{}</a:pPr><a:r>{}<a:t>{}</a:t></a:r></a:p>",
            run_props("defRPr", s),
            run_props("rPr", s),
            escape(line)
        );
    }
    out + "</c:rich>"
}
