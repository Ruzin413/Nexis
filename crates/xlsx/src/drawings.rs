//! Charts and pictures on a sheet: its drawing part and what that links to.

use ed_model::sheet::{Anchor, CellRef, ChartPart, Corner, DrawingKind, SheetDrawing};
use ed_model::sheet_ops::{MAX_COLS, MAX_ROWS};
use ed_opc::{Package, Relationship};

use crate::links::{self, Links};
use crate::workbook::RELS_NS;
use crate::xml::{self, Node, escape_attr, escape_text};
use crate::{Error, chart_looks, replace, shapes};

const DRAWING_CT: &str = "application/vnd.openxmlformats-officedocument.drawing+xml";
const CHART_CT: &str = "application/vnd.openxmlformats-officedocument.drawingml.chart+xml";
/// Of the types that came later: histogram, waterfall, treemap and others.
const NEWER_CT: &str = "application/vnd.ms-office.chartex+xml";
const NEWER_NS: &str = "http://schemas.microsoft.com/office/drawing/2014/chartex";
const NEWER_REL: &str = "http://schemas.microsoft.com/office/2014/relationships/chartEx";
const MAIN_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const CHART_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";

const EMPTY: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<xdr:wsDr xmlns:xdr=\"http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing\" ",
    "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" ",
    "xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"></xdr:wsDr>"
);

/// The largest length a file can state.
const MAX_LENGTH: i64 = 1 << 40;

/// The drawings of a sheet, the one in front last.
pub(crate) fn read(package: &Package, sheet: &str) -> Result<Vec<SheetDrawing>, Error> {
    let Some((_, part)) = links::linked(package, sheet, "/drawing")? else {
        return Ok(Vec::new());
    };
    let Some(bytes) = package.part(&part) else {
        return Ok(Vec::new());
    };
    let text = xml::utf8(bytes, &part)?;
    let root = xml::root(text, &part)?;
    let rels = package.relationships(Some(&part))?;
    let mut out = Vec::new();
    for (i, node) in xml::children(text, &root, &part)?.iter().enumerate() {
        let node = &anchor_node(text, node, &part)?;
        let Some(anchor) = read_anchor(text, node, &part)? else {
            continue;
        };
        let mut d = SheetDrawing::new("", anchor, DrawingKind::Other);
        d.source = Some(i as u32);
        content(package, &rels, text, &root, node, &part, &mut d)?;
        out.push(d);
    }
    Ok(out)
}

/// The anchor in an `<mc:AlternateContent>`, or the node itself.
fn anchor_node(text: &str, node: &Node, part: &str) -> Result<Node, Error> {
    if node.local == "AlternateContent" {
        for choice in xml::children(text, node, part)? {
            if let Some(n) = xml::children(text, &choice, part)?.into_iter().next() {
                return Ok(n);
            }
        }
    }
    Ok(node.clone())
}

fn number(text: &str, node: &Node, part: &str) -> Result<i64, Error> {
    let t = xml::element_text(text, node, part)?;
    let n: f64 = t.trim().trim_end_matches("emu").parse().unwrap_or(0.0);
    Ok((n as i64).clamp(-MAX_LENGTH, MAX_LENGTH))
}

fn corner(text: &str, node: &Node, part: &str) -> Result<Corner, Error> {
    let mut c = Corner {
        cell: CellRef { row: 0, col: 0 },
        dx: 0,
        dy: 0,
    };
    for n in xml::children(text, node, part)? {
        let v = number(text, &n, part)?;
        match n.local.as_str() {
            "col" => c.cell.col = v.clamp(0, i64::from(MAX_COLS) - 1) as u32,
            "row" => c.cell.row = v.clamp(0, i64::from(MAX_ROWS) - 1) as u32,
            "colOff" => c.dx = v,
            "rowOff" => c.dy = v,
            _ => {}
        }
    }
    Ok(c)
}

