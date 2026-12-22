//! The parts behind a slide's charts: the chart itself and the workbook its
//! numbers are in.

use std::collections::{HashMap, HashSet};

use ed_model::slides::{ChartPart, Shape, ShapeId, Slide};
use ed_opc::{Package, Relationship, resolve_target};

use crate::shapes::chart_id;
use crate::write::{relative, unused_name};
use crate::xml::{self, Tree};
use crate::{Error, REL_BASE};

const CHART_CT: &str = "application/vnd.openxmlformats-officedocument.drawingml.chart+xml";
const BOOK_CT: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// The part of a relationship inside the package.
fn target(package: &Package, from: &str, r: &Relationship) -> Option<String> {
    let t = (!r.external).then(|| resolve_target(Some(from), &r.target).ok())??;
    package.part(&t).is_some().then_some(t)
}

/// The workbook of the chart in `part`: its relationship and where it is.
fn book_of(package: &Package, part: &str) -> Option<(String, Option<String>)> {
    let rels = package.relationships(Some(part)).ok()?;
    let r = rels
        .iter()
        .find(|r| r.rel_type.ends_with("/package") || r.rel_type.ends_with("/oleObject"))?;
    Some((r.id.clone(), target(package, part, r)))
}

/// The bytes of the workbook of the chart in `part`, if it is one Nexis can
/// open.
pub(crate) fn data(package: &Package, part: &str) -> Option<ChartPart> {
    let book = book_of(package, part)?.1?;
    let bytes = package.part(&book)?;
    // Every .xlsx file is a zip archive; older ones are not.
    let zip = bytes.starts_with(b"PK");
    zip.then(|| ChartPart(bytes.into()))
}

/// Writes the charts of `slide`, which goes into `part`, and gives the
/// relationships of those whose markup has to name another one. `before` is
/// the slide as read; `copy` says that all parts of `part` are its own.
pub(crate) fn write(
    package: &mut Package,
    part: &str,
    before: Option<&Slide>,
    slide: &Slide,
    copy: bool,
) -> Result<HashMap<ShapeId, String>, Error> {
    let mut all: Vec<(&Shape, &ChartPart)> = Vec::new();
    let mut found = Vec::new();
    for s in &slide.shapes {
        gather(s, &mut found);
    }
    for s in found {
        if let Some(c) = &s.chart {
            all.push((s, c));
        }
    }
    let mut out = HashMap::new();
    if all.is_empty() {
        return Ok(out);
    }
    let mut own: HashSet<ShapeId> = HashSet::new();
    for s in before.iter().flat_map(|b| &b.shapes) {
        s.visit(&mut |s| {
            if s.chart.is_some() {
                own.insert(s.id);
            }
        });
    }
    let rels = package.relationships(Some(part))?;
    let place = |package: &Package, s: &Shape| {
        let id = chart_id(s)?;
        let r = rels.iter().find(|r| r.id == id)?;
        r.rel_type
            .ends_with("/chart")
            .then(|| target(package, part, r))?
    };
    // Charts that are as they were keep their parts, before any other may
    // take them.
    let mut taken: HashSet<String> = HashSet::new();
    let mut rest = Vec::new();
    for (s, chart) in all {
        match place(package, s) {
            Some(t) if package.part(&t) == Some(&*chart.0) && taken.insert(t.clone()) => {
                if let Some(d) = &s.chart_data {
                    set_book(package, &t, d)?;
                }
            }
            t => rest.push((s, chart, t)),
        }
    }
    for (s, chart, t) in rest {
        let t = t.filter(|t| (copy || own.contains(&s.id)) && taken.insert(t.clone()));
        let to = match t {
            Some(t) => t,
            None => {
                let to = unused_name(package, "/ppt/charts/chart1.xml");
                // Taken now, so that its workbook gets a name of its own.
                package.set_part(&to, CHART_CT, chart.0.to_vec())?;
                let id = package.unused_relationship_id(Some(part))?;
                package.add_relationship(
                    Some(part),
                    Relationship {
                        id: id.clone(),
                        rel_type: format!("{REL_BASE}chart"),
                        target: relative(part, &to),
                        external: false,
                    },
                )?;
                taken.insert(to.clone());
                out.insert(s.id, id);
                to
            }
        };
        let book = match &s.chart_data {
            Some(d) => Some(set_book(package, &to, d)?),
            None => book_of(package, &to).map(|b| b.0),
        };
        let bytes = match std::str::from_utf8(&chart.0) {
            Ok(text) => name_book(text, book.as_deref())?.into_bytes(),
            Err(_) => chart.0.to_vec(),
        };
        let kind = package.content_type(&to).unwrap_or(CHART_CT).to_string();
        package.set_part(&to, &kind, bytes)?;
    }
    Ok(out)
}

