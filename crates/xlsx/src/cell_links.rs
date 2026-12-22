//! Links of cells: the `<hyperlinks>` of a worksheet and the addresses in
//! its relationships.

use ed_model::sheet::CellLink;
use ed_opc::{Package, Relationship};

use crate::links::Links;
use crate::parts::{range, range_name};
use crate::workbook::RELS_NS;
use crate::xml::{self, Node, escape_attr};
use crate::{Error, MAIN_NS, REL_BASE};

/// A link as the sheet states it, its address still a relationship's id.
#[derive(Clone, Debug)]
pub(crate) struct RawLink {
    id: Option<String>,
    location: Option<String>,
    link: CellLink,
}

pub(crate) fn read(text: &str, top: &[Node], part: &str) -> Result<Vec<RawLink>, Error> {
    let mut out = Vec::new();
    let Some(list) = top.iter().find(|n| n.local == "hyperlinks") else {
        return Ok(out);
    };
    for n in xml::children(text, list, part)? {
        let attrs = xml::tag_attrs(n.tag(text), part)?;
        let own = |name| xml::get(&attrs, name).map(str::to_owned);
        if let Some(range) = xml::get(&attrs, "ref").and_then(range) {
            out.push(RawLink {
                id: own("id").filter(|id| !id.is_empty()),
                location: own("location").filter(|l| !l.is_empty()),
                link: CellLink {
                    range,
                    target: String::new(),
                    tip: own("tooltip").unwrap_or_default(),
                },
            });
        }
    }
    Ok(out)
}

/// The links with their addresses, without those that lead nowhere.
pub(crate) fn resolve(
    package: &Package,
    sheet: &str,
    raw: Vec<RawLink>,
) -> Result<Vec<CellLink>, Error> {
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    let rels = package.relationships(Some(sheet))?;
    let mut out = Vec::new();
    for RawLink {
        id,
        location,
        mut link,
    } in raw
    {
        let rel = id.and_then(|id| rels.iter().find(|r| r.id == id));
        link.target = rel.map_or(String::new(), |r| r.target.clone());
        if let Some(place) = location {
            link.target += "#";
            link.target += &place;
        }
        if link.is_valid() {
            out.push(link);
        }
    }
    Ok(out)
}

/// Replaces the links of a sheet unless they are the `old` ones.
pub(crate) fn write(
    package: &mut Package,
    sheet: &str,
    old: &[CellLink],
    new: &[CellLink],
    links: &mut Links,
) -> Result<(), Error> {
    if old == new {
        return Ok(());
    }
    for r in package.relationships(Some(sheet))? {
        if r.rel_type.ends_with("/hyperlink") {
            package.remove_relationship(Some(sheet), &r.id)?;
        }
    }
    let mut ids: std::collections::HashMap<&str, String> = std::collections::HashMap::new();
    let mut body = String::new();
    for l in new {
        body += &format!("<hyperlink ref=\"{}\"", range_name(&l.range));
        let (address, place) = l.target.split_once('#').unwrap_or((&l.target, ""));
        if !address.is_empty() {
            let id = match ids.get(address) {
                Some(id) => id.clone(),
                None => {
                    let id = package.unused_relationship_id(Some(sheet))?;
                    package.add_relationship(
                        Some(sheet),
                        Relationship {
                            id: id.clone(),
                            rel_type: format!("{REL_BASE}hyperlink"),
                            target: address.to_owned(),
                            external: true,
                        },
                    )?;
                    ids.insert(address, id.clone());
                    id
                }
            };
            body += &format!(" r:id=\"{}\"", escape_attr(&id));
        }
        for (name, value) in [("location", place), ("tooltip", l.tip.as_str())] {
            if !value.is_empty() {
                body += &format!(" {name}=\"{}\"", escape_attr(value));
            }
        }
        body += "/>";
    }
    if !body.is_empty() {
        body = format!("<hyperlinks xmlns=\"{MAIN_NS}\" xmlns:r=\"{RELS_NS}\">{body}</hyperlinks>");
    }
    links.push(("hyperlinks", body));
    Ok(())
}