fn read_anchor(text: &str, node: &Node, part: &str) -> Result<Option<Anchor>, Error> {
    let (mut from, mut to, mut pos, mut size) = (None, None, (0, 0), (0, 0));
    for n in xml::children(text, node, part)? {
        let pair = |a: &str, b: &str| -> Result<(i64, i64), Error> {
            let attrs = xml::tag_attrs(n.tag(text), part)?;
            let get = |k| {
                let v = xml::get(&attrs, k).and_then(|v| v.trim().parse::<f64>().ok());
                (v.unwrap_or(0.0) as i64).clamp(-MAX_LENGTH, MAX_LENGTH)
            };
            Ok((get(a), get(b)))
        };
        match n.local.as_str() {
            "from" => from = Some(corner(text, &n, part)?),
            "to" => to = Some(corner(text, &n, part)?),
            "pos" => pos = pair("x", "y")?,
            "ext" => size = pair("cx", "cy")?,
            _ => {}
        }
    }
    let (width, height) = (size.0.max(0), size.1.max(0));
    Ok(match (node.local.as_str(), from, to) {
        ("twoCellAnchor", Some(from), Some(to)) => {
            let attrs = xml::tag_attrs(node.tag(text), part)?;
            Some(Anchor::Cells {
                from,
                to,
                sized: !matches!(xml::get(&attrs, "editAs"), Some("oneCell" | "absolute")),
            })
        }
        ("oneCellAnchor", Some(from), _) => Some(Anchor::Cell {
            from,
            width,
            height,
        }),
        ("absoluteAnchor", ..) => Some(Anchor::Sheet {
            x: pos.0,
            y: pos.1,
            width,
            height,
        }),
        _ => None,
    })
}

/// Whether a chart has the format of the later types.
fn is_newer(xml: &str) -> bool {
    let start = xml.find("chartSpace").map_or("", |i| &xml[i..]);
    start
        .split('>')
        .next()
        .is_some_and(|t| t.contains(NEWER_NS))
        && !start.starts_with("chartSpace xmlns:c=")
}

fn chart_type(xml: &str) -> &'static str {
    if is_newer(xml) { NEWER_CT } else { CHART_CT }
}

/// All elements below `node` with one of these names.
fn below(text: &str, node: &Node, part: &str, names: &[&str]) -> Result<Vec<Node>, Error> {
    let mut found = Vec::new();
    let mut queue = xml::children(text, node, part)?;
    while let Some(n) = queue.pop() {
        if names.contains(&n.local.as_str()) {
            found.push(n);
        } else {
            queue.extend(xml::children(text, &n, part)?);
        }
    }
    Ok(found)
}

/// Reads what an anchor holds into `d`.
fn content(
    package: &Package,
    rels: &[Relationship],
    text: &str,
    root: &Node,
    anchor: &Node,
    part: &str,
    d: &mut SheetDrawing,
) -> Result<(), Error> {
    for n in xml::children(text, anchor, part)? {
        // The later charts come with a text for programs that lack them.
        let n = match n.local.as_str() {
            "AlternateContent" => match anchor_node(text, &n, part)? {
                inner if inner.local == "graphicFrame" => inner,
                _ => continue,
            },
            _ => n,
        };
        let shape = matches!(n.local.as_str(), "pic" | "sp" | "cxnSp" | "grpSp");
        if !shape && n.local != "graphicFrame" {
            continue;
        }
        if let Some(p) = below(text, &n, part, &["cNvPr"])?.last() {
            let attrs = xml::tag_attrs(p.tag(text), part)?;
            let get = |name| xml::get(&attrs, name).unwrap_or("");
            d.name = get("name").to_owned();
            d.description = get("descr").to_owned();
            d.hidden = matches!(get("hidden"), "1" | "true");
        }
        let linked = |element: &str, attr: &str| -> Result<Option<String>, Error> {
            let nodes = below(text, &n, part, &[element])?;
            let [node] = nodes.as_slice() else {
                return Ok(None);
            };
            let attrs = xml::tag_attrs(node.tag(text), part)?;
            match xml::get(&attrs, attr) {
                Some(id) => links::by_id(package, part, id),
                None => Ok(None),
            }
        };
        if shape {
            d.kind = shapes::read(package, rels, text, root, &n, part)?;
        } else {
            let Some(chart) = linked("chart", "id")? else {
                continue;
            };
            let known = [Some(CHART_CT), Some(NEWER_CT)].contains(&package.content_type(&chart));
            if let Some(bytes) = package.part(&chart).filter(|_| known) {
                let xml = xml::utf8(bytes, &chart)?;
                let refs = chart_refs(xml, &chart)?.into_iter().map(|r| r.1).collect();
                d.kind = DrawingKind::Chart(ChartPart {
                    xml: xml.into(),
                    refs,
                });
            }
        }
    }
    Ok(())
}

