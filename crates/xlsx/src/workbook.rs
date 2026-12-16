//! `workbook.xml`: the sheet list, 1904 dates, defined names and the
//! calculation settings, read and patched.

use std::collections::HashMap;

use crate::Error;
use crate::refs;
use crate::xml::{self, Node};

pub(crate) const PART: &str = "workbook.xml";
pub(crate) const RELS_NS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

pub(crate) const TEMPLATE: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" ",
    "xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">",
    "<bookViews><workbookView/></bookViews><sheets/><calcPr calcId=\"191029\"/></workbook>"
);

/// Schema order of the children of `<workbook>`.
const ORDER: &[&str] = &[
    "fileVersion",
    "fileSharing",
    "workbookPr",
    "AlternateContent",
    "revisionPtr",
    "absPath",
    "workbookProtection",
    "bookViews",
    "sheets",
    "functionGroups",
    "externalReferences",
    "definedNames",
    "calcPr",
    "oleSize",
    "customWorkbookViews",
    "pivotCaches",
    "smartTagPr",
    "smartTagTypes",
    "webPublishing",
    "fileRecoveryPr",
    "webPublishObjects",
    "extLst",
];

#[derive(Clone, Debug)]
pub(crate) struct SheetRef {
    pub name: String,
    pub rel_id: String,
}

pub(crate) struct Info {
    pub date1904: bool,
    pub sheets: Vec<SheetRef>,
}

pub(crate) fn read(text: &str) -> Result<Info, Error> {
    let root = xml::root(text, PART)?;
    let mut info = Info {
        date1904: false,
        sheets: Vec::new(),
    };
    for child in xml::children(text, &root, PART)? {
        match child.local.as_str() {
            "workbookPr" => {
                let attrs = xml::tag_attrs(child.tag(text), PART)?;
                info.date1904 = matches!(xml::get(&attrs, "date1904"), Some("1" | "true"));
            }
            "sheets" => {
                for s in xml::children(text, &child, PART)? {
                    if s.local != "sheet" {
                        continue;
                    }
                    let attrs = xml::tag_attrs(s.tag(text), PART)?;
                    let name = xml::get(&attrs, "name")
                        .ok_or_else(|| Error::Xml(format!("{PART}: a sheet has no name")))?;
                    let rel_id = xml::get(&attrs, "id")
                        .ok_or_else(|| Error::Xml(format!("{PART}: sheet {name:?} has no r:id")))?;
                    info.sheets.push(SheetRef {
                        name: name.to_string(),
                        rel_id: rel_id.to_string(),
                    });
                }
            }
            _ => {}
        }
    }
    Ok(info)
}

/// A sheet in the saved workbook.
pub(crate) struct Entry {
    /// Index among the file's sheets, for one that was there.
    pub original: Option<usize>,
    pub name: String,
    /// Relationship Id of a new sheet.
    pub new_rel: Option<String>,
}

pub(crate) struct Changes<'a> {
    pub entries: &'a [Entry],
    /// The file's sheet names, by original index.
    pub original_names: &'a [String],
    pub structure: bool,
    pub recalc: bool,
    pub date1904: Option<bool>,
}