fn gather<'a>(s: &'a Shape, out: &mut Vec<&'a Shape>) {
    out.push(s);
    for x in s.group.iter().flat_map(|g| &g.shapes) {
        gather(x, out);
    }
}

/// Puts the workbook of the chart in `part` where it belongs; returns its
/// relationship.
fn set_book(package: &mut Package, part: &str, data: &ChartPart) -> Result<String, Error> {
    let old = book_of(package, part);
    if let Some((id, Some(at))) = &old
        && package.content_type(at) == Some(BOOK_CT)
    {
        if package.part(at) != Some(&*data.0) {
            package.set_part(at, BOOK_CT, data.0.to_vec())?;
        }
        return Ok(id.clone());
    }
    if let Some((id, _)) = old {
        package.remove_relationship(Some(part), &id)?;
    }
    let to = unused_name(package, "/ppt/embeddings/Microsoft_Excel_Sheet1.xlsx");
    package.set_part(&to, BOOK_CT, data.0.to_vec())?;
    let id = package.unused_relationship_id(Some(part))?;
    package.add_relationship(
        Some(part),
        Relationship {
            id: id.clone(),
            rel_type: format!("{REL_BASE}package"),
            target: relative(part, &to),
            external: false,
        },
    )?;
    Ok(id)
}

/// The chart naming its workbook by the relationship `id`, or none.
fn name_book(chart: &str, id: Option<&str>) -> Result<String, Error> {
    let root = xml::root(chart, "chart")?;
    let children = xml::children(chart, &root, "chart")?;
    let old = children.iter().find(|c| c.local == "externalData");
    let named = old.and_then(|n| xml::attr(chart, n, "id"));
    if named.as_deref() == id {
        return Ok(chart.to_string());
    }
    let dots = if root.prefix.is_empty() { "" } else { ":" };
    let p = format!("{}{dots}", root.prefix);
    let markup = id.map_or(String::new(), |id| {
        let id = xml::escape_attr(id);
        format!(
            "<{p}externalData xmlns:r=\"{REL_NS}\" r:id=\"{id}\"><{p}autoUpdate val=\"0\"/></{p}externalData>"
        )
    });
    let at = match old {
        Some(n) => n.range(),
        None => {
            let after = ["printSettings", "userShapes", "extLst"];
            let next = children.iter().find(|c| after.contains(&c.local.as_str()));
            let at = next.map_or(root.inner_end, |n| n.start);
            at..at
        }
    };
    Ok(xml::splice(chart, vec![(at, markup)]))
}

/// The markup of a chart's frame with another relationship.
pub(crate) fn set_id(markup: &str, id: &str) -> Result<String, Error> {
    let tree = Tree::parse(markup, 0..markup.len(), "")?;
    let mut edits = Vec::new();
    for n in tree.nodes.iter().filter(|n| n.local == "chart") {
        let attrs = xml::tag_attrs(n.tag(markup), "")?;
        let old = attrs.iter().find(|(k, _)| xml::local_of(k) == "id");
        if let Some((name, _)) = old {
            let change = [(name.clone(), Some(id.to_string()))];
            edits.push((
                n.start..n.tag_end,
                xml::set_attrs(n.tag(markup), &change, "")?,
            ));
        }
    }
    Ok(xml::splice(markup, edits))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_workbook_is_named_where_the_schema_wants_it() {
        let c = "<c:chartSpace xmlns:c=\"c\"><c:chart/><c:printSettings/></c:chartSpace>";
        let with = name_book(c, Some("rId3")).unwrap();
        let data = format!(
            "<c:chart/><c:externalData xmlns:r=\"{REL_NS}\" r:id=\"rId3\"><c:autoUpdate val=\"0\"/></c:externalData><c:printSettings/>"
        );
        assert!(with.contains(&data), "{with}");
        assert_eq!(name_book(&with, Some("rId3")).unwrap(), with);
        assert_eq!(name_book(&with, None).unwrap(), c);
        let bare = name_book("<chartSpace><chart/></chartSpace>", Some("a")).unwrap();
        assert!(bare.ends_with("</externalData></chartSpace>"), "{bare}");
    }
}
