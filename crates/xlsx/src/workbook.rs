//! `workbook.xml`: the sheet list, 1904 dates, defined names and the
//! calculation settings, read and patched.

use std::collections::{BTreeMap, HashMap, HashSet};

use ed_model::sheet::{BookProtection, CellRange, CellRef, DefinedName, SheetState};

use crate::Error;
use crate::formulas::{self, Formulas};
use crate::protect;
use crate::refs;
use crate::tab;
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
pub(crate) const ORDER: &[&str] = &[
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
    pub state: SheetState,
    pub rel_id: String,
}

pub(crate) struct Info {
    pub date1904: bool,
    pub manual_calc: bool,
    pub sheets: Vec<SheetRef>,
    /// The sheet that was open.
    pub open: usize,
    pub names: Vec<FileName>,
    pub protection: BookProtection,
}

pub(crate) fn read(text: &str) -> Result<Info, Error> {
    let root = xml::root(text, PART)?;
    let mut info = Info {
        date1904: false,
        manual_calc: false,
        sheets: Vec::new(),
        open: 0,
        names: Vec::new(),
        protection: BookProtection::default(),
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
                        state: tab::state(&attrs),
                        rel_id: rel_id.to_string(),
                    });
                }
            }
            "bookViews" => {
                for view in xml::children(text, &child, PART)?.iter().take(1) {
                    let attrs = xml::tag_attrs(view.tag(text), PART)?;
                    let open = xml::get(&attrs, "activeTab").and_then(|v| v.trim().parse().ok());
                    info.open = open.unwrap_or(0);
                }
            }
            "definedNames" => info.names = read_names(text, &child)?,
            "workbookProtection" => {
                let attrs = xml::tag_attrs(child.tag(text), PART)?;
                info.protection = protect::read_book(&attrs);
            }
            "calcPr" => {
                let attrs = xml::tag_attrs(child.tag(text), PART)?;
                info.manual_calc = xml::get(&attrs, "calcMode") == Some("manual");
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
    pub state: SheetState,
    /// Relationship Id of a new sheet.
    pub new_rel: Option<String>,
}

pub(crate) struct Changes<'a> {
    pub entries: &'a [Entry],
    /// The file's sheet names, by original index.
    pub original_names: &'a [String],
    pub structure: bool,
    /// The sheet to open with, when it is not the one the file says.
    pub open: Option<usize>,
    pub recalc: bool,
    pub date1904: Option<bool>,
    pub manual_calc: Option<bool>,
    pub names: &'a [DefinedName],
    pub formulas: &'a Formulas<'a>,
    pub file_names: &'a [FileName],
    /// The filters that changed, by sheet; `None` for one taken away.
    pub filters: BTreeMap<usize, Option<CellRange>>,
    /// The protection, if it is another one.
    pub protection: Option<&'a BookProtection>,
}