/// The formulas of a chart and where their text is.
pub(crate) fn chart_refs(
    text: &str,
    part: &str,
) -> Result<Vec<(std::ops::Range<usize>, String)>, Error> {
    use quick_xml::events::Event;
    let offset = ed_opc::uncounted_mark(text);
    let mut reader = quick_xml::reader::Reader::from_str(text);
    let mut out = Vec::new();
    let mut inside: Option<(usize, String)> = None;
    loop {
        let before = offset + reader.buffer_position() as usize;
        let event = reader.read_event().map_err(|e| xml::xml_error(part, e))?;
        let after = offset + reader.buffer_position() as usize;
        match &event {
            Event::Start(e) if e.local_name().as_ref() == "f" => {
                inside = Some((after, String::new()))
            }
            Event::End(e) if e.local_name().as_ref() == "f" => {
                out.extend(inside.take().map(|(start, f)| (start..before, f)));
            }
            Event::Eof => return Ok(out),
            _ => {
                if let Some((_, formula)) = inside.as_mut() {
                    xml::push_text(&event, formula, part)?;
                }
            }
        }
    }
}

/// The chart's XML with its references as the model has them.
fn chart_xml(chart: &ChartPart, part: &str) -> Result<String, Error> {
    let old = chart_refs(&chart.xml, part)?;
    let edits = old
        .into_iter()
        .zip(&chart.refs)
        .filter(|((_, was), now)| was != *now)
        .map(|((at, _), now)| (at, escape_text(now)))
        .collect();
    Ok(xml::splice(&chart.xml, edits))
}

fn corner_xml(p: &str, name: &str, c: &Corner) -> String {
    format!(
        "<{p}{name}><{p}col>{}</{p}col><{p}colOff>{}</{p}colOff><{p}row>{}</{p}row><{p}rowOff>{}</{p}rowOff></{p}{name}>",
        c.cell.col, c.dx, c.cell.row, c.dy
    )
}

/// The start of an anchor element up to its content, and its name.
fn anchor_xml(p: &str, anchor: &Anchor) -> (String, &'static str) {
    match anchor {
        Anchor::Cells { from, to, sized } => {
            let edit = if *sized { "" } else { " editAs=\"oneCell\"" };
            let ends = corner_xml(p, "from", from) + &corner_xml(p, "to", to);
            (format!("<{p}twoCellAnchor{edit}>{ends}"), "twoCellAnchor")
        }
        Anchor::Cell {
            from,
            width,
            height,
        } => (
            format!(
                "<{p}oneCellAnchor>{}<{p}ext cx=\"{width}\" cy=\"{height}\"/>",
                corner_xml(p, "from", from)
            ),
            "oneCellAnchor",
        ),
        Anchor::Sheet {
            x,
            y,
            width,
            height,
        } => (
            format!(
                "<{p}absoluteAnchor><{p}pos x=\"{x}\" y=\"{y}\"/><{p}ext cx=\"{width}\" cy=\"{height}\"/>"
            ),
            "absoluteAnchor",
        ),
    }
}

/// An element of the drawing part with another anchor.
fn moved(text: &str, node: &Node, anchor: &Anchor, part: &str) -> Result<String, Error> {
    if node.local == "AlternateContent" {
        let mut edits = Vec::new();
        for choice in xml::children(text, node, part)? {
            for n in xml::children(text, &choice, part)? {
                edits.push((
                    n.start - node.start..n.end - node.start,
                    moved(text, &n, anchor, part)?,
                ));
            }
        }
        return Ok(xml::splice(&text[node.range()], edits));
    }
    let (mut out, name) = anchor_xml(&node.prefix, anchor);
    for n in xml::children(text, node, part)? {
        if !matches!(n.local.as_str(), "from" | "to" | "pos" | "ext") {
            out += &text[n.range()];
        }
    }
    Ok(out + &format!("</{}{name}>", node.prefix))
}

