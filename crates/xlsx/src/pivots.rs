//! Pivot tables: a part for each with its arrangement, and the records that
//! several of them can share.
//!
//! What was not changed keeps its parts. A pivot table that was changed gets
//! its text anew, and the records it needs if those in the file do not fit.

use std::collections::HashSet;
use std::sync::Arc;

use ed_model::sheet::{Pivot, PivotField, PivotGroup, Workbook};
use ed_opc::Package;

use crate::links;
use crate::workbook::RELS_NS;
use crate::xml::{self, escape_attr};
use crate::{Error, MAIN_CT, replace};

mod cache;
mod definition;

use cache::Cache;

const TABLE_CT: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.pivotTable+xml";
const CACHE_CT: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.pivotCacheDefinition+xml";
const RECORDS_CT: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.pivotCacheRecords+xml";

/// Records in the file, for the pivot tables that name this id.
#[derive(Clone, Debug)]
pub(crate) struct FileCache {
    part: String,
    id: u32,
    cache: Cache,
    /// A pivot table that the model does not have needs them too.
    kept: bool,
}

/// A pivot table as it is in the file.
#[derive(Clone, Debug)]
pub(crate) struct FilePivot {
    link: String,
    part: String,
    /// Its place in the list of caches.
    cache: usize,
    pivot: Pivot,
}

/// The pivot tables of a sheet. Their records are added to `caches`.
pub(crate) fn read(
    package: &Package,
    sheet: &str,
    caches: &mut Vec<FileCache>,
    format: &dyn Fn(u32) -> String,
    date1904: bool,
) -> Result<Vec<FilePivot>, Error> {
    let mut out = Vec::new();
    for r in package.relationships(Some(sheet))? {
        if r.external || !r.rel_type.ends_with("/pivotTable") {
            continue;
        }
        let part = ed_opc::resolve_target(Some(sheet), &r.target)?;
        let Some(bytes) = package.part(&part) else {
            continue;
        };
        let text = xml::utf8(bytes, &part)?;
        let Some((_, source)) = links::linked(package, &part, "/pivotCacheDefinition")? else {
            continue;
        };
        if package.part(&source).is_none() {
            continue;
        }
        let cache = match caches.iter().position(|c| c.part == source) {
            Some(i) => i,
            None => {
                let root = xml::root(text, &part)?;
                let attrs = xml::tag_attrs(root.tag(text), &part)?;
                let id = xml::get(&attrs, "cacheId").and_then(|v| v.parse().ok());
                caches.push(FileCache {
                    cache: cache::read(package, &source, format, date1904)?,
                    part: source,
                    id: id.unwrap_or(0),
                    kept: false,
                });
                caches.len() - 1
            }
        };
        match definition::read(text, &caches[cache].cache, format, date1904, &part)? {
            Some(pivot) => out.push(FilePivot {
                link: r.id,
                part,
                cache,
                pivot,
            }),
            None => caches[cache].kept = true,
        }
    }
    Ok(out)
}

/// Puts the pivot tables on their sheets. One that does not fit there is
/// left out and stays in the file as it is.
pub(crate) fn place(
    workbook: &mut Workbook,
    sheets: &mut [Vec<FilePivot>],
    caches: &mut [FileCache],
) {
    let mut id = 0;
    for (sheet, list) in workbook.sheets.iter_mut().zip(sheets) {
        list.retain_mut(|p| {
            let range = p.pivot.full_range();
            let apart = |o: &Pivot| !o.full_range().intersects(&range);
            let fits = p.pivot.is_valid()
                && sheet.pivots.iter().all(apart)
                && sheet.tables.iter().all(|t| !t.range.intersects(&range));
            if fits {
                id += 1;
                p.pivot.id = id;
                sheet.pivots.push(p.pivot.clone());
            } else {
                caches[p.cache].kept = true;
            }
            fits
        });
    }
}

/// A sheet to write: its part, what the file had and what the model has.
pub(crate) type SheetPivots<'a> = (String, &'a [FilePivot], &'a [Pivot]);

/// Records that are in the new file.
struct Slot<'a> {
    part: Option<String>,
    id: u32,
    source: String,
    fields: Vec<PivotField>,
    data: Arc<ed_model::sheet::PivotCache>,
    listed: Vec<bool>,
    /// A pivot table whose records these are, when they must be written.
    write: Option<&'a Pivot>,
    /// Pivot tables that keep their text use it.
    fixed: bool,
    used: bool,
}

impl Slot<'_> {
    fn fits(&self, p: &Pivot) -> bool {
        let groups = |f: &PivotField| (f.name.clone(), f.group, f.base);
        self.source == p.source
            && self.fields.len() == p.fields.len()
            && self
                .fields
                .iter()
                .zip(&p.fields)
                .all(|(a, b)| groups(a) == groups(b))
            && (Arc::ptr_eq(&self.data, &p.cache) || self.data == p.cache)
    }
}

