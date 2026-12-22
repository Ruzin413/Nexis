//! Document properties: `docProps/core.xml` and `docProps/app.xml`.

use ed_model::doc::{Properties, is_utc_time};
use ed_opc::{Package, Relationship, resolve_target};

use crate::{Error, REL_BASE, replace, xml};

const CORE_REL: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";
const CORE_CT: &str = "application/vnd.openxmlformats-package.core-properties+xml";
const APP_CT: &str = "application/vnd.openxmlformats-officedocument.extended-properties+xml";
const CP: &str = "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";
const DC: &str = "http://purl.org/dc/elements/1.1/";
const TERMS: &str = "http://purl.org/dc/terms/";
const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
const EXT: &str = "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties";

const EMPTY_CORE: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\"/>";
const EMPTY_APP: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\"/>";

/// Namespace, its usual prefix, element name, and where the text goes.
type Field = (
    &'static str,
    &'static str,
    &'static str,
    fn(&mut Properties) -> &mut String,
);

const CORE: &[Field] = &[
    (DC, "dc", "title", |p| &mut p.title),
    (DC, "dc", "subject", |p| &mut p.subject),
    (DC, "dc", "creator", |p| &mut p.author),
    (CP, "cp", "keywords", |p| &mut p.keywords),
    (DC, "dc", "description", |p| &mut p.comments),
    (CP, "cp", "lastModifiedBy", |p| &mut p.last_author),
    (TERMS, "dcterms", "created", |p| &mut p.created),
    (TERMS, "dcterms", "modified", |p| &mut p.modified),
    (CP, "cp", "category", |p| &mut p.category),
    (CP, "cp", "contentStatus", |p| &mut p.status),
];

const APP: &[Field] = &[
    (EXT, "ep", "Manager", |p| &mut p.manager),
    (EXT, "ep", "Company", |p| &mut p.company),
];

/// The two parts: the end of the relationship's type, and what is in them.
const PARTS: [(&str, &[Field]); 2] = [
    ("/metadata/core-properties", CORE),
    ("/extended-properties", APP),
];

fn part_of(package: &Package, kind: &str) -> Result<Option<String>, Error> {
    let rels = package.relationships(None)?;
    let rel = rels
        .iter()
        .find(|r| !r.external && r.rel_type.ends_with(kind));
    let part = rel.and_then(|r| resolve_target(None, &r.target).ok());
    Ok(part.filter(|p| package.part(p).is_some()))
}

/// Reads the properties. A part that is damaged has none.
pub(crate) fn read(package: &Package) -> Result<Properties, Error> {
    let mut out = Properties::default();
    for (kind, fields) in PARTS {
        if let Some(part) = part_of(package, kind)? {
            let mut found = out.clone();
            let bytes = package.part(&part).unwrap_or_default();
            let read = xml::utf8(bytes, &part).and_then(|t| read_part(t, fields, &mut found));
            if read.is_ok() {
                out = found;
            }
        }
    }
    Ok(out)
}

fn read_part(text: &str, fields: &[Field], out: &mut Properties) -> Result<(), Error> {
    let root = xml::root(text, "properties")?;
    for n in xml::children(text, &root, "properties")? {
        let field = fields.iter().find(|f| n.local == f.2);
        if let Some((_, _, _, at)) = field {
            *at(out) = xml::text_in(text, n.inner(), "properties")?;
        }
    }
    Ok(())
}

/// Writes the properties that changed since `was`.
pub(crate) fn save(package: &mut Package, was: &Properties, now: &Properties) -> Result<(), Error> {
    if was == now {
        return Ok(());
    }
    let (mut was, mut now) = (was.clone(), now.clone());
    for (i, (kind, fields)) in PARTS.into_iter().enumerate() {
        let changed: Vec<(&Field, String)> = fields
            .iter()
            .filter_map(|f| {
                let new = clean(f.3(&mut now));
                let time = f.0 != TERMS || new.is_empty() || is_utc_time(&new);
                (*f.3(&mut was) != new && time).then_some((f, new))
            })
            .collect();
        if changed.is_empty() {
            continue;
        }
        let ct = [CORE_CT, APP_CT][i];
        if let Some(part) = part_of(package, kind)? {
            let t = xml::utf8(package.part(&part).unwrap_or_default(), &part)?;
            // A part that is damaged is made anew.
            let new = match patch(t, &changed) {
                Ok(t) => t,
                Err(_) => patch([EMPTY_CORE, EMPTY_APP][i], &changed)?,
            };
            replace(package, &part, ct, new)?;
            continue;
        }
        let new = patch([EMPTY_CORE, EMPTY_APP][i], &changed)?;
        let name = ["docProps/core.xml", "docProps/app.xml"][i];
        package.set_part(&format!("/{name}"), ct, new)?;
        let id = package.unused_relationship_id(None)?;
        let rel_type = match i {
            0 => CORE_REL.to_string(),
            _ => format!("{REL_BASE}extended-properties"),
        };
        package.add_relationship(
            None,
            Relationship {
                id,
                rel_type,
                target: name.into(),
                external: false,
            },
        )?;
    }
    Ok(())
}

/// Text without the control characters that XML cannot hold.
pub(crate) fn clean(s: &str) -> String {
    let bad = |c: char| c.is_control() && !matches!(c, '\t' | '\n' | '\r');
    s.replace(|c| bad(c) || matches!(c, '\u{FFFE}' | '\u{FFFF}'), "")
}

fn patch(text: &str, fields: &[(&Field, String)]) -> Result<String, Error> {
    let root = xml::root(text, "properties")?;
    let kids = xml::children(text, &root, "properties")?;
    let root_tag = root.tag(text);
    let mut edits = Vec::new();
    let mut new = String::new();
    for ((uri, usual, local, _), value) in fields {
        let value = xml::escape_text(value);
        if let Some(n) = kids.iter().find(|n| n.local == *local) {
            let tag = n.tag(text);
            let kept = match value.is_empty() {
                true => String::new(),
                false => format!("{}{value}</{}>", xml::open_tag(tag), xml::tag_name(tag)),
            };
            edits.push((n.range(), kept));
            continue;
        }
        if value.is_empty() {
            continue;
        }
        let bound = xml::prefix_for(root_tag, uri);
        let mut tag = match bound.as_deref() {
            Some("") => local.to_string(),
            Some(p) => format!("{p}:{local}"),
            None => format!("{usual}:{local}"),
        };
        let name = tag.clone();
        if bound.is_none() {
            tag.push_str(&format!(" xmlns:{usual}=\"{uri}\""));
        }
        if *uri == TERMS {
            let p = name.strip_suffix(local).unwrap_or("");
            let xsi = xml::prefix_for(root_tag, XSI).filter(|p| !p.is_empty());
            if xsi.is_none() {
                tag.push_str(&format!(" xmlns:xsi=\"{XSI}\""));
            }
            let xsi = xsi.as_deref().unwrap_or("xsi");
            tag.push_str(&format!(" {xsi}:type=\"{p}W3CDTF\""));
        }
        new.push_str(&format!("<{tag}>{value}</{name}>"));
    }
    if root.empty {
        let tag = xml::open_tag(root_tag);
        let all = format!("{tag}{new}</{}>", xml::tag_name(root_tag));
        return Ok(xml::splice(text, vec![(root.range(), all)]));
    }
    edits.push((root.inner_end..root.inner_end, new));
    Ok(xml::splice(text, edits))
}