/// Brings the drawing part of a sheet and its charts to what `model` says.
pub(crate) fn write(
    package: &mut Package,
    sheet: &str,
    model: &[SheetDrawing],
    links: &mut Links,
) -> Result<(), Error> {
    let old = read(package, sheet)?;
    if old == model {
        return Ok(());
    }
    let existing = links::linked(package, sheet, "/drawing")?;
    let (part, link) = match existing {
        Some((id, part)) => (part, Some(id)),
        None => {
            let part = links::free_name(package, "/xl/drawings/drawing", ".xml");
            package.set_part(&part, DRAWING_CT, EMPTY)?;
            (part, None)
        }
    };
    let text = match package.part(&part) {
        Some(bytes) => xml::utf8(bytes, &part)?.to_owned(),
        None => EMPTY.to_owned(),
    };
    let root = xml::root(&text, &part)?;
    let nodes = xml::children(&text, &root, &part)?;
    let p = root.prefix.clone();
    let mut body = String::new();
    let mut kept = vec![false; nodes.len()];
    // Elements this program cannot place stay as they are, behind the rest.
    for (i, node) in nodes.iter().enumerate() {
        if !old.iter().any(|d| d.source == Some(i as u32)) {
            kept[i] = true;
            body += &text[node.range()];
        }
    }
    let mut next_id = 1 + highest_id(&text);
    let mut stale = Vec::new();
    for d in model {
        let source = d
            .source
            .and_then(|i| Some((i as usize, old.iter().find(|o| o.source == Some(i))?)))
            .filter(|(i, _)| !kept[*i]);
        if let Some((i, was)) = source {
            kept[i] = true;
            let format = |k: &DrawingKind| match k {
                DrawingKind::Chart(c) => Some(is_newer(&c.xml)),
                _ => None,
            };
            let chart = format(&d.kind).is_some() && format(&d.kind) == format(&was.kind);
            if let (DrawingKind::Chart(new), DrawingKind::Chart(before)) = (&d.kind, &was.kind)
                && chart
                && new != before
                && let Some(file) = chart_part(package, &text, &nodes[i], &part)?
            {
                replace(package, &file, chart_type(&new.xml), chart_xml(new, &file)?)?;
                links.charts.push(file);
            }
            let mut new = if d.kind == was.kind || chart {
                match d.anchor == was.anchor {
                    true => text[nodes[i].range()].to_owned(),
                    false => moved(&text, &nodes[i], &d.anchor, &part)?,
                }
            } else {
                stale.push(i);
                added(package, &part, &p, d, &mut next_id, links)?
            };
            if (&d.name, &d.description, d.hidden) != (&was.name, &was.description, was.hidden) {
                new = named(&new, d, &part)?;
            }
            body += &new;
            continue;
        }
        let new = added(package, &part, &p, d, &mut next_id, links)?;
        body += &named(&new, d, &part)?;
    }
    let gone = (0..nodes.len()).filter(|i| !kept[*i]);
    let mut ids = Vec::new();
    for i in gone.chain(stale) {
        ids.extend(relationship_ids(&text[nodes[i].range()], &part)?);
    }
    let tag = declared(&xml::open_tag(root.tag(&text)), &part)?;
    let new = format!("{}{tag}{body}</{p}{}>", &text[..root.start], root.local);
    // A relationship another drawing shares stays.
    ids.retain(|id| !body.contains(&format!("\"{id}\"")));
    replace(package, &part, DRAWING_CT, new)?;
    links::unlink(package, &part, &ids)?;
    match (body.is_empty(), link) {
        (true, Some(id)) => {
            links::unlink(package, sheet, &[id])?;
            links.push(("drawing", String::new()));
        }
        (true, None) => {
            package.remove_part(&part);
        }
        (false, None) => {
            let id = links::link(package, sheet, &part, "drawing")?;
            links.push((
                "drawing",
                format!("drawing xmlns:r=\"{RELS_NS}\" r:id=\"{id}\""),
            ));
        }
        (false, Some(_)) => {}
    }
    Ok(())
}

