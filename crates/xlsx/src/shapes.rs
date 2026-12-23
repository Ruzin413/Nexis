//! Shapes, text boxes and pictures with effects in a drawing part: their
//! markup, made to stand alone, and what it links to.

use std::sync::Arc;

use ed_model::sheet::{DrawingKind, DrawingLink, LinkedTo, ShapePart};
use ed_opc::{Package, Relationship, resolve_target};
use quick_xml::events::Event;

use crate::xml::{self, Node};
use crate::{Error, REL_BASE, links};

/// Prefixes the markup of a shape may use without declaring them.
const KNOWN: [&str; 3] = ["xdr", "a", "r"];

/// The start tags in `xml`, by their place, with their local names and
/// attributes.
type Tag = (std::ops::Range<usize>, String, Vec<(String, String)>);

fn tags(xml: &str, part: &str) -> Result<Vec<Tag>, Error> {
    let offset = ed_opc::uncounted_mark(xml);
    let mut reader = quick_xml::reader::Reader::from_str(xml);
    let mut out = Vec::new();
    loop {
        let before = offset + reader.buffer_position() as usize;
        let event = reader.read_event().map_err(|e| xml::xml_error(part, e))?;
        let after = offset + reader.buffer_position() as usize;
        match event {
            Event::Start(e) | Event::Empty(e) => {
                let name = e.local_name();
                let name: &str = name.as_ref();
                out.push((before..after, name.to_owned(), xml::attrs(&e, part)?));
            }
            Event::Eof => return Ok(out),
            _ => {}
        }
    }
}

/// Whether an attribute names a relationship.
pub(crate) fn is_link(name: &str) -> bool {
    name.contains(':') && matches!(xml::local_of(name), "id" | "embed" | "link" | "pict")
}

/// `xml` with the elements prefixed `from` (`xdr:`, or empty) prefixed `to`.
fn with_prefix(xml: &str, from: &str, to: &str) -> String {
    if from == to {
        return xml.to_owned();
    }
    let mut out = String::with_capacity(xml.len() + 64);
    let mut rest = xml;
    while let Some(at) = rest.find('<') {
        let slash = rest[at + 1..].starts_with('/');
        let name = at + 1 + usize::from(slash);
        out += &rest[..name];
        rest = &rest[name..];
        let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '>' | '/'));
        let whole = &rest[..end.unwrap_or(rest.len())];
        let ours = match from {
            "" => !whole.contains(':') && whole.starts_with(char::is_alphabetic),
            _ => whole.starts_with(from),
        };
        if ours {
            out += to;
            rest = &rest[from.len()..];
        }
    }
    out + rest
}

/// A picture shown whole and upright, without effects or a link.
fn is_plain(all: &[Tag]) -> bool {
    all.iter().all(|(_, name, attrs)| match name.as_str() {
        "srcRect" | "fillRect" => attrs.is_empty(),
        "xfrm" => !attrs.iter().any(|(k, v)| {
            matches!(k.as_str(), "rot" | "flipH" | "flipV") && !matches!(v.as_str(), "0" | "false")
        }),
        "prstGeom" => xml::get(attrs, "prst") == Some("rect"),
        "pic" | "nvPicPr" | "cNvPr" | "cNvPicPr" | "picLocks" | "blipFill" | "blip" | "stretch"
        | "spPr" | "off" | "ext" | "avLst" | "noFill" | "extLst" | "useLocalDpi" | "svgBlip"
        | "creationId" | "decorative" => true,
        _ => false,
    })
}

/// What an `sp`, `cxnSp`, `grpSp` or `pic` element of a drawing part is.
pub(crate) fn read(
    package: &Package,
    rels: &[Relationship],
    text: &str,
    root: &Node,
    node: &Node,
    part: &str,
) -> Result<DrawingKind, Error> {
    let element = &text[node.range()];
    let all = tags(element, part)?;
    let mut found: Vec<DrawingLink> = Vec::new();
    for (k, id) in all.iter().flat_map(|(.., attrs)| attrs) {
        if !is_link(k) || id.is_empty() || found.iter().any(|l| l.id == *id) {
            continue;
        }
        let Some(rel) = rels.iter().find(|r| r.id == *id) else {
            return Ok(DrawingKind::Other);
        };
        let picture = || {
            let file = resolve_target(Some(part), &rel.target).ok()?;
            package.part(&file).map(Arc::from)
        };
        let target = if rel.rel_type.ends_with("/hyperlink") {
            LinkedTo::Url(rel.target.clone())
        } else if rel.rel_type.ends_with("/image")
            && !rel.external
            && let Some(bytes) = picture()
        {
            LinkedTo::Picture(bytes)
        } else {
            return Ok(DrawingKind::Other);
        };
        found.push(DrawingLink {
            id: id.clone(),
            target,
        });
    }
    if node.local == "pic" && is_plain(&all) {
        let blip = all.iter().find(|(_, name, _)| name == "blip");
        let id = blip.and_then(|(.., attrs)| xml::get(attrs, "embed"));
        let link = id.and_then(|id| found.iter().find(|l| l.id == *id));
        if let Some(LinkedTo::Picture(bytes)) = link.map(|l| &l.target) {
            return Ok(DrawingKind::Picture(bytes.clone()));
        }
    }
    let mut element = with_prefix(element, &node.prefix, "xdr:");
    // Prefixes declared only at the top of the part come along.
    for (k, v) in xml::tag_attrs(root.tag(text), part)? {
        let Some(name) = k.strip_prefix("xmlns:") else {
            continue;
        };
        let used = |s: &str| element.contains(&format!("{s}{name}:"));
        if KNOWN.contains(&name)
            || node.prefix == format!("{name}:")
            || element.contains(&format!("{k}="))
            || !(used("<") || used(" "))
        {
            continue;
        }
        let shape = xml::root(&element, part)?;
        let tag = xml::set_attrs(shape.tag(&element), &[(&k, Some(&v))], part)?;
        element = xml::splice(&element, vec![(shape.start..shape.tag_end, tag)]);
    }
    Ok(DrawingKind::Shape(ShapePart {
        xml: element.into(),
        links: found,
    }))
}

