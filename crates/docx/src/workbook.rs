//! The workbook with the numbers of a chart, and what goes with a picture or
//! chart that the document no longer shows.

use std::collections::HashSet;
use std::sync::Arc;

use ed_model::doc::{BOOK_TYPE, Media};
use ed_opc::{Package, Relationship, rels_part_name, resolve_target};

use crate::xml::{self, Node};
use crate::{Error, REL_BASE, REL_NS};

/// The relationship of the chart in `part` to its workbook.
fn link(package: &Package, part: &str) -> Option<Relationship> {
    let rels = package.relationships(Some(part)).ok()?;
    let is =
        |r: &Relationship| r.rel_type.ends_with("/package") || r.rel_type.ends_with("/oleObject");
    rels.into_iter().find(is)
}

/// The workbook of the chart in `part`, if it is one that Nexis can open.
pub(crate) fn read(package: &Package, part: &str) -> Option<Media> {
    let r = link(package, part).filter(|r| !r.external)?;
    let at = resolve_target(Some(part), &r.target).ok()?;
    // Every .xlsx file is a zip archive; older ones are not.
    let bytes = package.part(&at).filter(|b| b.starts_with(b"PK"))?;
    Some(Media {
        content_type: BOOK_TYPE.into(),
        bytes: Arc::from(bytes),
    })
}

/// Gives the chart in `part`, which is in the folder `charts` of `dir`,
/// another workbook. The old one stays for other charts.
pub(crate) fn write(
    package: &mut Package,
    dir: &str,
    part: &str,
    book: &Media,
) -> Result<(), Error> {
    let old = link(package, part);
    let names = (0..).map(|n| match n {
        0 => "Microsoft_Excel_Worksheet.xlsx".to_string(),
        n => format!("Microsoft_Excel_Worksheet{n}.xlsx"),
    });
    let mut free = names.filter(|n| package.part(&format!("{dir}/embeddings/{n}")).is_none());
    let name = free.next().expect("an unused name exists");
    let bytes = book.bytes.to_vec();
    package.set_part(&format!("{dir}/embeddings/{name}"), BOOK_TYPE, bytes)?;
    let id = match old {
        Some(r) => {
            package.remove_relationship(Some(part), &r.id)?;
            r.id
        }
        None => package.unused_relationship_id(Some(part))?,
    };
    let rel = Relationship {
        id: id.clone(),
        rel_type: format!("{REL_BASE}package"),
        target: format!("../embeddings/{name}"),
        external: false,
    };
    package.add_relationship(Some(part), rel)?;
    let chart = xml::utf8(package.part(part).unwrap_or_default(), part)?;
    let new = named(chart, &id, part)?;
    let kind = package.content_type(part).unwrap_or_default().to_string();
    package.set_part(part, &kind, new.into_bytes())?;
    Ok(())
}

/// The chart naming its workbook by the relationship `id`.
fn named(chart: &str, id: &str, part: &str) -> Result<String, Error> {
    let root = xml::root(chart, part)?;
    let children = xml::children(chart, &root, part)?;
    let old = children.iter().find(|c| c.local == "externalData");
    if old.and_then(|n| xml::attr(chart, n, "id")).as_deref() == Some(id) {
        return Ok(chart.to_string());
    }
    let dots = if root.prefix.is_empty() { "" } else { ":" };
    let p = format!("{}{dots}", root.prefix);
    let id = xml::escape_attr(id);
    let new = format!(
        "<{p}externalData xmlns:r=\"{REL_NS}\" r:id=\"{id}\"><{p}autoUpdate val=\"0\"/></{p}externalData>"
    );
    let after = |c: &&Node| ["printSettings", "userShapes", "extLst"].contains(&c.local.as_str());
    let at = match old {
        Some(n) => n.range(),
        None => {
            let next = children.iter().find(after);
            let at = next.map_or(root.inner().end, |n| n.start);
            at..at
        }
    };
    Ok(xml::splice(chart, vec![(at, new)]))
}

/// Removes the pictures, charts and files of `part` that its markup named when it was
/// `old` and does not name now, with the workbooks and styles only they had.
/// What nothing named before is not ours to judge.
pub(crate) fn drop_unnamed(
    package: &mut Package,
    part: &str,
    old: &str,
    text: &str,
) -> Result<(), Error> {
    let mut gone = Vec::new();
    for r in package.relationships(Some(part))? {
        let kind = r.rel_type.rsplit('/').next().unwrap_or_default();
        let ours = !r.external && matches!(kind, "image" | "chart" | "package" | "oleObject");
        let id = xml::escape_attr(&r.id);
        let quoted = ['"', '\''].map(|q| format!("{q}{id}{q}"));
        let named = |t: &str| quoted.iter().any(|q| t.contains(q));
        if ours && named(old) && !named(text) {
            package.remove_relationship(Some(part), &r.id)?;
            gone.extend(resolve_target(Some(part), &r.target).ok());
        }
    }
    if gone.is_empty() {
        return Ok(());
    }
    let mut used = HashSet::new();
    let names: Vec<String> = package.part_names().iter().map(|n| n.to_string()).collect();
    for from in &names {
        if gone.contains(from) || from.ends_with(".rels") {
            continue;
        }
        used.extend(targets(package, from));
    }
    for name in gone {
        // Another relationship may have led to the same part.
        if used.contains(&name) || package.part(&name).is_none() {
            continue;
        }
        let own = targets(package, &name);
        remove(package, &name);
        for o in own {
            if !used.contains(&o) {
                remove(package, &o);
            }
        }
    }
    Ok(())
}

fn targets(package: &Package, from: &str) -> Vec<String> {
    let rels = package.relationships(Some(from)).unwrap_or_default();
    let inside = rels.iter().filter(|r| !r.external);
    inside
        .filter_map(|r| resolve_target(Some(from), &r.target).ok())
        .collect()
}

fn remove(package: &mut Package, name: &str) {
    package.remove_part(&rels_part_name(Some(name)));
    package.remove_part(name);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_workbook_is_named_where_the_schema_wants_it() {
        let c = "<c:chartSpace xmlns:c=\"c\"><c:chart/><c:printSettings/></c:chartSpace>";
        let with = named(c, "rId3", "x").unwrap();
        let data = format!(
            "<c:chart/><c:externalData xmlns:r=\"{REL_NS}\" r:id=\"rId3\"><c:autoUpdate val=\"0\"/></c:externalData><c:printSettings/>"
        );
        assert!(with.contains(&data), "{with}");
        assert_eq!(named(&with, "rId3", "x").unwrap(), with);
        let bare = named("<chartSpace><chart/></chartSpace>", "rId1", "x").unwrap();
        assert!(bare.ends_with("</externalData></chartSpace>"), "{bare}");
    }
}