pub(crate) fn patch(text: &str, changes: &Changes<'_>) -> Result<String, Error> {
    let root = xml::root(text, PART)?;
    let children = xml::children(text, &root, PART)?;
    let p = root.prefix.clone();
    let mut edits = Vec::new();
    let find = |name: &str| children.iter().find(|c| c.local == name);

    if let Some(date1904) = changes.date1904 {
        let value = date1904.then_some("1");
        match find("workbookPr") {
            Some(node) => {
                let tag = xml::set_attrs(node.tag(text), &[("date1904", value)], PART)?;
                edits.push((node.start..node.tag_end, tag));
            }
            None if date1904 => {
                let at = xml::insert_at(&root, &children, ORDER, "workbookPr");
                edits.push((at..at, format!("<{p}workbookPr date1904=\"1\"/>")));
            }
            None => {}
        }
    }

    if changes.structure {
        let sheets = find("sheets").ok_or_else(|| Error::Xml(format!("{PART}: no <sheets>")))?;
        edits.push((sheets.range(), sheets_xml(text, &root, sheets, changes)?));

        // Where each original sheet went, for names scoped to a sheet.
        let mut moved: HashMap<usize, usize> = HashMap::new();
        for (i, e) in changes.entries.iter().enumerate() {
            if let Some(o) = e.original {
                moved.insert(o, i);
            }
        }
        let renames = renames(changes.entries, changes.original_names);
        if let Some(names) = find("definedNames") {
            edits.push((names.range(), defined_names(text, names, &moved, &renames)?));
        }
        if let Some(views) = find("bookViews") {
            for view in xml::children(text, views, PART)? {
                if view.local != "workbookView" {
                    continue;
                }
                let attrs = xml::tag_attrs(view.tag(text), PART)?;
                let remap = |name: &str| {
                    let old: usize = xml::get(&attrs, name)?.trim().parse().ok()?;
                    Some(moved.get(&old).copied().unwrap_or(0).to_string())
                };
                let active = remap("activeTab");
                let first = remap("firstSheet");
                let mut set: Vec<(&str, Option<&str>)> = Vec::new();
                if active.is_some() {
                    set.push(("activeTab", active.as_deref()));
                }
                if first.is_some() {
                    set.push(("firstSheet", first.as_deref()));
                }
                if !set.is_empty() {
                    let tag = xml::set_attrs(view.tag(text), &set, PART)?;
                    edits.push((view.start..view.tag_end, tag));
                }
            }
        }
    }

    if changes.recalc {
        match find("calcPr") {
            Some(node) => {
                let tag = xml::set_attrs(node.tag(text), &[("fullCalcOnLoad", Some("1"))], PART)?;
                edits.push((node.start..node.tag_end, tag));
            }
            None => {
                let at = xml::insert_at(&root, &children, ORDER, "calcPr");
                edits.push((at..at, format!("<{p}calcPr fullCalcOnLoad=\"1\"/>")));
            }
        }
    }
    Ok(xml::splice(text, edits))
}

/// Lowercased old sheet name to new name, or `None` for a removed sheet.
pub(crate) fn renames(
    entries: &[Entry],
    original_names: &[String],
) -> HashMap<String, Option<String>> {
    let mut out = HashMap::new();
    for (o, old) in original_names.iter().enumerate() {
        match entries.iter().find(|e| e.original == Some(o)) {
            None => {
                out.insert(old.to_lowercase(), None);
            }
            Some(e) if e.name != *old => {
                out.insert(old.to_lowercase(), Some(e.name.clone()));
            }
            Some(_) => {}
        }
    }
    out
}

/// Rewrites sheet names in the `<c:f>` formulas of a chart part. Returns
/// `None` when nothing refers to a changed sheet.
pub(crate) fn patch_chart(
    text: &str,
    renames: &HashMap<String, Option<String>>,
    part: &str,
) -> Result<Option<String>, Error> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::reader::Reader::from_str(text);
    let mut edits = Vec::new();
    let mut inside: Option<(usize, String)> = None;
    loop {
        let before = reader.buffer_position() as usize;
        let event = reader.read_event().map_err(|e| xml::xml_error(part, e))?;
        let after = reader.buffer_position() as usize;
        match &event {
            Event::Start(e) if e.local_name().as_ref() == "f" => {
                inside = Some((after, String::new()))
            }
            Event::End(e) if e.local_name().as_ref() == "f" => {
                if let Some((start, formula)) = inside.take() {
                    let new = refs::rename_sheets(&formula, renames);
                    if new != formula {
                        edits.push((start..before, xml::escape_text(&new)));
                    }
                }
            }
            Event::Eof => break,
            _ => {
                if let Some((_, formula)) = inside.as_mut() {
                    xml::push_text(&event, formula, part)?;
                }
            }
        }
    }
    Ok((!edits.is_empty()).then(|| xml::splice(text, edits)))
}