/// The relationship of the drawing part that leads to `target`.
fn relationship(package: &mut Package, part: &str, target: &LinkedTo) -> Result<String, Error> {
    let rels = package.relationships(Some(part))?;
    let (kind, address, external) =
        match target {
            LinkedTo::Url(url) => ("hyperlink", url.clone(), !url.starts_with('#')),
            LinkedTo::Picture(bytes) => {
                let same = |r: &&Relationship| {
                    let file = resolve_target(Some(part), &r.target).ok();
                    !r.external && file.and_then(|f| package.part(&f)) == Some(&**bytes)
                };
                if let Some(r) = rels.iter().find(same) {
                    return Ok(r.id.clone());
                }
                let (ext, kind) = crate::drawings::picture_type(bytes).unwrap_or_else(|| {
                    match std::str::from_utf8(bytes).is_ok_and(|t| t.contains("<svg")) {
                        true => ("svg", "image/svg+xml"),
                        false => ("bin", "application/octet-stream"),
                    }
                });
                let file = links::free_name(package, "/xl/media/image", &format!(".{ext}"));
                package.set_part(&file, kind, bytes.to_vec())?;
                ("image", file, false)
            }
        };
    let rel_type = format!("{REL_BASE}{kind}");
    let same = |r: &&Relationship| r.rel_type == rel_type && r.target == address;
    if let Some(r) = rels.iter().find(same) {
        return Ok(r.id.clone());
    }
    let id = package.unused_relationship_id(Some(part))?;
    package.add_relationship(
        Some(part),
        Relationship {
            id: id.clone(),
            rel_type,
            target: address,
            external,
        },
    )?;
    Ok(id)
}

/// The markup of a shape for the drawing part `part`, whose elements have
/// the prefix `p`. Its ids count on from `next_id`.
pub(crate) fn write(
    package: &mut Package,
    part: &str,
    p: &str,
    shape: &ShapePart,
    next_id: &mut u32,
) -> Result<String, Error> {
    let mut ids = Vec::new();
    for l in &shape.links {
        ids.push((l.id.as_str(), relationship(package, part, &l.target)?));
    }
    let all = tags(&shape.xml, part)?;
    let mut numbers = Vec::new();
    for (_, name, attrs) in &all {
        if name == "cNvPr" {
            let old = xml::get(attrs, "id").unwrap_or("").to_owned();
            numbers.push((old, next_id.to_string()));
            *next_id += 1;
        }
    }
    let number = |old: &str| numbers.iter().find(|n| n.0 == old).map(|n| n.1.as_str());
    let mut seen = 0;
    let mut edits = Vec::new();
    for (at, name, attrs) in &all {
        let mut set: Vec<(&str, Option<&str>)> = Vec::new();
        if name == "cNvPr" {
            set.push(("id", Some(&numbers[seen].1)));
            seen += 1;
        } else if matches!(name.as_str(), "stCxn" | "endCxn")
            && let Some(n) = xml::get(attrs, "id").and_then(number)
        {
            set.push(("id", Some(n)));
        }
        for (k, v) in attrs.iter().filter(|(k, _)| is_link(k)) {
            if let Some((_, new)) = ids.iter().find(|(old, _)| old == v)
                && new != v
            {
                set.push((k, Some(new)));
            }
        }
        if !set.is_empty() {
            edits.push((
                at.clone(),
                xml::set_attrs(&shape.xml[at.clone()], &set, part)?,
            ));
        }
    }
    Ok(with_prefix(&xml::splice(&shape.xml, edits), "xdr:", p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_change_in_tags_only() {
        let given = "<xdr:sp a=\"&lt;xdr:\"><xdr:x/><a:b>xdr:y</a:b></xdr:sp>";
        let plain = with_prefix(given, "xdr:", "");
        assert_eq!(plain, "<sp a=\"&lt;xdr:\"><x/><a:b>xdr:y</a:b></sp>");
        assert_eq!(with_prefix(&plain, "", "xdr:"), given);
    }
}