fn chart_part(
    package: &Package,
    text: &str,
    node: &Node,
    part: &str,
) -> Result<Option<String>, Error> {
    let node = anchor_node(text, node, part)?;
    for n in below(text, &node, part, &["chart"])? {
        let attrs = xml::tag_attrs(n.tag(text), part)?;
        if let Some(id) = xml::get(&attrs, "id") {
            return links::by_id(package, part, id);
        }
    }
    Ok(None)
}

/// The start tag of the part with the prefixes that shapes count on.
fn declared(tag: &str, part: &str) -> Result<String, Error> {
    let attrs = xml::tag_attrs(tag, part)?;
    let names = [("xmlns:a", MAIN_NS), ("xmlns:r", RELS_NS)];
    let missing: Vec<_> = names
        .iter()
        .filter(|(k, _)| !attrs.iter().any(|a| a.0 == *k))
        .map(|(k, v)| (*k, Some(*v)))
        .collect();
    match missing.is_empty() {
        true => Ok(tag.to_owned()),
        false => xml::set_attrs(tag, &missing, part),
    }
}

/// An anchor whose content has the name, the description and the state of
/// `d`.
fn named(anchor: &str, d: &SheetDrawing, part: &str) -> Result<String, Error> {
    if anchor.is_empty() {
        return Ok(String::new());
    }
    let root = xml::root(anchor, part)?;
    let node = anchor_node(anchor, &root, part)?;
    let mut queue = xml::children(anchor, &node, part)?;
    queue.reverse();
    while let Some(n) = queue.pop() {
        if n.local == "cNvPr" {
            let text = |s: &str| (!s.is_empty()).then(|| s.to_owned());
            let descr = text(&d.description);
            let set = [
                ("name", Some(d.name.as_str())),
                ("descr", descr.as_deref()),
                ("hidden", d.hidden.then_some("1")),
            ];
            let tag = xml::set_attrs(n.tag(anchor), &set, part)?;
            return Ok(xml::splice(anchor, vec![(n.start..n.tag_end, tag)]));
        }
        let mut inner = xml::children(anchor, &n, part)?;
        inner.reverse();
        queue.extend(inner);
    }
    Ok(anchor.to_owned())
}

/// The largest `id` of a drawing in the part.
fn highest_id(text: &str) -> u32 {
    let tags = text.split("cNvPr ").skip(1);
    let ids = tags.filter_map(|t| {
        let (_, v) = t.split_once("id=\"")?;
        v.split_once('"')?.0.parse::<u32>().ok()
    });
    ids.max().unwrap_or(1).min(u32::MAX - 1_000_000)
}

/// The values of all `r:…` attributes in an element.
fn relationship_ids(element: &str, part: &str) -> Result<Vec<String>, Error> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::reader::Reader::from_str(element);
    let mut out = Vec::new();
    loop {
        match reader.read_event().map_err(|e| xml::xml_error(part, e))? {
            Event::Start(e) | Event::Empty(e) => {
                let attrs = xml::attrs(&e, part)?;
                let links = attrs.into_iter().filter(|(k, _)| shapes::is_link(k));
                out.extend(links.map(|(_, v)| v));
            }
            Event::Eof => return Ok(out),
            _ => {}
        }
    }
}