pub(crate) fn patch(text: &str, changes: &Changes<'_>) -> Result<Option<String>, Error> {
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
    }

    if changes.structure || changes.open.is_some() {
        // Where each original sheet went, for names scoped to a sheet.
        let mut moved: HashMap<usize, usize> = HashMap::new();
        for (i, e) in changes.entries.iter().enumerate() {
            if let Some(o) = e.original {
                moved.insert(o, i);
            }
        }
        let views = match find("bookViews") {
            Some(views) => xml::children(text, views, PART)?,
            None => Vec::new(),
        };
        let new = changes
            .open
            .filter(|i| *i > 0 && find("bookViews").is_none());
        if let Some(i) = new {
            let at = xml::insert_at(&root, &children, ORDER, "bookViews");
            let view = format!("<{p}workbookView activeTab=\"{i}\"/>");
            edits.push((at..at, format!("<{p}bookViews>{view}</{p}bookViews>")));
        }
        let mut first_view = changes.open;
        for view in views {
            if view.local != "workbookView" {
                continue;
            }
            let open = first_view.take();
            let attrs = xml::tag_attrs(view.tag(text), PART)?;
            let remap = |name: &str| {
                let old: usize = xml::get(&attrs, name)?.trim().parse().ok()?;
                Some(moved.get(&old).copied().unwrap_or(0).to_string())
            };
            let active = remap("activeTab").and_then(|a| a.parse().ok()).unwrap_or(0);
            let active = open.unwrap_or(active);
            let active = tab::active(changes.entries, active);
            let active =
                (active > 0 || xml::get(&attrs, "activeTab").is_some()).then(|| active.to_string());
            let first = remap("firstSheet").map(|f| match (open, f.parse::<usize>()) {
                // Its tab has to show.
                (Some(open), Ok(first)) => first.min(open).to_string(),
                _ => f,
            });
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

    if let Some(protection) = changes.protection {
        let old = find("workbookProtection");
        let new = protect::book_xml(old.map(|n| n.tag(text)), &p, protection, PART)?;
        let at = xml::insert_at(&root, &children, ORDER, "workbookProtection");
        edits.push((old.map_or(at..at, Node::range), new));
    }

    if let Some(names) = defined_names(&p, changes)? {
        match find("definedNames") {
            Some(node) => edits.push((node.range(), names)),
            None => {
                let at = xml::insert_at(&root, &children, ORDER, "definedNames");
                edits.push((at..at, names));
            }
        }
    }

    if changes.recalc || changes.manual_calc.is_some() {
        let mut set = Vec::new();
        if changes.recalc {
            set.push(("fullCalcOnLoad", Some("1")));
        }
        if let Some(manual) = changes.manual_calc {
            set.push(("calcMode", manual.then_some("manual")));
        }
        match find("calcPr") {
            Some(node) => {
                let tag = xml::set_attrs(node.tag(text), &set, PART)?;
                edits.push((node.start..node.tag_end, tag));
            }
            None => {
                let at = xml::insert_at(&root, &children, ORDER, "calcPr");
                let tag = xml::set_attrs(&format!("<{p}calcPr/>"), &set, PART)?;
                edits.push((at..at, tag));
            }
        }
    }
    if edits.is_empty() {
        return Ok(None);
    }
    Ok(Some(xml::splice(text, edits)))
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
    let mut edits = Vec::new();
    for (at, formula) in crate::drawings::chart_refs(text, part)? {
        let new = refs::rename_sheets(&formula, renames);
        if new != formula {
            edits.push((at, xml::escape_text(&new)));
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
    for n in &originals {
        for (k, v) in xml::tag_attrs(n.tag(text), PART)? {
            if k == "sheetId" {
                max_id = max_id.max(v.trim().parse().unwrap_or(0));
            }
        }
    }
    // The prefix bound to the relationships namespace. Some programs declare
    // it on every sheet instead, where a new one does not see it.
    let mut around = xml::tag_attrs(sheets.tag(text), PART)?;
    around.extend(xml::tag_attrs(root.tag(text), PART)?);
    let strict = "http://purl.oclc.org/ooxml/officeDocument/relationships";
    let bound = around.iter().find_map(|(k, v)| {
        k.strip_prefix("xmlns:")
            .filter(|_| v == RELS_NS || v == strict)
    });
    let (id_attr, declare) = match bound {
        Some(prefix) => (format!("{prefix}:id"), String::new()),
        None => ("r:id".to_string(), format!(" xmlns:r=\"{RELS_NS}\"")),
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
                let state = tab::state(&xml::tag_attrs(node.tag(text), PART)?);
                if *old == e.name && state == e.state {
                    out.push_str(&text[node.range()]);
                } else {
                    let mut set = vec![("name", Some(e.name.as_str()))];
                    if state != e.state {
                        set.push(("state", tab::state_name(e.state)));
                    }
                    let tag = xml::set_attrs(node.tag(text), &set, PART)?;
                    out.push_str(&tag);
                    out.push_str(&text[node.tag_end..node.end]);
                }
            }
            None => {
                max_id += 1;
                let state = tab::state_name(e.state);
                let state = state.map_or(String::new(), |s| format!(" state=\"{s}\""));
                out.push_str(&format!(
                    "<{p}sheet name=\"{}\" sheetId=\"{max_id}\"{state}{declare} {id_attr}=\"{}\"/>",
                    xml::escape_attr(&e.name),
                    xml::escape_attr(e.new_rel.as_deref().unwrap_or_default())
                ));
            }
        }
    }
    out.push_str(&format!("</{p}sheets>"));
    Ok(out)
}

/// A name in the file.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FileName {
    pub name: DefinedName,
    /// Its start tag, for what the model does not know.
    tag: String,
}

fn read_names(text: &str, list: &Node) -> Result<Vec<FileName>, Error> {
    let mut out = Vec::new();
    for n in xml::children(text, list, PART)? {
        if n.local != "definedName" {
            continue;
        }
        let attrs = xml::tag_attrs(n.tag(text), PART)?;
        let scope = xml::get(&attrs, "localSheetId").map(|v| v.trim().parse::<usize>());
        let (Some(name), None | Some(Ok(_))) = (xml::get(&attrs, "name"), &scope) else {
            continue;
        };
        out.push(FileName {
            name: DefinedName {
                name: name.to_owned(),
                sheet: scope.and_then(Result::ok),
                formula: formulas::shown(xml::element_text(text, &n, PART)?),
                hidden: matches!(xml::get(&attrs, "hidden"), Some("1" | "true")),
            },
            tag: n.tag(text).to_owned(),
        });
    }
    Ok(out)
}

