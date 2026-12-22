//! Sparklines, which stand in the extension list of a worksheet.

use std::collections::HashSet;

use ed_model::sheet::{
    MAX_SPARK_WEIGHT, Spark, SparkBlanks, SparkColors, SparkEnd, SparkGroup, SparkKind, SparkMarks,
};

use crate::Error;
use crate::parts::is_true;
use crate::refs;
use crate::rules::{X14, XM};
use crate::styles::Palette;
use crate::xml::{self, Node, escape_text};

/// The groups in the extension list `list`.
pub(crate) fn read(
    text: &str,
    list: Option<&Node>,
    palette: &Palette,
    part: &str,
) -> Result<Vec<SparkGroup>, Error> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for ext in list.map_or(Ok(Vec::new()), |n| xml::children(text, n, part))? {
        for holder in xml::children(text, &ext, part)? {
            if holder.local != "sparklineGroups" {
                continue;
            }
            for node in xml::children(text, &holder, part)? {
                let mut group = read_group(text, &node, palette, part)?;
                group.sparks.retain(|s| seen.insert(s.at));
                if !group.sparks.is_empty() {
                    out.push(group);
                }
            }
        }
    }
    Ok(out)
}

fn read_group(text: &str, node: &Node, palette: &Palette, part: &str) -> Result<SparkGroup, Error> {
    let attrs = xml::tag_attrs(node.tag(text), part)?;
    let get = |name| xml::get(&attrs, name);
    let on = |name| is_true(get(name));
    let number = |name| {
        let n = get(name).and_then(|v| v.trim().parse::<f64>().ok());
        n.filter(|n| n.is_finite())
    };
    let end = |kind, value| match get(kind) {
        Some("group") => SparkEnd::Shared,
        Some("custom") => number(value).map_or(SparkEnd::Own, SparkEnd::At),
        _ => SparkEnd::Own,
    };
    let kind = match get("type") {
        Some("column") => SparkKind::Column,
        Some("stacked") => SparkKind::WinLoss,
        _ => SparkKind::Line,
    };
    let mut group = SparkGroup {
        marks: SparkMarks {
            high: on("high"),
            low: on("low"),
            first: on("first"),
            last: on("last"),
            negative: on("negative"),
            all: on("markers"),
        },
        weight: number("lineWeight")
            .unwrap_or(0.75)
            .clamp(0.0, MAX_SPARK_WEIGHT),
        blanks: match get("displayEmptyCellsAs") {
            Some("gap") => SparkBlanks::Gap,
            Some("span") => SparkBlanks::Joined,
            _ => SparkBlanks::Zero,
        },
        show_hidden: on("displayHidden"),
        axis: on("displayXAxis"),
        right_to_left: on("rightToLeft"),
        min: end("minAxisType", "manualMin"),
        max: end("maxAxisType", "manualMax"),
        ..SparkGroup::new(kind, Vec::new())
    };
    for n in xml::children(text, node, part)? {
        let colors = &mut group.colors;
        let slot = match n.local.as_str() {
            "colorSeries" => &mut colors.series,
            "colorNegative" => &mut colors.negative,
            "colorAxis" => &mut colors.axis,
            "colorMarkers" => &mut colors.markers,
            "colorFirst" => &mut colors.first,
            "colorLast" => &mut colors.last,
            "colorHigh" => &mut colors.high,
            "colorLow" => &mut colors.low,
            "f" => {
                let dates = xml::element_text(text, &n, part)?;
                group.dates = Some(dates).filter(|d| on("dateAxis") && !d.is_empty());
                continue;
            }
            "sparklines" => {
                for s in xml::children(text, &n, part)? {
                    group.sparks.extend(read_spark(text, &s, part)?);
                }
                continue;
            }
            _ => continue,
        };
        if let Some(color) = palette.color(&xml::tag_attrs(n.tag(text), part)?) {
            *slot = color;
        }
    }
    Ok(group)
}

fn read_spark(text: &str, node: &Node, part: &str) -> Result<Option<Spark>, Error> {
    let (mut source, mut at) = (String::new(), None);
    for n in xml::children(text, node, part)? {
        match n.local.as_str() {
            "f" => source = xml::element_text(text, &n, part)?,
            "sqref" => at = refs::parse_cell(xml::element_text(text, &n, part)?.trim()),
            _ => {}
        }
    }
    Ok(at.map(|at| Spark { at, source }))
}

/// The groups as they stand in the `sparklineGroups` element.
pub(crate) fn groups_xml(groups: &[SparkGroup]) -> String {
    groups.iter().map(group_xml).collect()
}

fn group_xml(g: &SparkGroup) -> String {
    let mut out = format!("<x14:sparklineGroup xmlns:x14=\"{X14}\" xmlns:xm=\"{XM}\"");
    for (name, end) in [("manualMax", g.max), ("manualMin", g.min)] {
        if let SparkEnd::At(v) = end {
            out += &format!(" {name}=\"{}\"", xml::number(v));
        }
    }
    if g.weight != 0.75 {
        out += &format!(" lineWeight=\"{}\"", xml::number(g.weight));
    }
    match g.kind {
        SparkKind::Line => {}
        SparkKind::Column => out += " type=\"column\"",
        SparkKind::WinLoss => out += " type=\"stacked\"",
    }
    if g.dates.is_some() {
        out += " dateAxis=\"1\"";
    }
    match g.blanks {
        SparkBlanks::Gap => out += " displayEmptyCellsAs=\"gap\"",
        SparkBlanks::Joined => out += " displayEmptyCellsAs=\"span\"",
        SparkBlanks::Zero => {}
    }
    for (name, on) in [
        ("markers", g.marks.all),
        ("high", g.marks.high),
        ("low", g.marks.low),
        ("first", g.marks.first),
        ("last", g.marks.last),
        ("negative", g.marks.negative),
        ("displayXAxis", g.axis),
        ("displayHidden", g.show_hidden),
    ] {
        if on {
            out += &format!(" {name}=\"1\"");
        }
    }
    for (name, end) in [("minAxisType", g.min), ("maxAxisType", g.max)] {
        match end {
            SparkEnd::Own => {}
            SparkEnd::Shared => out += &format!(" {name}=\"group\""),
            SparkEnd::At(_) => out += &format!(" {name}=\"custom\""),
        }
    }
    if g.right_to_left {
        out += " rightToLeft=\"1\"";
    }
    out += ">";
    let SparkColors {
        series,
        negative,
        axis,
        markers,
        first,
        last,
        high,
        low,
    } = g.colors;
    for (name, color) in [
        ("Series", series),
        ("Negative", negative),
        ("Axis", axis),
        ("Markers", markers),
        ("First", first),
        ("Last", last),
        ("High", high),
        ("Low", low),
    ] {
        let color = color & 0xFFFFFF;
        out += &format!("<x14:color{name} rgb=\"FF{color:06X}\"/>");
    }
    let formula = |f: &str| format!("<xm:f>{}</xm:f>", escape_text(f));
    if let Some(dates) = &g.dates {
        out += &formula(dates);
    }
    out += "<x14:sparklines>";
    for s in &g.sparks {
        out += "<x14:sparkline>";
        // Its cells may be gone.
        if !s.source.is_empty() && !s.source.contains("#REF!") {
            out += &formula(&s.source);
        }
        out += &format!(
            "<xm:sqref>{}</xm:sqref></x14:sparkline>",
            refs::cell_name(s.at)
        );
    }
    out + "</x14:sparklines></x14:sparklineGroup>"
}
