//! The chart types with a part format of their own (`cx:chartSpace`):
//! histogram, Pareto, box, waterfall, funnel, treemap and sunburst.
//! They work out what they show from the values.

use std::fmt::Write;

use crate::model::*;
use crate::read;
use crate::write::{escape, num, run_props, shape_xml};
use crate::xml::{Node, number};

/// Levels of a treemap or sunburst that are kept.
pub(crate) const MAX_LEVELS: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub struct Special {
    pub kind: SpecialKind,
    /// The space between columns, as a share of a column's width.
    pub gap: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SpecialKind {
    /// How many values fall into each part of their range.
    Histogram(Bins),
    /// The columns of a histogram from the highest to the lowest, with a
    /// line of the shares added up.
    Pareto(Bins),
    /// Median, quarters and range of the values of each category.
    Boxes(Boxes),
    /// Each value goes on where the one before ended.
    Waterfall {
        /// Points that start from zero again.
        totals: Vec<usize>,
        /// Lines from each column to the next.
        lines: bool,
    },
    Funnel,
    Treemap {
        heads: Heads,
    },
    Sunburst,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Bins {
    pub rule: BinRule,
    /// Values up to this are in a column of their own.
    pub below: Option<f64>,
    /// Values above this are in a column of their own.
    pub above: Option<f64>,
    /// A value on the edge belongs to the bin after it, not before.
    pub closed_left: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum BinRule {
    #[default]
    Auto,
    Width(f64),
    Count(u32),
    /// One column for each name, of its values added up.
    Names,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Boxes {
    pub mean_line: bool,
    pub mean_mark: bool,
    /// Points within the range.
    pub inner_points: bool,
    /// Points far from the others.
    pub outliers: bool,
    /// The median counts to both halves.
    pub inclusive: bool,
}

impl Default for Boxes {
    fn default() -> Self {
        Boxes {
            mean_line: false,
            mean_mark: true,
            inner_points: false,
            outliers: true,
            inclusive: false,
        }
    }
}

/// Where a treemap has the names of its groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Heads {
    None,
    #[default]
    Over,
    /// A strip above each group.
    Banner,
}

impl Chart {
    /// Whether its part has the newer format.
    pub fn is_special(&self) -> bool {
        let mut plots = self.plots.iter();
        plots.any(|p| matches!(p.kind, PlotKind::Special(_)))
    }
}

/// Whether the text of a part has the newer format.
pub fn is_special_part(xml: &str) -> bool {
    let start = xml.find("chartSpace").map_or("", |i| &xml[i..]);
    let tag = start.split('>').next().unwrap_or("");
    tag.contains("schemas.microsoft.com/office/drawing/2014/chartex\"") && !tag.contains("xmlns:c=")
}

fn on(n: Option<&Node>, name: &str) -> Option<bool> {
    Some(!matches!(n?.attr(name)?.as_str(), "0" | "false"))
}

/// Reads a `cx:chartSpace`.
pub(crate) fn read_part(root: &Node, mut budget: usize) -> Chart {
    let mut out = Chart {
        shape: read::shape(root),
        style: read::text_style(root.child("txPr")),
        ..Chart::default()
    };
    let Some(chart) = root.child("chart") else {
        return out;
    };
    let data: Vec<&Node> = root
        .child("chartData")
        .iter()
        .flat_map(|d| d.all("data"))
        .take(4096)
        .collect();
    let region = chart.path(&["plotArea", "plotAreaRegion"]);
    let mut plot: Option<Plot> = None;
    for s in region.iter().flat_map(|r| r.all("series")).take(4096) {
        if matches!(s.attr("hidden").as_deref(), Some("1" | "true")) {
            continue;
        }
        let name = s.attr("layoutId").unwrap_or_else(|| "chartex".into());
        if name == "paretoLine" {
            if let Some(Plot {
                kind: PlotKind::Special(special),
                ..
            }) = &mut plot
                && let SpecialKind::Histogram(bins) = &special.kind
            {
                special.kind = SpecialKind::Pareto(bins.clone());
            }
            continue;
        }
        if plot.is_none() {
            plot = Some(Plot {
                kind: read_kind(&name, s),
                ..Plot::default()
            });
        }
        let id = s.val("dataId");
        let source = data.iter().find(|d| d.attr("id") == id);
        let series = &mut plot.get_or_insert_default().series;
        let mut new = read_series(s, source.copied(), &mut budget);
        new.index = series.len();
        series.push(new);
    }
    let area = chart.child("plotArea");
    for (i, a) in area.iter().flat_map(|a| a.all("axis")).take(16).enumerate() {
        out.axes.push(read_axis(a, i));
        let gap = a.child("catScaling").and_then(|c| c.attr("gapWidth"));
        if let Some(PlotKind::Special(special)) = plot.as_mut().map(|p| &mut p.kind)
            && let Some(gap) = gap.and_then(|g| number(&g))
        {
            special.gap = gap.clamp(0.0, 5.0) as f32;
        }
    }
    if let Some(p) = &mut plot {
        p.axes = out.axes.iter().map(|a| a.id.clone()).collect();
    }
    out.plots.extend(plot);
    out.plot_shape = area.map(read::shape).unwrap_or_default();
    out.title = chart.child("title").map(read_title);
    out.legend = chart.child("legend").map(|n| Legend {
        position: match n.attr("pos").as_deref() {
            Some("l") => LegendPosition::Left,
            Some("b") => LegendPosition::Bottom,
            Some("r") => LegendPosition::Right,
            _ => LegendPosition::Top,
        },
        overlay: on(Some(n), "overlay").unwrap_or(false),
        style: read::text_style(n.child("txPr")),
        ..Legend::default()
    });
    out
}

fn read_kind(name: &str, s: &Node) -> PlotKind {
    let more = s.child("layoutPr");
    let bins = || {
        let Some(b) = more.and_then(|m| m.child("binning")) else {
            return Bins {
                rule: match more.and_then(|m| m.child("aggregation")) {
                    Some(_) => BinRule::Names,
                    None => BinRule::Auto,
                },
                ..Bins::default()
            };
        };
        let edge = |name| b.attr(name).and_then(|v| number(&v));
        let width = b.num("binSize").filter(|w| *w > 0.0);
        let count = b.num("binCount").filter(|c| *c >= 1.0);
        Bins {
            rule: match (width, count) {
                (Some(w), _) => BinRule::Width(w),
                (_, Some(c)) => BinRule::Count(c.min(1000.0) as u32),
                _ => BinRule::Auto,
            },
            below: edge("underflow"),
            above: edge("overflow"),
            closed_left: b.attr("intervalClosed").as_deref() == Some("l"),
        }
    };
    let shown = more.and_then(|m| m.child("visibility"));
    let kind = match name {
        "clusteredColumn" => SpecialKind::Histogram(bins()),
        "boxWhisker" => {
            let usual = Boxes::default();
            let method = more.and_then(|m| m.child("statistics"));
            let method = method.and_then(|s| s.attr("quartileMethod"));
            SpecialKind::Boxes(Boxes {
                mean_line: on(shown, "meanLine").unwrap_or(usual.mean_line),
                mean_mark: on(shown, "meanMarker").unwrap_or(usual.mean_mark),
                inner_points: on(shown, "nonoutliers").unwrap_or(usual.inner_points),
                outliers: on(shown, "outliers").unwrap_or(usual.outliers),
                inclusive: method.as_deref() == Some("inclusive"),
            })
        }
        "waterfall" => {
            let totals = more.and_then(|m| m.child("subtotals"));
            let totals = totals.iter().flat_map(|t| t.all("idx"));
            let totals = totals.filter_map(|i| i.attr("val")?.trim().parse().ok());
            SpecialKind::Waterfall {
                totals: totals.filter(|i| *i < MAX_POINTS).take(10_000).collect(),
                lines: on(shown, "connectorLines").unwrap_or(true),
            }
        }
        "funnel" => SpecialKind::Funnel,
        "treemap" => SpecialKind::Treemap {
            heads: match more.and_then(|m| m.val("parentLabelLayout")).as_deref() {
                Some("banner") => Heads::Banner,
                Some("none") => Heads::None,
                _ => Heads::Over,
            },
        },
        "sunburst" => SpecialKind::Sunburst,
        // Maps need shapes of countries.
        _ => return PlotKind::Unsupported(name.to_owned()),
    };
    PlotKind::Special(Special { kind, gap: 0.0 })
}

fn read_series(s: &Node, source: Option<&Node>, budget: &mut usize) -> Series {
    let mut out = Series {
        name: s.path(&["tx", "txData"]).map(text_data),
        shape: read::shape(s),
        ..Series::default()
    };
    for p in s.all("dataPt").take(MAX_POINTS) {
        let i = p.attr("idx").and_then(|i| i.trim().parse::<usize>().ok());
        if let Some(i) = i.filter(|i| *i < MAX_POINTS) {
            let shape = read::shape(p);
            out.points.insert(
                i,
                PointStyle {
                    shape,
                    ..PointStyle::default()
                },
            );
        }
    }
    out.labels = s.child("dataLabels").map(|l| {
        let shown = l.child("visibility");
        Labels {
            value: on(shown, "value").unwrap_or(false),
            category: on(shown, "categoryName").unwrap_or(false),
            series: on(shown, "seriesName").unwrap_or(false),
            separator: l.child("separator").map(|s| s.text.clone()),
            position: match l.attr("pos").as_deref() {
                Some("ctr") => Some(LabelPosition::Center),
                Some("inEnd") => Some(LabelPosition::InsideEnd),
                Some("inBase") => Some(LabelPosition::InsideBase),
                Some("outEnd") => Some(LabelPosition::OutsideEnd),
                _ => None,
            },
            format: own_format(l),
            style: read::text_style(l.child("txPr")),
            ..Labels::default()
        }
    });
    for d in source.iter().flat_map(|d| &d.children) {
        let kind = d.attr("type");
        match (d.name, kind.as_deref()) {
            ("strDim" | "numDim", Some("cat")) => {
                out.categories = Some(read_data(d, d.name == "numDim", budget));
            }
            ("numDim", Some("val" | "size" | "y")) => out.values = read_data(d, true, budget),
            _ => {}
        }
    }
    out
}

fn own_format(n: &Node) -> Option<String> {
    let f = n.child("numFmt")?;
    match f.attr("sourceLinked").as_deref() {
        Some("1" | "true") => None,
        _ => f.attr("formatCode"),
    }
}

/// `cx:txData`: a formula, a text, or both.
fn text_data(n: &Node) -> TextSource {
    TextSource {
        formula: read::formula(n),
        text: n.child("v").map(|v| v.text.clone()).unwrap_or_default(),
    }
}

fn read_data(n: &Node, numeric: bool, budget: &mut usize) -> Data {
    let mut levels: Vec<Vec<Cell>> = Vec::new();
    let mut format = None;
    for l in n.all("lvl").take(MAX_LEVELS) {
        let index = |p: &Node| p.attr("idx")?.trim().parse::<usize>().ok();
        let last = l.all("pt").filter_map(index).max().map_or(0, |i| i + 1);
        let stated = l.attr("ptCount").and_then(|c| c.trim().parse().ok());
        // A long count with few points is a whole column.
        let stated = stated.filter(|c: &usize| *c <= 4096).unwrap_or(0);
        let len = last.max(stated).min(*budget).min(MAX_POINTS);
        *budget -= len;
        let mut cells = vec![Cell::Empty; len];
        for p in l.all("pt") {
            if let Some(cell) = index(p).and_then(|i| cells.get_mut(i)) {
                *cell = match numeric {
                    true => number(&p.text).map_or(Cell::Empty, Cell::Number),
                    false => Cell::Text(p.text.clone()),
                };
            }
        }
        format = format.or(l.attr("formatCode"));
        levels.push(cells);
    }
    let stated = !levels.is_empty();
    let mut levels = levels.into_iter();
    let cells = levels.next().unwrap_or_default();
    // The file has the innermost level first.
    let mut outer: Vec<_> = levels.collect();
    outer.reverse();
    Data {
        formula: read::formula(n),
        cells,
        format,
        levels: if stated { outer.len() + 1 } else { 0 },
        outer,
    }
}

fn read_title(n: &Node) -> Title {
    let rich = n.path(&["tx", "rich"]);
    let own = n.path(&["tx", "txData"]).map(text_data);
    let own = own.or_else(|| {
        Some(TextSource {
            formula: None,
            text: read::rich_text(rich?),
        })
    });
    Title {
        text: own.filter(|t| t.formula.is_some() || !t.text.is_empty()),
        style: read::text_style(rich.or_else(|| n.child("txPr"))),
        overlay: on(Some(n), "overlay").unwrap_or(false),
        layout: ManualLayout::default(),
    }
}

fn read_axis(n: &Node, i: usize) -> Axis {
    let scale = n.child("valScaling");
    let limit = |name| scale.and_then(|s| number(&s.attr(name)?));
    let tick = |name| match n.child(name).and_then(|t| t.attr("type")).as_deref() {
        Some("in") => TickMark::Inside,
        Some("out") => TickMark::Outside,
        Some("cross") => TickMark::Cross,
        _ => TickMark::None,
    };
    Axis {
        id: n.attr("id").unwrap_or_else(|| i.to_string()),
        kind: match scale {
            Some(_) => AxisKind::Value,
            None => AxisKind::Category,
        },
        deleted: on(Some(n), "hidden").unwrap_or(false),
        title: n.child("title").map(read_title),
        min: limit("min"),
        max: limit("max"),
        major_unit: limit("majorUnit"),
        minor_unit: limit("minorUnit"),
        format: own_format(n),
        format_linked: own_format(n).is_none(),
        major_gridlines: n.child("majorGridlines").map(read::shape),
        minor_gridlines: n.child("minorGridlines").map(read::shape),
        major_ticks: tick("majorTickMarks"),
        labels: match n.child("tickLabels") {
            Some(_) => TickLabels::NextToAxis,
            None => TickLabels::None,
        },
        crosses: match i {
            2 => Crossing::Max,
            _ => Crossing::Auto,
        },
        shape: read::shape(n),
        style: read::text_style(n.child("txPr")),
        ..Axis::default()
    }
}

const ROOT: &str = "<cx:chartSpace xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:cx=\"http://schemas.microsoft.com/office/drawing/2014/chartex\">";

/// The part of a chart of these types.
pub(crate) fn write_part(c: &Chart) -> String {
    let mut data = String::new();
    let mut series = String::new();
    let mut axes = String::new();
    let special = c.plots.iter().find_map(|p| match &p.kind {
        PlotKind::Special(s) => Some((s, p)),
        _ => None,
    });
    if let Some((special, plot)) = special {
        for (i, s) in plot.series.iter().enumerate() {
            data += &data_xml(i, s, &special.kind);
            series += &series_xml(i, s, plot, special);
        }
        if !matches!(
            special.kind,
            SpecialKind::Treemap { .. } | SpecialKind::Sunburst
        ) {
            let ids = &plot.axes;
            let used = c.axes.iter().filter(|a| ids.contains(&a.id));
            for (i, a) in used.enumerate() {
                axes += &axis_xml(i, a, special.gap);
            }
        }
    }
    let mut out = format!(
        "{}{ROOT}<cx:chartData>{data}</cx:chartData><cx:chart>",
        crate::write::HEAD
    );
    if let Some(t) = &c.title {
        out += &title_xml(t, " pos=\"t\" align=\"ctr\"");
    }
    let area = cx(&shape_xml(&c.plot_shape));
    let _ = write!(
        out,
        "<cx:plotArea><cx:plotAreaRegion>{series}</cx:plotAreaRegion>{axes}{area}</cx:plotArea>"
    );
    if let Some(l) = &c.legend {
        let pos = match l.position {
            LegendPosition::Left => "l",
            LegendPosition::Bottom => "b",
            LegendPosition::Right | LegendPosition::TopRight => "r",
            LegendPosition::Top => "t",
        };
        let _ = write!(
            out,
            "<cx:legend pos=\"{pos}\" align=\"ctr\" overlay=\"{}\">{}</cx:legend>",
            u8::from(l.overlay),
            text_xml(&l.style)
        );
    }
    let (shape, text) = (cx(&shape_xml(&c.shape)), text_xml(&c.style));
    out + "</cx:chart>" + &shape + &text + "</cx:chartSpace>"
}

/// What the other format calls `c:`.
fn cx(xml: &str) -> String {
    xml.replace("<c:", "<cx:").replace("</c:", "</cx:")
}

fn text_xml(s: &TextStyle) -> String {
    if *s == TextStyle::default() {
        return String::new();
    }
    format!(
        "<cx:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr>{}</a:pPr><a:endParaRPr lang=\"en-US\"/></a:p></cx:txPr>",
        run_props("defRPr", s)
    )
}

fn title_xml(t: &Title, place: &str) -> String {
    let text = match &t.text {
        Some(s) => {
            let formula = s.formula.as_ref();
            let formula = formula.map_or(String::new(), |f| format!("<cx:f>{}</cx:f>", escape(f)));
            match formula.is_empty() {
                true => cx(&format!(
                    "<cx:tx>{}</cx:tx>",
                    crate::write::rich(&s.text, &t.style)
                )),
                false => format!(
                    "<cx:tx><cx:txData>{formula}<cx:v>{}</cx:v></cx:txData></cx:tx>{}",
                    escape(&s.text),
                    text_xml(&t.style)
                ),
            }
        }
        None => text_xml(&t.style),
    };
    let over = u8::from(t.overlay);
    format!("<cx:title{place} overlay=\"{over}\">{text}</cx:title>").replace(
        " overlay=\"0\">",
        if place.is_empty() {
            ">"
        } else {
            " overlay=\"0\">"
        },
    )
}

fn data_xml(i: usize, s: &Series, kind: &SpecialKind) -> String {
    let mut out = format!("<cx:data id=\"{i}\">");
    let names = !matches!(
        kind,
        SpecialKind::Histogram(b) | SpecialKind::Pareto(b) if b.rule != BinRule::Names
    );
    if let Some(d) = s.categories.as_ref().filter(|_| names) {
        out += &dimension("strDim", "cat", d);
    }
    let size = matches!(kind, SpecialKind::Treemap { .. } | SpecialKind::Sunburst);
    out += &dimension("numDim", if size { "size" } else { "val" }, &s.values);
    out + "</cx:data>"
}

fn dimension(element: &str, kind: &str, d: &Data) -> String {
    let mut out = format!("<cx:{element} type=\"{kind}\">");
    if let Some(f) = &d.formula {
        let _ = write!(out, "<cx:f>{}</cx:f>", escape(f));
    }
    // Without them the cells are asked.
    let left_out = d.formula.is_some() && d.cells.is_empty();
    let levels = std::iter::once(&d.cells).chain(d.outer.iter().rev());
    for level in levels.filter(|_| !left_out) {
        let _ = write!(out, "<cx:lvl ptCount=\"{}\"", level.len());
        if element == "numDim" {
            let code = d.format.as_deref().unwrap_or("General");
            let _ = write!(out, " formatCode=\"{}\"", escape(code));
        }
        out.push('>');
        for (i, c) in level.iter().enumerate() {
            let text = match c {
                Cell::Number(v) if v.is_finite() => num(*v),
                Cell::Text(t) if element == "strDim" => escape(t),
                _ => continue,
            };
            let _ = write!(out, "<cx:pt idx=\"{i}\">{text}</cx:pt>");
        }
        out += "</cx:lvl>";
    }
    out + &format!("</cx:{element}>")
}

/// A name for a series that no other has, the same each time.
fn unique_id(i: usize) -> String {
    format!("{{00000000-4E58-4953-8000-{i:012X}}}")
}

fn series_xml(i: usize, s: &Series, plot: &Plot, special: &Special) -> String {
    let layout = match special.kind {
        SpecialKind::Histogram(_) | SpecialKind::Pareto(_) => "clusteredColumn",
        SpecialKind::Boxes(_) => "boxWhisker",
        SpecialKind::Waterfall { .. } => "waterfall",
        SpecialKind::Funnel => "funnel",
        SpecialKind::Treemap { .. } => "treemap",
        SpecialKind::Sunburst => "sunburst",
    };
    let mut out = format!(
        "<cx:series layoutId=\"{layout}\" uniqueId=\"{}\">",
        unique_id(i)
    );
    if let Some(n) = &s.name {
        let f = n.formula.as_ref();
        let f = f.map_or(String::new(), |f| format!("<cx:f>{}</cx:f>", escape(f)));
        let _ = write!(
            out,
            "<cx:tx><cx:txData>{f}<cx:v>{}</cx:v></cx:txData></cx:tx>",
            escape(&n.text)
        );
    }
    out += &cx(&shape_xml(&s.shape));
    for (i, p) in &s.points {
        let shape = cx(&shape_xml(&p.shape));
        if !shape.is_empty() {
            let _ = write!(out, "<cx:dataPt idx=\"{i}\">{shape}</cx:dataPt>");
        }
    }
    if let Some(l) = s.labels.as_ref().or(plot.labels.as_ref()) {
        out += &labels_xml(l, &special.kind);
    }
    let _ = write!(out, "<cx:dataId val=\"{i}\"/>");
    let more = more_xml(&special.kind);
    if !more.is_empty() {
        let _ = write!(out, "<cx:layoutPr>{more}</cx:layoutPr>");
    }
    if let SpecialKind::Pareto(_) = special.kind {
        out += "<cx:axisId val=\"1\"/></cx:series>";
        let _ = write!(
            out,
            "<cx:series layoutId=\"paretoLine\" ownerIdx=\"{}\" uniqueId=\"{}\"><cx:axisId val=\"2\"/>",
            2 * i,
            unique_id(i + 0x1000)
        );
    }
    out + "</cx:series>"
}

fn labels_xml(l: &Labels, kind: &SpecialKind) -> String {
    let pos = match (kind, l.position) {
        (SpecialKind::Treemap { .. }, _) => " pos=\"inEnd\"",
        (SpecialKind::Sunburst | SpecialKind::Funnel, _) => " pos=\"ctr\"",
        (SpecialKind::Boxes(_), _) => " pos=\"r\"",
        (_, Some(LabelPosition::Center)) => " pos=\"ctr\"",
        (_, Some(LabelPosition::InsideEnd)) => " pos=\"inEnd\"",
        (_, Some(LabelPosition::InsideBase)) => " pos=\"inBase\"",
        _ => " pos=\"outEnd\"",
    };
    let format = l.format.as_ref().map_or(String::new(), |f| {
        format!(
            "<cx:numFmt formatCode=\"{}\" sourceLinked=\"0\"/>",
            escape(f)
        )
    });
    let on = u8::from;
    let mut out = format!(
        "<cx:dataLabels{pos}>{format}{}<cx:visibility seriesName=\"{}\" categoryName=\"{}\" value=\"{}\"/>",
        text_xml(&l.style),
        on(l.series),
        on(l.category),
        on(l.value)
    );
    if let Some(s) = &l.separator {
        let _ = write!(out, "<cx:separator>{}</cx:separator>", escape(s));
    }
    out + "</cx:dataLabels>"
}

/// The children of `cx:layoutPr`.
fn more_xml(kind: &SpecialKind) -> String {
    let on = u8::from;
    match kind {
        SpecialKind::Histogram(b) | SpecialKind::Pareto(b) => {
            if b.rule == BinRule::Names {
                return "<cx:aggregation/>".into();
            }
            let closed = if b.closed_left { "l" } else { "r" };
            let mut out = format!("<cx:binning intervalClosed=\"{closed}\"");
            for (name, v) in [("underflow", b.below), ("overflow", b.above)] {
                if let Some(v) = v {
                    let _ = write!(out, " {name}=\"{}\"", num(v));
                }
            }
            match b.rule {
                BinRule::Width(w) => {
                    let _ = write!(out, "><cx:binSize val=\"{}\"/></cx:binning>", num(w));
                }
                BinRule::Count(n) => {
                    let _ = write!(out, "><cx:binCount val=\"{n}\"/></cx:binning>");
                }
                _ => out += "/>",
            }
            out
        }
        SpecialKind::Boxes(b) => format!(
            "<cx:visibility meanLine=\"{}\" meanMarker=\"{}\" nonoutliers=\"{}\" outliers=\"{}\"/><cx:statistics quartileMethod=\"{}\"/>",
            on(b.mean_line),
            on(b.mean_mark),
            on(b.inner_points),
            on(b.outliers),
            if b.inclusive {
                "inclusive"
            } else {
                "exclusive"
            }
        ),
        SpecialKind::Waterfall { totals, lines } => {
            let mut out = format!("<cx:visibility connectorLines=\"{}\"/>", on(*lines));
            if totals.is_empty() {
                return out + "<cx:subtotals/>";
            }
            out += "<cx:subtotals>";
            for i in totals {
                let _ = write!(out, "<cx:idx val=\"{i}\"/>");
            }
            out + "</cx:subtotals>"
        }
        SpecialKind::Treemap { heads } => {
            let heads = match heads {
                Heads::None => "none",
                Heads::Over => "overlapping",
                Heads::Banner => "banner",
            };
            format!("<cx:parentLabelLayout val=\"{heads}\"/>")
        }
        SpecialKind::Funnel | SpecialKind::Sunburst => String::new(),
    }
}

fn axis_xml(i: usize, a: &Axis, gap: f32) -> String {
    let hidden = if a.deleted { " hidden=\"1\"" } else { "" };
    let mut out = format!("<cx:axis id=\"{i}\"{hidden}>");
    if a.kind == AxisKind::Value {
        out += "<cx:valScaling";
        let shares = i == 2;
        let limits = [
            ("max", a.max.or(shares.then_some(1.0))),
            ("min", a.min.or(shares.then_some(0.0))),
            ("majorUnit", a.major_unit),
            ("minorUnit", a.minor_unit),
        ];
        for (name, v) in limits {
            if let Some(v) = v {
                let _ = write!(out, " {name}=\"{}\"", num(v));
            }
        }
        out += "/>";
    } else {
        let _ = write!(out, "<cx:catScaling gapWidth=\"{gap}\"/>");
    }
    if let Some(t) = &a.title {
        out += &title_xml(t, "");
    }
    if i == 2 {
        out += "<cx:units unit=\"percentage\"/>";
    }
    for (name, lines) in [
        ("majorGridlines", &a.major_gridlines),
        ("minorGridlines", &a.minor_gridlines),
    ] {
        if let Some(shape) = lines {
            let _ = write!(out, "<cx:{name}>{}</cx:{name}>", cx(&shape_xml(shape)));
        }
    }
    let tick = match a.major_ticks {
        TickMark::None => "",
        TickMark::Outside => "out",
        TickMark::Inside => "in",
        TickMark::Cross => "cross",
    };
    if !tick.is_empty() {
        let _ = write!(out, "<cx:majorTickMarks type=\"{tick}\"/>");
    }
    if a.labels != TickLabels::None {
        out += "<cx:tickLabels/>";
    }
    if let Some(f) = a.format.as_ref().filter(|_| !a.format_linked) {
        let _ = write!(
            out,
            "<cx:numFmt formatCode=\"{}\" sourceLinked=\"0\"/>",
            escape(f)
        );
    }
    out + &cx(&shape_xml(&a.shape)) + &text_xml(&a.style) + "</cx:axis>"
}