/// The names for the model: usable ones, each once, without those Excel
/// keeps for filters.
pub(crate) fn model_names(names: &[FileName], sheets: usize) -> Vec<DefinedName> {
    let mut seen = HashSet::new();
    let names = names.iter().map(|n| &n.name);
    names
        .filter(|n| n.name != FILTER_NAME && !n.name.is_empty())
        .filter(|n| n.sheet.is_none_or(|s| s < sheets))
        .filter(|n| seen.insert((n.sheet, n.name.to_lowercase())))
        .cloned()
        .collect()
}

/// What Excel calls the range of a sheet's filter.
pub(crate) const FILTER_NAME: &str = "_xlnm._FilterDatabase";

/// The names as they should be now, each with its place among the file's.
/// `filters` gives the new filter ranges of the sheets where they changed.
fn wanted_names(changes: &Changes<'_>) -> Vec<(DefinedName, Option<usize>)> {
    let renames = renames(changes.entries, changes.original_names);
    let old_sheet = |new: Option<usize>| match new {
        None => Some(None),
        Some(i) => changes.entries.get(i)?.original.map(Some),
    };
    let mut used = vec![false; changes.file_names.len()];
    let mut out = Vec::new();
    for n in changes.names {
        let scope = old_sheet(n.sheet);
        let lower = n.name.to_lowercase();
        let source = changes
            .file_names
            .iter()
            .position(|f| Some(f.name.sheet) == scope && f.name.name.to_lowercase() == lower);
        let source = source.filter(|i| !std::mem::replace(&mut used[*i], true));
        let mut n = n.clone();
        // Sheets renamed without following the names in the model.
        if source.is_some_and(|i| changes.file_names[i].name.formula == n.formula) {
            n.formula = refs::rename_sheets(&n.formula, &renames);
        }
        out.push((n, source));
    }
    for (i, f) in changes.file_names.iter().enumerate() {
        if f.name.name != FILTER_NAME {
            continue;
        }
        let new = changes
            .entries
            .iter()
            .position(|e| e.original.is_some() && e.original == f.name.sheet);
        let Some(new) = new.filter(|s| !changes.filters.contains_key(s)) else {
            continue;
        };
        if crate::tables_filter::is_marked(changes.names, new) {
            continue;
        }
        let mut n = f.name.clone();
        n.sheet = Some(new);
        n.formula = refs::rename_sheets(&n.formula, &renames);
        out.push((n, Some(i)));
    }
    for (sheet, range) in &changes.filters {
        let Some(r) = range else { continue };
        if crate::tables_filter::is_marked(changes.names, *sheet) {
            continue;
        }
        let cell = |row: u32, col: u32| format!("${}${}", refs::col_letters(col), row + 1);
        let sheet_name = refs::quote_sheet(&changes.entries[*sheet].name);
        let (a, b) = (cell(r.top, r.left), cell(r.bottom, r.right));
        let name = DefinedName {
            name: FILTER_NAME.to_owned(),
            sheet: Some(*sheet),
            formula: format!("{sheet_name}!{a}:{b}"),
            hidden: true,
        };
        out.push((name, None));
    }
    out.sort_by_key(|(_, source)| source.unwrap_or(usize::MAX));
    out
}

/// The `<definedNames>` element, empty without names; `None` if the file's
/// says the same.
fn defined_names(p: &str, changes: &Changes<'_>) -> Result<Option<String>, Error> {
    let wanted = wanted_names(changes);
    let same = wanted.len() == changes.file_names.len()
        && wanted
            .iter()
            .enumerate()
            .all(|(i, (n, source))| *source == Some(i) && *n == changes.file_names[i].name);
    if same {
        return Ok(None);
    }
    if wanted.is_empty() {
        return Ok(Some(String::new()));
    }
    let mut out = format!("<{p}definedNames>");
    let bare = format!("<{p}definedName>");
    for (n, source) in wanted {
        let tag = source.map_or(bare.as_str(), |i| &changes.file_names[i].tag);
        let was_hidden = source.is_some_and(|i| changes.file_names[i].name.hidden);
        let scope = n.sheet.map(|s| s.to_string());
        let mut set = vec![
            ("name", Some(n.name.as_str())),
            ("localSheetId", scope.as_deref()),
        ];
        if n.hidden != was_hidden {
            set.push(("hidden", n.hidden.then_some("1")));
        }
        out += &xml::open_tag(&xml::set_attrs(tag, &set, PART)?);
        let sheet = n.sheet.unwrap_or(0);
        let formula = changes
            .formulas
            .text(&n.formula, sheet, CellRef { row: 0, col: 0 });
        out += &format!("{}</{p}definedName>", xml::escape_text(&formula));
    }
    Ok(Some(out + &format!("</{p}definedNames>")))
}
