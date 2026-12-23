//! `w:mailMerge` in `word/settings.xml`: what kind of merge it is, the file
//! with the list of people, the filter, and who is left out.

use std::collections::BTreeSet;
use std::sync::Arc;

use ed_model::doc::{ADDRESS_PARTS, Doc, MailMerge, MergeKind, MergeSource, Recipients};
use ed_opc::{Package, Relationship, resolve_target};

use crate::props::{self, Edit, W};
use crate::xml::{self, Node};
use crate::{DocxFile, Error, REL_NS, protect, r_prefix, replace, w_prefix};

/// What the settings said when the file was read.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Merge {
    was: Option<Arc<MailMerge>>,
}

/// The most people of a file who are kept as left out.
const MOST: usize = 1_000_000;
const PEOPLE_CT: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.mailMergeRecipientData+xml";
const PEOPLE_FILE: &str = "recipientData.xml";
const SETTINGS_CT: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml";

const KINDS: [(MergeKind, &str); 5] = [
    (MergeKind::Letters, "formLetters"),
    (MergeKind::Email, "email"),
    (MergeKind::Envelopes, "envelopes"),
    (MergeKind::Labels, "mailingLabels"),
    (MergeKind::Directory, "catalog"),
];

const ORDER: &[&str] = &[
    "mainDocumentType",
    "linkToQuery",
    "dataType",
    "connectString",
    "query",
    "dataSource",
    "headerSource",
    "doNotSuppressBlankLines",
    "destination",
    "addressFieldName",
    "mailSubject",
    "mailAsAttachment",
    "viewMergedData",
    "activeRecord",
    "checkErrors",
    "odso",
];

const SOURCE_ORDER: &[&str] = &[
    "udl",
    "table",
    "src",
    "colDelim",
    "type",
    "fHdr",
    "fieldMapData",
    "recipientData",
];

/// Whether a list is a text file, with commas or the like between columns.
fn is_text(path: &str) -> bool {
    let path = path.to_lowercase();
    [".csv", ".txt", ".tsv", ".tab"]
        .iter()
        .any(|e| path.ends_with(e))
}

/// `file:///C:\my%20lists\a.xlsx` as the path of a file.
fn path_of(target: &str) -> String {
    let path = target
        .strip_prefix("file:///")
        .or_else(|| target.strip_prefix("file:"));
    let path = path.unwrap_or(target);
    let mut out = Vec::with_capacity(path.len());
    let bytes = path.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok());
        let byte = hex.and_then(|h| u8::from_str_radix(h, 16).ok());
        match byte.filter(|_| bytes[i] == b'%') {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    let path = String::from_utf8(out).unwrap_or_else(|_| path.to_string());
    if cfg!(not(windows)) && !is_of_windows(&path) {
        return match target.starts_with("file:///") {
            true => format!("/{path}"),
            false => path,
        };
    }
    path.replace('/', "\\")
}

/// `C:/lists/a.csv`, `\\server\a.csv`.
fn is_of_windows(path: &str) -> bool {
    path.contains('\\') || path.as_bytes().get(1) == Some(&b':')
}

fn target_of(path: &str) -> String {
    let path = path.replace('%', "%25").replace('#', "%23");
    if cfg!(not(windows)) && path.starts_with('/') {
        return format!("file://{path}");
    }
    match path.contains([':', '\\']) {
        true => format!("file:///{path}"),
        false => path,
    }
}

/// Reads all of it into `doc`. What is damaged is as if it were not there.
pub(crate) fn read(package: &Package, settings: Option<&str>, doc: &mut Doc) -> Merge {
    if let Some(part) = settings
        && let Ok(Some(m)) = read_part(package, part)
    {
        doc.mail_merge = Some(Arc::new(m));
    }
    Merge {
        was: doc.mail_merge.clone(),
    }
}