fn sheets_xml(
    text: &str,
    root: &Node,
    sheets: &Node,
    changes: &Changes<'_>,
) -> Result<String, Error> {
    let p = &sheets.prefix;
    let originals: Vec<Node> = xml::children(text, sheets, PART)?
        .into_iter()
        .filter(|n| n.local == "sheet")
        .collect();
    let mut max_id = 0u32;
    let mut id_attr = None;
    for n in &originals {
        for (k, v) in xml::tag_attrs(n.tag(text), PART)? {
            if k == "sheetId" {
                max_id = max_id.max(v.trim().parse().unwrap_or(0));
            }
            if xml::local_of(&k) == "id" && k.contains(':') {
                id_attr = Some(k);
            }
        }
    }
    // The prefix bound to the relationships namespace, declaring one if
    // the document has none.
    let (id_attr, declare) = match id_attr {
        Some(k) => (k, String::new()),
        None => {
            let bound = xml::tag_attrs(root.tag(text), PART)?
                .into_iter()
                .find(|(k, v)| k.starts_with("xmlns:") && v == RELS_NS)
                .map(|(k, _)| k["xmlns:".len()..].to_string());
            match bound {
                Some(prefix) => (format!("{prefix}:id"), String::new()),
                None => ("r:id".to_string(), format!(" xmlns:r=\"{RELS_NS}\"")),
            }
        }
    };
    let open = sheets
        .tag(text)
        .trim_end_matches("/>")
        .trim_end_matches('>');
    let mut out = format!("{open}>");
    for e in changes.entries {
        let original = e
            .original
            .and_then(|o| Some((originals.get(o)?, changes.original_names.get(o)?)));
        match original {
            Some((node, old)) => {
                if *old == e.name {
                    out.push_str(&text[node.range()]);
                } else {
                    let tag = xml::set_attrs(node.tag(text), &[("name", Some(&e.name))], PART)?;
                    out.push_str(&tag);
                    out.push_str(&text[node.tag_end..node.end]);
                }
            }
            None => {
                max_id += 1;
                out.push_str(&format!(
                    "<{p}sheet name=\"{}\" sheetId=\"{max_id}\"{declare} {id_attr}=\"{}\"/>",
                    xml::escape_attr(&e.name),
                    xml::escape_attr(e.new_rel.as_deref().unwrap_or_default())
                ));
            }
        }
    }
    out.push_str(&format!("</{p}sheets>"));
    Ok(out)
}

fn defined_names(
    text: &str,
    names: &Node,
    moved: &HashMap<usize, usize>,
    renames: &HashMap<String, Option<String>>,
) -> Result<String, Error> {
    let p = &names.prefix;
    let mut body = String::new();
    for n in xml::children(text, names, PART)? {
        if n.local != "definedName" {
            body.push_str(&text[n.range()]);
            continue;
        }
        let attrs = xml::tag_attrs(n.tag(text), PART)?;
        let mut tag = n.tag(text).to_string();
        if let Some(scope) = xml::get(&attrs, "localSheetId") {
            let Some(new) = scope
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|o| moved.get(&o))
            else {
                // Its sheet is gone, and the name with it.
                continue;
            };
            tag = xml::set_attrs(&tag, &[("localSheetId", Some(&new.to_string()))], PART)?;
        }
        let formula = element_text(text, &n)?;
        let rewritten = refs::rename_sheets(&formula, renames);
        if rewritten == formula {
            body.push_str(&tag);
            body.push_str(&text[n.tag_end..n.end]);
        } else {
            let open = tag.trim_end_matches("/>").trim_end_matches('>');
            body.push_str(&format!(
                "{open}>{}</{}definedName>",
                xml::escape_text(&rewritten),
                n.prefix
            ));
        }
    }
    if body.is_empty() {
        return Ok(String::new());
    }
    let open = names.tag(text).trim_end_matches("/>").trim_end_matches('>');
    Ok(format!("{open}>{body}</{p}definedNames>"))
}

fn element_text(text: &str, node: &Node) -> Result<String, Error> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::reader::Reader::from_str(&text[node.inner()]);
    let mut out = String::new();
    loop {
        let event = reader.read_event().map_err(|e| xml::xml_error(PART, e))?;
        if matches!(event, Event::Eof) {
            break;
        }
        xml::push_text(&event, &mut out, PART)?;
    }
    Ok(out)
}