/// The element for a drawing the file does not have, with its parts added.
fn added(
    package: &mut Package,
    part: &str,
    p: &str,
    d: &SheetDrawing,
    next_id: &mut u32,
    links: &mut Links,
) -> Result<String, Error> {
    let id = *next_id;
    *next_id += 1;
    let name = escape_attr(&d.name);
    let a = "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"";
    let content = match &d.kind {
        DrawingKind::Chart(chart) if is_newer(&chart.xml) => {
            let file = links::free_name(package, "/xl/charts/chartEx", ".xml");
            package.set_part(&file, NEWER_CT, chart_xml(chart, &file)?)?;
            chart_looks::add(package, &file)?;
            let rel = links::link(package, part, &file, NEWER_REL)?;
            links.charts.push(file);
            // Funnels came last.
            let (ns, need) = match chart.xml.contains("layoutId=\"funnel\"") {
                true => ("2015/10/21/chartex", "cx2"),
                false => ("2015/9/8/chartex", "cx1"),
            };
            format!(
                "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"><mc:Choice xmlns:{need}=\"http://schemas.microsoft.com/office/drawing/{ns}\" Requires=\"{need}\"><{p}graphicFrame macro=\"\"><{p}nvGraphicFramePr><{p}cNvPr id=\"{id}\" name=\"{name}\"/><{p}cNvGraphicFramePr/></{p}nvGraphicFramePr><{p}xfrm><a:off {a} x=\"0\" y=\"0\"/><a:ext {a} cx=\"0\" cy=\"0\"/></{p}xfrm><a:graphic {a}><a:graphicData uri=\"{NEWER_NS}\"><cx:chart xmlns:cx=\"{NEWER_NS}\" xmlns:r=\"{RELS_NS}\" r:id=\"{rel}\"/></a:graphicData></a:graphic></{p}graphicFrame></mc:Choice><mc:Fallback><{p}sp macro=\"\" textlink=\"\"><{p}nvSpPr><{p}cNvPr id=\"0\" name=\"\"/><{p}cNvSpPr/></{p}nvSpPr><{p}spPr><a:xfrm {a}><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/></a:xfrm><a:prstGeom {a} prst=\"rect\"><a:avLst/></a:prstGeom></{p}spPr><{p}txBody><a:bodyPr {a}/><a:lstStyle {a}/><a:p {a}><a:r><a:rPr lang=\"en-US\"/><a:t>This chart needs a newer version of the program.</a:t></a:r></a:p></{p}txBody></{p}sp></mc:Fallback></mc:AlternateContent>"
            )
        }
        DrawingKind::Chart(chart) => {
            let file = links::free_name(package, "/xl/charts/chart", ".xml");
            package.set_part(&file, CHART_CT, chart_xml(chart, &file)?)?;
            let rel = links::link(package, part, &file, "chart")?;
            links.charts.push(file);
            format!(
                "<{p}graphicFrame macro=\"\"><{p}nvGraphicFramePr><{p}cNvPr id=\"{id}\" name=\"{name}\"/><{p}cNvGraphicFramePr/></{p}nvGraphicFramePr><{p}xfrm><a:off {a} x=\"0\" y=\"0\"/><a:ext {a} cx=\"0\" cy=\"0\"/></{p}xfrm><a:graphic {a}><a:graphicData uri=\"{CHART_NS}\"><c:chart xmlns:c=\"{CHART_NS}\" xmlns:r=\"{RELS_NS}\" r:id=\"{rel}\"/></a:graphicData></a:graphic></{p}graphicFrame>"
            )
        }
        DrawingKind::Picture(bytes) => {
            let Some((ext, kind)) = picture_type(bytes) else {
                return Ok(String::new());
            };
            let file = links::free_name(package, "/xl/media/image", &format!(".{ext}"));
            package.set_part(&file, kind, bytes.to_vec())?;
            let rel = links::link(package, part, &file, "image")?;
            format!(
                "<{p}pic><{p}nvPicPr><{p}cNvPr id=\"{id}\" name=\"{name}\"/><{p}cNvPicPr><a:picLocks {a} noChangeAspect=\"1\"/></{p}cNvPicPr></{p}nvPicPr><{p}blipFill><a:blip {a} xmlns:r=\"{RELS_NS}\" r:embed=\"{rel}\"/><a:stretch {a}><a:fillRect/></a:stretch></{p}blipFill><{p}spPr><a:xfrm {a}><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/></a:xfrm><a:prstGeom {a} prst=\"rect\"><a:avLst/></a:prstGeom></{p}spPr></{p}pic>"
            )
        }
        DrawingKind::Shape(shape) => shapes::write(package, part, p, shape, next_id)?,
        DrawingKind::Other => return Ok(String::new()),
    };
    let (start, element) = anchor_xml(p, &d.anchor);
    Ok(format!("{start}{content}<{p}clientData/></{p}{element}>"))
}

pub(crate) fn picture_type(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    Some(match bytes {
        [0x89, b'P', b'N', b'G', ..] => ("png", "image/png"),
        [0xFF, 0xD8, 0xFF, ..] => ("jpeg", "image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => ("gif", "image/gif"),
        [b'B', b'M', ..] => ("bmp", "image/bmp"),
        _ => return None,
    })
}