fn read_part(package: &Package, part: &str) -> Result<Option<MailMerge>, Error> {
    let text = xml::utf8(package.part(part).unwrap_or_default(), part)?;
    let w = w_prefix(text, part)?;
    let root = xml::root(text, part)?;
    let kids = xml::children(text, &root, part)?;
    let Some(node) = kids.iter().find(|k| k.is(w.p(), "mailMerge")) else {
        return Ok(None);
    };
    let rels = package.relationships(Some(part)).unwrap_or_default();
    let target = |k: &Node| {
        let id = xml::attr(text, k, "id")?;
        let rel = rels.iter().find(|r| r.id == id)?;
        (!rel.target.trim().is_empty()).then(|| path_of(&rel.target))
    };
    let val = |k: &Node| xml::attr(text, k, "val").unwrap_or_default();
    let mut m = MailMerge {
        origin: Some(Arc::from(node.text(text))),
        ..MailMerge::default()
    };
    let mut path = None;
    let mut table = String::new();
    let mut query = String::new();
    for k in xml::children(text, node, part)? {
        if k.prefix != w.p() {
            continue;
        }
        match k.local.as_str() {
            "mainDocumentType" => {
                let kind = val(&k);
                let kind = KINDS.iter().find(|c| c.1 == kind);
                m.kind = kind.map_or(MergeKind::Letters, |c| c.0);
            }
            "query" => query = val(&k),
            "dataSource" => path = target(&k).or(path),
            "viewMergedData" => {
                m.preview = props::toggle(xml::attr(text, &k, "val").as_deref());
            }
            "activeRecord" => {
                let at = props::uint(Some(&val(&k))).unwrap_or(1);
                m.at = (at as usize).saturating_sub(1);
            }
            "odso" => {
                let mut place = 0;
                for k in xml::children(text, &k, part)? {
                    match k.local.as_str() {
                        _ if k.prefix != w.p() => {}
                        "table" => table = val(&k),
                        "src" => path = path.or(target(&k)),
                        "fieldMapData" => {
                            let part = map(text, &k, &w, place, part)?;
                            m.parts.extend(part);
                            place += 1;
                        }
                        "recipientData" => {
                            let id = xml::attr(text, &k, "id");
                            let rel = rels.iter().find(|r| Some(&r.id) == id.as_ref());
                            let people =
                                rel.and_then(|r| resolve_target(Some(part), &r.target).ok());
                            if let Some(people) = people {
                                m.left_out = left_out(package, &people).unwrap_or_default();
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    if !query.is_empty() {
        m.read_query(&query);
        // A text file has no table: Word gives its path instead.
        if table.is_empty()
            && let Some((_, t)) = query.split_once("FROM `")
            && let Some((t, _)) = t.split_once('`')
        {
            table = t.to_string();
        }
    }
    let table = table.trim_end_matches('$').to_string();
    m.source = path.map(|path| MergeSource {
        table: if is_text(&path) { String::new() } else { table },
        path,
    });
    Ok(Some(m))
}

/// The column for a part of an address, if one is chosen.
fn map(
    text: &str,
    node: &Node,
    w: &W,
    place: usize,
    part: &str,
) -> Result<Option<(usize, String)>, Error> {
    let (mut chosen, mut name, mut at) = (false, String::new(), place);
    for k in xml::children(text, node, part)? {
        let val = xml::attr(text, &k, "val").unwrap_or_default();
        match k.local.as_str() {
            _ if k.prefix != w.p() => {}
            "type" => chosen = val == "dbColumn",
            "name" => name = val,
            "mappedName" => {
                let known = ADDRESS_PARTS.iter().position(|p| p.name == val);
                at = known.unwrap_or(at);
            }
            _ => {}
        }
    }
    let known = chosen && !name.is_empty() && at < ADDRESS_PARTS.len();
    Ok(known.then_some((at, name)))
}

/// The tags of the people who are not active.
fn left_out(package: &Package, part: &str) -> Result<BTreeSet<u64>, Error> {
    let text = xml::utf8(package.part(part).unwrap_or_default(), part)?;
    let root = xml::root(text, part)?;
    let mut out = BTreeSet::new();
    for k in xml::children(text, &root, part)?.iter().take(MOST) {
        let (mut active, mut tag) = (true, None);
        for c in xml::children(text, k, part)? {
            let val = xml::attr(text, &c, "val");
            match c.local.as_str() {
                "active" => active = props::toggle(val.as_deref()),
                "uniqueTag" => {
                    let bytes = val.and_then(|v| protect::decode(&v));
                    let bytes = bytes.and_then(|b| <[u8; 8]>::try_from(b).ok());
                    tag = bytes.map(u64::from_be_bytes);
                }
                _ => {}
            }
        }
        out.extend(tag.filter(|_| !active));
    }
    Ok(out)
}

fn people(m: &MailMerge) -> String {
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:recipients xmlns:w=\"{}\">",
        crate::W_NS
    );
    for tag in &m.left_out {
        let tag = protect::encode(&tag.to_be_bytes());
        out.push_str(&format!(
            "<w:recipientData><w:active w:val=\"0\"/><w:column w:val=\"0\"/>\
             <w:uniqueTag w:val=\"{tag}\"/></w:recipientData>"
        ));
    }
    out + "</w:recipients>"
}

/// An element that has only a value.
fn one(w: &W, name: &str, value: &str) -> (&'static str, Edit) {
    let known = ORDER.iter().chain(SOURCE_ORDER).find(|n| **n == name);
    let text = format!(
        "<{} {}=\"{}\"/>",
        w.q(name),
        w.q("val"),
        xml::escape_attr(value)
    );
    (known.copied().unwrap_or_default(), Edit::Element(text))
}

fn on(w: &W, name: &'static str, on: bool) -> (&'static str, Edit) {
    match on {
        true => (name, Edit::Element(format!("<{}/>", w.q(name)))),
        false => (name, Edit::Remove),
    }
}

/// Which column each part of an address has. With the columns known it is
/// what Word writes itself; it asks for nothing then.
fn field_map(m: &MailMerge, w: &W) -> String {
    let list = Recipients::new(m.columns.clone(), Vec::new());
    let element = |name: &str, value: &str| {
        let value = xml::escape_attr(value);
        format!("<{} {}=\"{value}\"/>", w.q(name), w.q("val"))
    };
    let mut out = String::new();
    for (i, part) in ADDRESS_PARTS.iter().enumerate() {
        let own = m.parts.get(&i);
        let at = m.part_column(&list, i);
        let name = at.and_then(|c| list.columns().get(c)).or(own);
        let mut inner = String::new();
        match name {
            Some(name) if !name.is_empty() => {
                inner.push_str(&element("type", "dbColumn"));
                inner.push_str(&element("name", name));
                inner.push_str(&element("mappedName", part.name));
                if let Some(at) = at {
                    inner.push_str(&element("column", &at.to_string()));
                }
            }
            // The user wants no column here.
            Some(_) => {
                inner.push_str(&element("type", "null"));
                inner.push_str(&element("mappedName", part.name));
            }
            None => {}
        }
        inner.push_str(&element("lid", "en-US"));
        out.push_str(&format!("<{0}>{inner}</{0}>", w.q("fieldMapData")));
    }
    out
}

impl DocxFile {
    pub(crate) fn save_merge(&self, doc: &Doc, package: &mut Package) -> Result<(), Error> {
        let was = self.merge.was.as_deref();
        let now = doc.mail_merge.as_deref();
        if was == now {
            return Ok(());
        }
        let find = |package: &Package| -> Result<Option<String>, Error> {
            let rels = package.relationships(Some(&self.main.part))?;
            let rel = rels
                .iter()
                .find(|r| !r.external && r.rel_type.ends_with("/settings"));
            Ok(rel.and_then(|r| resolve_target(Some(&self.main.part), &r.target).ok()))
        };
        let part = match find(package)? {
            Some(part) => part,
            None => {
                let text = format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
                     <w:settings xmlns:w=\"{}\"/>",
                    crate::W_NS
                );
                self.add_part(package, "settings.xml", SETTINGS_CT, "settings", text)?;
                find(package)?.ok_or(Error::Missing("settings"))?
            }
        };
        let text = xml::utf8(package.part(&part).unwrap_or_default(), &part)?.to_string();
        let w = w_prefix(&text, &part)?;
        let edit = match now {
            Some(m) => {
                let source = self.link_source(package, &part, was, m)?;
                Edit::Element(element(m, was, source, &w, r_prefix(&text), &part)?)
            }
            None => {
                self.drop_source(package, &part)?;
                Edit::Remove
            }
        };
        let root = xml::root(&text, &part)?;
        let order = crate::headers::SETTINGS_ORDER;
        let name = w.q("settings");
        let edits = vec![("mailMerge", edit)];
        let new = props::patch(Some(root.text(&text)), &name, &w, order, edits, &part)?;
        let new = xml::splice(&text, vec![(root.range(), new)]);
        replace(package, &part, SETTINGS_CT, new)
    }

    /// Takes out the links to the list and to who is left out.
    fn drop_source(&self, package: &mut Package, part: &str) -> Result<(), Error> {
        for r in package.relationships(Some(part))? {
            let of = |kind: &str| r.rel_type.ends_with(kind);
            if of("/recipientData") || of("/mailMergeRecipientData") {
                if let Ok(people) = resolve_target(Some(part), &r.target) {
                    package.remove_part(&people);
                }
            } else if !of("/mailMergeSource") {
                continue;
            }
            package.remove_relationship(Some(part), &r.id)?;
        }
        Ok(())
    }

    /// Makes the links anew. Gives the ids of the list and of the people
    /// left out.
    fn link_source(
        &self,
        package: &mut Package,
        part: &str,
        was: Option<&MailMerge>,
        now: &MailMerge,
    ) -> Result<[Option<String>; 2], Error> {
        let same = was.is_some_and(|w| w.source == now.source && w.left_out == now.left_out);
        // Without its markup the links to the list are written anew.
        if same && now.origin.is_some() {
            return Ok([None, None]);
        }
        self.drop_source(package, part)?;
        let Some(source) = &now.source else {
            return Ok([None, None]);
        };
        let mut link = |kind: &str, target: String, external: bool| -> Result<String, Error> {
            let id = package.unused_relationship_id(Some(part))?;
            package.add_relationship(
                Some(part),
                Relationship {
                    id: id.clone(),
                    rel_type: format!("{}{kind}", crate::REL_BASE),
                    target,
                    external,
                },
            )?;
            Ok(id)
        };
        let list = link("mailMergeSource", target_of(&source.path), true)?;
        if now.left_out.is_empty() {
            return Ok([Some(list), None]);
        }
        let id = link("recipientData", PEOPLE_FILE.into(), false)?;
        let dir = part.rsplit_once('/').map_or("", |(d, _)| d);
        package.set_part(&format!("{dir}/{PEOPLE_FILE}"), PEOPLE_CT, people(now))?;
        Ok([Some(list), Some(id)])
    }
}

/// The element for `now`. `links` are those that were made anew.
fn element(
    now: &MailMerge,
    was: Option<&MailMerge>,
    links: [Option<String>; 2],
    w: &W,
    r: Option<String>,
    part: &str,
) -> Result<String, Error> {
    let [list, people] = links;
    let base = now.origin.as_deref();
    // Without markup to begin with nothing is there already.
    let was = was.filter(|_| base.is_some());
    // The prefix for links may have to be made known.
    let own = format!(" xmlns:r=\"{REL_NS}\"");
    let (r, known) = match &r {
        Some(r) => (r.as_str(), ""),
        None => ("r", own.as_str()),
    };
    let link = |name: &'static str, id: &str| {
        let text = format!("<{}{known} {r}:id=\"{id}\"/>", w.q(name));
        (name, Edit::Element(text))
    };
    let kind = KINDS.iter().find(|k| k.0 == now.kind).unwrap_or(&KINDS[0]);
    let mut edits = Vec::new();
    if was.is_none_or(|o| o.kind != now.kind) || base.is_none() {
        edits.push(one(w, "mainDocumentType", kind.1));
    }
    if was.is_none_or(|o| o.preview != now.preview) {
        edits.push(on(w, "viewMergedData", now.preview));
    }
    if was.map_or(0, |o| o.at) != now.at {
        edits.push(one(w, "activeRecord", &(now.at + 1).to_string()));
    }
    let source = now.source.as_ref();
    let text = source.is_some_and(|s| is_text(&s.path));
    let table = match source {
        Some(s) if text => s.path.clone(),
        Some(s) => format!("`{}$`", s.table),
        None => String::new(),
    };
    let new_list = list.is_some() || (source.is_none() && was.is_some_and(|w| w.source.is_some()));
    let sorted = was.is_none_or(|o| (&o.filters, &o.sort) != (&now.filters, &now.sort));
    if source.is_some() && (new_list || sorted) {
        let query = match &now.other_query {
            Some(q) if !new_list => q.clone(),
            _ => now.query(&table),
        };
        edits.push(one(w, "query", &query));
    }
    if new_list {
        edits.push(("headerSource", Edit::Remove));
        match source {
            None => {
                for name in [
                    "linkToQuery",
                    "connectString",
                    "query",
                    "dataSource",
                    "odso",
                ] {
                    edits.push((name, Edit::Remove));
                }
            }
            Some(s) => {
                edits.push(on(w, "linkToQuery", true));
                edits.push(one(w, "dataType", if text { "textFile" } else { "native" }));
                let connect = format!(
                    "Provider=Microsoft.ACE.OLEDB.12.0;User ID=Admin;Data Source={};Mode=Read;\
                     Extended Properties=\"HDR=YES;IMEX=1;\";",
                    s.path
                );
                match text {
                    true => edits.push(("connectString", Edit::Remove)),
                    false => edits.push(one(w, "connectString", &connect)),
                }
                if let Some(id) = &list {
                    edits.push(link("dataSource", id));
                }
            }
        }
    }
    let has_map = !(now.parts.is_empty() && now.columns.is_empty());
    let mapped = was.map_or(has_map, |o| {
        o.parts != now.parts || o.columns != now.columns
    });
    if let Some(s) = source.filter(|_| new_list || mapped) {
        edits.push((
            "odso",
            Edit::Element(odso(now, s, &list, &people, base, link, w, part)?),
        ));
    }
    let name = w.q("mailMerge");
    props::patch(base, &name, w, ORDER, edits, part)
}

#[allow(clippy::too_many_arguments)]
fn odso(
    now: &MailMerge,
    source: &MergeSource,
    list: &Option<String>,
    people: &Option<String>,
    base: Option<&str>,
    link: impl Fn(&'static str, &str) -> (&'static str, Edit),
    w: &W,
    part: &str,
) -> Result<String, Error> {
    // The old one, when only the parts of the address are new.
    let mut old = None;
    if list.is_none()
        && let Some(base) = base
    {
        let root = xml::root(base, part)?;
        let kids = xml::children(base, &root, part)?;
        old = kids
            .iter()
            .find(|k| k.is(w.p(), "odso"))
            .map(|k| k.text(base).to_string());
    }
    if let Some(o) = &old {
        // Its map goes, all of it.
        let root = xml::root(o, part)?;
        let kids = xml::children(o, &root, part)?;
        let maps = kids.iter().filter(|k| k.is(w.p(), "fieldMapData"));
        let maps = maps.map(|k| (k.range(), String::new())).collect();
        old = Some(xml::splice(o, maps));
    }
    let mut edits = Vec::new();
    if let Some(id) = list {
        edits.push(("udl", Edit::Remove));
        if is_text(&source.path) {
            edits.push(one(w, "colDelim", "44"));
            edits.push(one(w, "type", "text"));
        } else {
            edits.push(one(w, "table", &format!("{}$", source.table)));
            edits.push(one(w, "type", "database"));
        }
        edits.push(link("src", id));
        edits.push(on(w, "fHdr", true));
    }
    if !(now.parts.is_empty() && now.columns.is_empty()) {
        edits.push(("fieldMapData", Edit::Element(field_map(now, w))));
    }
    if let Some(id) = people {
        edits.push(link("recipientData", id));
    }
    props::patch(old.as_deref(), &w.q("odso"), w, SOURCE_ORDER, edits, part)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_those_word_writes() {
        for (target, path) in [
            ("file:///C:\\my%20lists\\a.xlsx", "C:\\my lists\\a.xlsx"),
            ("file:///C:/lists/%E0%A4%95.csv", "C:\\lists\\क.csv"),
            ("list.xlsx", "list.xlsx"),
            ("file:///\\\\server\\x\\a.csv", "\\\\server\\x\\a.csv"),
            ("100%", "100%"),
        ] {
            assert_eq!(path_of(target), path);
            assert_eq!(path_of(&target_of(path)), path);
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn paths_of_linux_come_back() {
        for (target, path) in [
            (
                "file:///home/a/my%20lists/a.xlsx",
                "/home/a/my lists/a.xlsx",
            ),
            ("lists/a.xlsx", "lists/a.xlsx"),
        ] {
            assert_eq!(path_of(target), path);
            assert_eq!(path_of(&target_of(path)), path);
        }
        assert_eq!(
            target_of("/home/a/50% #1.csv"),
            "file:///home/a/50%25 %231.csv"
        );
    }
}