/// The fields whose values have to be listed for a pivot table: those on an
/// axis, and what groups are made of.
fn needed(p: &Pivot) -> Vec<bool> {
    let mut out = vec![false; p.cache.columns.len()];
    let grouped = p.fields.iter().enumerate();
    let grouped = grouped.filter(|(_, f)| f.group != PivotGroup::None);
    let bases = grouped.map(|(i, f)| f.base.unwrap_or(i));
    for f in definition::on_axes(p).chain(bases) {
        if let Some(l) = out.get_mut(f) {
            *l = true;
        }
    }
    out
}

/// Brings the pivot tables of all sheets to what the model says.
pub(crate) fn write(
    package: &mut Package,
    workbook_part: &str,
    caches: &[FileCache],
    sheets: &[SheetPivots<'_>],
    format_id: &mut dyn FnMut(&str) -> u32,
    date1904: bool,
) -> Result<(), Error> {
    let old_of = |old: &'_ [FilePivot], p: &Pivot| old.iter().position(|o| o.pivot.id == p.id);
    let mut slots: Vec<Slot<'_>> = caches
        .iter()
        .map(|c| Slot {
            part: Some(c.part.clone()),
            id: c.id,
            source: c.cache.source.clone(),
            fields: c.cache.fields.clone(),
            data: c.cache.data.clone(),
            listed: c.cache.listed.clone(),
            write: None,
            fixed: c.kept,
            used: c.kept,
        })
        .collect();
    let mut changed = Vec::new();
    let mut moved_sources = Vec::new();
    for (sheet, old, model) in sheets {
        for p in *model {
            let before = old_of(old, p).map(|i| &old[i]);
            if let Some(b) = before.filter(|b| b.pivot == *p || p.locked.is_some()) {
                slots[b.cache].fixed = true;
                slots[b.cache].used = true;
                if b.pivot.source != p.source {
                    moved_sources.push((b.cache, p.source.as_str()));
                }
                if b.pivot == *p {
                    continue;
                }
            }
            changed.push((sheet.as_str(), before, p));
        }
    }
    let mut jobs = Vec::new();
    for (sheet, before, p) in changed {
        if let Some(b) = before.filter(|_| p.locked.is_some()) {
            jobs.push((sheet, before, p, b.cache));
            continue;
        }
        let listed = needed(p);
        let slot = match slots.iter().position(|s| s.fits(p)) {
            Some(i) => i,
            None => {
                let own = before.map(|b| b.cache);
                // Records nobody else needs are replaced.
                let free = own.filter(|i| !slots[*i].fixed && !slots[*i].used);
                let i = free.unwrap_or(slots.len());
                let id = slots
                    .iter()
                    .map(|s| s.id)
                    .max()
                    .unwrap_or(0)
                    .saturating_add(1);
                let new = Slot {
                    part: free.and_then(|i| slots[i].part.clone()),
                    id: free.map_or(id, |i| slots[i].id),
                    source: p.source.clone(),
                    fields: p.fields.clone(),
                    data: p.cache.clone(),
                    listed: vec![false; p.cache.columns.len()],
                    write: Some(p),
                    fixed: false,
                    used: true,
                };
                match free {
                    Some(i) => slots[i] = new,
                    None => slots.push(new),
                }
                i
            }
        };
        let s = &mut slots[slot];
        s.used = true;
        s.listed
            .resize(p.cache.columns.len().max(s.listed.len()), false);
        for (have, need) in s.listed.iter_mut().zip(listed) {
            if need && !*have {
                *have = true;
                s.write = Some(p);
            }
        }
        jobs.push((sheet, before, p, slot));
    }

    let mut added = Vec::new();
    for s in &mut slots {
        let Some(p) = s.write else { continue };
        let (part, records) = match &s.part {
            Some(part) => (
                part.clone(),
                links::linked(package, part, "/pivotCacheRecords")?,
            ),
            None => {
                let part = links::free_name(package, "/xl/pivotCache/pivotCacheDefinition", ".xml");
                package.set_part(&part, CACHE_CT, "<pivotCacheDefinition/>")?;
                let link = links::link(package, workbook_part, &part, "pivotCacheDefinition")?;
                added.push((s.id, link));
                (part, None)
            }
        };
        let (link, records) = match records {
            Some(found) => found,
            None => {
                let new = links::free_name(package, "/xl/pivotCache/pivotCacheRecords", ".xml");
                package.set_part(&new, RECORDS_CT, "<pivotCacheRecords/>")?;
                (links::link(package, &part, &new, "pivotCacheRecords")?, new)
            }
        };
        let old = package.part(&part).filter(|_| s.part.is_some());
        let old = old.map(|b| xml::utf8(b, &part)).transpose()?;
        let (text, list) = cache::write(p, &s.listed, old, &link, format_id, date1904, &part)?;
        replace(package, &part, CACHE_CT, text)?;
        replace(package, &records, RECORDS_CT, list)?;
        s.part = Some(part);
    }
    for (i, source) in moved_sources {
        // A pivot table that is only kept follows its data all the same.
        if slots[i].write.is_none()
            && let Some(part) = &slots[i].part
            && !source.is_empty()
        {
            move_source(package, part, source)?;
        }
    }
    for (sheet, before, p, slot) in jobs {
        let id = slots[slot].id;
        let listed = slots[slot].listed.as_slice();
        let Some(cache_part) = slots[slot].part.clone() else {
            continue;
        };
        let part = match before {
            Some(b) => {
                let text = xml::utf8(package.part(&b.part).unwrap_or_default(), &b.part)?;
                let old = Some((text, &b.pivot));
                let new = definition::write(old, p, id, listed, format_id, date1904, &b.part)?;
                replace(package, &b.part, TABLE_CT, new)?;
                b.part.clone()
            }
            None => {
                let part = links::free_name(package, "/xl/pivotTables/pivotTable", ".xml");
                let new = definition::write(None, p, id, listed, format_id, date1904, &part)?;
                package.set_part(&part, TABLE_CT, new)?;
                links::link(package, sheet, &part, "pivotTable")?;
                part
            }
        };
        let link = links::linked(package, &part, "/pivotCacheDefinition")?;
        if link.as_ref().is_none_or(|(_, to)| *to != cache_part) {
            if let Some((id, _)) = link {
                package.remove_relationship(Some(&part), &id)?;
            }
            links::link(package, &part, &cache_part, "pivotCacheDefinition")?;
        }
    }
    for (sheet, old, model) in sheets {
        let gone = old
            .iter()
            .filter(|o| model.iter().all(|p| p.id != o.pivot.id));
        let gone: Vec<String> = gone.map(|o| o.link.clone()).collect();
        links::unlink(package, sheet, &gone)?;
    }
    // Slicers use records without a pivot table that says so.
    let slicers = package.part_names().into_iter().any(|n| {
        let kind = package.content_type(n);
        kind.is_some_and(|t| t.contains("slicerCache") || t.contains("timelineCache"))
    });
    let unused = slots.iter().filter(|s| !s.used && !slicers);
    let unused: HashSet<String> = unused.filter_map(|s| s.part.clone()).collect();
    list_caches(package, workbook_part, &added, &unused)
}

/// Writes where the data is now into the definition of the records.
fn move_source(package: &mut Package, part: &str, source: &str) -> Result<(), Error> {
    let bytes = package.part(part).ok_or(Error::Missing("pivot cache"))?;
    let text = xml::utf8(bytes, part)?;
    let root = xml::root(text, part)?;
    let mut edits = Vec::new();
    for n in xml::children(text, &root, part)? {
        if n.local != "cacheSource" {
            continue;
        }
        for s in xml::children(text, &n, part)? {
            if s.local == "worksheetSource" {
                let attrs = cache::source_attrs(source);
                let attrs: Vec<_> = attrs.iter().map(|(k, v)| (*k, v.as_deref())).collect();
                let tag = xml::set_attrs(s.tag(text), &attrs, part)?;
                edits.push((s.start..s.tag_end, tag));
            }
        }
    }
    let new = xml::splice(text, edits);
    replace(package, part, CACHE_CT, new)
}

/// Brings the list of records in the workbook up to date.
fn list_caches(
    package: &mut Package,
    workbook_part: &str,
    added: &[(u32, String)],
    unused: &HashSet<String>,
) -> Result<(), Error> {
    if added.is_empty() && unused.is_empty() {
        return Ok(());
    }
    let mut gone = Vec::new();
    for r in package.relationships(Some(workbook_part))? {
        if !r.external && r.rel_type.ends_with("/pivotCacheDefinition") {
            let part = ed_opc::resolve_target(Some(workbook_part), &r.target)?;
            if unused.contains(&part) {
                gone.push(r.id);
            }
        }
    }
    let bytes = package
        .part(workbook_part)
        .ok_or(Error::Missing("workbook part"))?;
    let text = xml::utf8(bytes, workbook_part)?;
    let root = xml::root(text, workbook_part)?;
    let children = xml::children(text, &root, workbook_part)?;
    let p = root.prefix.as_str();
    let old = children.iter().find(|n| n.local == "pivotCaches");
    let mut list = String::new();
    if let Some(old) = old {
        for c in xml::children(text, old, workbook_part)? {
            let attrs = xml::tag_attrs(c.tag(text), workbook_part)?;
            let link = attrs.iter().find(|(k, _)| k.ends_with(":id"));
            if link.is_none_or(|(_, id)| !gone.contains(id)) {
                list += &text[c.range()];
            }
        }
    }
    for (id, link) in added {
        let link = escape_attr(link);
        list += &format!("<{p}pivotCache xmlns:r=\"{RELS_NS}\" cacheId=\"{id}\" r:id=\"{link}\"/>");
    }
    let new = match list.is_empty() {
        true => String::new(),
        false => format!("<{p}pivotCaches>{list}</{p}pivotCaches>"),
    };
    let at = match old {
        Some(n) => n.range(),
        None => {
            let at = xml::insert_at(&root, &children, crate::workbook::ORDER, "pivotCaches");
            at..at
        }
    };
    let text = xml::splice(text, vec![(at, new)]);
    replace(package, workbook_part, MAIN_CT, text)?;
    links::unlink(package, workbook_part, &gone)
}
