//! Excel workbooks (.xlsx): read into [`Workbook`], saved as a patch.
//!
//! [`open`] reads a file into the model and keeps the package it came from
//! in an [`XlsxFile`]. [`XlsxFile::save`] writes the model back by changing
//! only the cells, styles, column widths and sheets that differ from what
//! was read; every other part, and every unchanged row and cell inside a
//! changed sheet, keeps its bytes. Charts, images, conditional formatting,
//! comments and anything else the model does not represent survive.
//!
//! Sheets are matched to the file's sheets by [`SheetOrigins`]: feed it the
//! sheet operations that the user applies, or let [`XlsxFile::save`] match
//! by name.

mod arrays;
mod cell_links;
mod drawings;
mod formulas;
mod links;
mod notes;
mod outline;
mod page_setup;
mod parts;
mod pivots;
mod protect;
mod refs;
mod rules;
mod shapes;
mod sheet;
mod sparks;
mod strings;
mod styles;
mod tab;
mod tables;
mod tables_filter;
mod threads;
mod workbook;
mod xml;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use ed_model::sheet::{
    BookProtection, CellLink, CellRange, DefinedName, Sheet, SheetState, Style, Workbook,
};
use ed_model::sheet_ops::{SheetError, SheetOp};
use ed_opc::{Package, Relationship, resolve_target};
use thiserror::Error;

use crate::arrays::Dynamic;
use crate::formulas::Formulas;
use crate::links::Links;
use crate::pivots::{FileCache, FilePivot};
use crate::strings::{SharedStrings, StringWriter};
use crate::styles::{Palette, StyleWriter, Styles};
use crate::tables::FileTable;

pub(crate) const REL_BASE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
pub(crate) const MAIN_NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const MAIN_CT: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml";
const SHEET_CT: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";
const STYLES_CT: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml";
const STRINGS_CT: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml";

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Package(#[from] ed_opc::Error),
    #[error("malformed XML in {0}")]
    Xml(String),
    #[error("the file has no {0}")]
    Missing(&'static str),
    #[error("the workbook breaks a limit: {0}")]
    Limits(#[from] SheetError),
    #[error("a workbook needs at least one sheet")]
    NoSheets,
    #[error("sheet origins do not fit this file: {0}")]
    BadOrigins(String),
}

/// For each sheet of the model, the index of the file's sheet it came from,
/// or `None` for a sheet added since.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetOrigins(pub Vec<Option<usize>>);

impl SheetOrigins {
    /// Follows an operation applied to the workbook, undo and redo included.
    pub fn track(&mut self, op: &SheetOp) {
        let v = &mut self.0;
        match op {
            SheetOp::AddSheet { index, .. } if *index <= v.len() => v.insert(*index, None),
            SheetOp::RemoveSheet { index, .. } if *index < v.len() => {
                v.remove(*index);
            }
            SheetOp::MoveSheet { from, to } if *from < v.len() => {
                let s = v.remove(*from);
                v.insert((*to).min(v.len()), s);
            }
            SheetOp::Batch(ops) => ops.iter().for_each(|op| self.track(op)),
            _ => {}
        }
    }
}

#[derive(Clone, Debug)]
struct OriginalSheet {
    name: String,
    state: SheetState,
    rel_id: String,
    /// The worksheet part; `None` for a chart sheet or other kind, which
    /// the model shows as an empty sheet and is never rewritten.
    part: Option<String>,
    filter: Option<CellRange>,
    links: Vec<CellLink>,
    tables: Vec<FileTable>,
    pivots: Vec<FilePivot>,
}

/// The file a workbook was read from, kept for saving.
#[derive(Clone, Debug)]
pub struct XlsxFile {
    package: Package,
    workbook_part: String,
    sheets: Vec<OriginalSheet>,
    strings: SharedStrings,
    strings_part: Option<String>,
    styles: Styles,
    styles_part: Option<String>,
    baseline_styles: Vec<Style>,
    date1904: bool,
    manual_calc: bool,
    names: Vec<workbook::FileName>,
    /// The names as the model got them.
    model_names: Vec<DefinedName>,
    protection: BookProtection,
    pivot_caches: Vec<FileCache>,
}

/// Reads a workbook.
pub fn open(bytes: &[u8]) -> Result<(Workbook, XlsxFile), Error> {
    let package = Package::open(bytes)?;
    let workbook_part = package
        .relationships(None)?
        .into_iter()
        .find(|r| !r.external && r.rel_type.ends_with("/officeDocument"))
        .map(|r| resolve_target(None, &r.target))
        .transpose()?
        .ok_or(Error::Missing("workbook"))?;
    let text = xml::utf8(
        package
            .part(&workbook_part)
            .ok_or(Error::Missing("workbook part"))?,
        workbook::PART,
    )?;
    let info = workbook::read(text)?;

    let rels = package.relationships(Some(&workbook_part))?;
    let target_of = |suffix: &str| -> Result<Option<String>, Error> {
        match rels
            .iter()
            .find(|r| !r.external && r.rel_type.ends_with(suffix))
        {
            Some(r) => Ok(Some(resolve_target(Some(&workbook_part), &r.target)?)),
            None => Ok(None),
        }
    };
    let part_text = |name: &Option<String>, what: &str| -> Result<Option<&str>, Error> {
        match name.as_deref().and_then(|n| package.part(n)) {
            Some(bytes) => Ok(Some(xml::utf8(bytes, what)?)),
            None => Ok(None),
        }
    };

    let strings_part = target_of("/sharedStrings")?;
    let strings = match part_text(&strings_part, "sharedStrings.xml")? {
        Some(t) => SharedStrings::parse(t)?,
        None => SharedStrings::default(),
    };
    let mut palette = Palette::default();
    if let Some(t) = part_text(&target_of("/theme")?, "theme")? {
        palette.theme = styles::theme_colors(t, "theme")?;
    }
    let styles_part = target_of("/styles")?;
    let styles = match part_text(&styles_part, styles::PART)? {
        Some(t) => Styles::parse(t, &palette)?.0,
        None => Styles::template(),
    };
    let baseline_styles = styles.model();

    let mut sheets = Vec::new();
    let mut model_sheets = Vec::new();
    let mut sheet_tables = Vec::new();
    let mut sheet_pivots = Vec::new();
    let mut pivot_caches = Vec::new();
    let format = |id| styles.format_code(id);
    for s in &info.sheets {
        let rel = rels
            .iter()
            .find(|r| r.id == s.rel_id)
            .ok_or_else(|| Error::Xml(format!("sheet {:?} has no relationship", s.name)))?;
        let part = if rel.rel_type.ends_with("/worksheet") && !rel.external {
            Some(resolve_target(Some(&workbook_part), &rel.target)?)
        } else {
            None
        };
        let (mut sheet, raw_links) = match &part {
            Some(name) => {
                let bytes = package.part(name).ok_or(Error::Missing("worksheet part"))?;
                let ctx = sheet::Context {
                    strings: &strings,
                    xf_count: styles.xf_count(),
                    date1904: info.date1904,
                    part: name,
                    looks: &styles.looks,
                    palette: &styles.palette,
                };
                sheet::read(xml::utf8(bytes, name)?, &ctx, s.name.clone())?
            }
            None => {
                let name = s.name.clone();
                let sheet = Sheet {
                    name,
                    ..Sheet::default()
                };
                (sheet, Vec::new())
            }
        };
        if let Some(name) = &part {
            sheet.comments = notes::read(&package, name)?;
            sheet.drawings = drawings::read(&package, name)?;
            sheet.links = cell_links::resolve(&package, name, raw_links)?;
            (sheet.screen.background, sheet.page.header.pictures) =
                page_setup::read_pictures(&package, name)?;
        }
        let list = part.as_deref().map(|name| tables::read(&package, name));
        sheet_tables.push(list.transpose()?.unwrap_or_default());
        let list = part
            .as_deref()
            .map(|name| pivots::read(&package, name, &mut pivot_caches, &format, info.date1904));
        sheet_pivots.push(list.transpose()?.unwrap_or_default());
        sheet.tab.state = s.state;
        let filter = sheet.filter.as_ref().map(|f| f.range);
        let links = sheet.links.clone();
        model_sheets.push(sheet);
        sheets.push(OriginalSheet {
            filter,
            links,
            tables: Vec::new(),
            pivots: Vec::new(),
            name: s.name.clone(),
            state: s.state,
            rel_id: s.rel_id.clone(),
            part,
        });
    }
    let mut workbook = Workbook {
        sheets: model_sheets,
        styles: baseline_styles.clone(),
        date1904: info.date1904,
        manual_calc: info.manual_calc,
        names: workbook::model_names(&info.names, info.sheets.len()),
        theme: styles.palette.model_theme(),
        cell_styles: styles.named(),
        protection: info.protection.clone(),
    };
    tables::place(&mut workbook, &mut sheet_tables);
    pivots::place(&mut workbook, &mut sheet_pivots, &mut pivot_caches);
    let parts = sheet_tables.into_iter().zip(sheet_pivots);
    for (sheet, (tables, pivots)) in sheets.iter_mut().zip(parts) {
        (sheet.tables, sheet.pivots) = (tables, pivots);
    }
    for (i, s) in sheets.iter().enumerate() {
        if let Some((part, bytes)) = s.part.as_ref().and_then(|p| Some((p, package.part(p)?))) {
            let text = xml::utf8(bytes, part)?;
            let found = tables_filter::name_of(text, part, i, &workbook.sheets[i], &info.names)?;
            workbook.names.extend(found);
        }
    }
    workbook.check_limits()?;
    let file = XlsxFile {
        model_names: workbook.names.clone(),
        package,
        workbook_part,
        sheets,
        strings,
        strings_part,
        styles,
        styles_part,
        baseline_styles,
        date1904: info.date1904,
        manual_calc: info.manual_calc,
        names: info.names,
        protection: info.protection,
        pivot_caches,
    };
    Ok((workbook, file))
}

/// Writes a workbook made from nothing.
pub fn save_new(workbook: &Workbook) -> Result<Vec<u8>, Error> {
    XlsxFile::new()?.save(workbook)
}

impl XlsxFile {
    /// An empty file without sheets, for a workbook made from nothing.
    pub fn new() -> Result<XlsxFile, Error> {
        let mut package = Package::new();
        let workbook_part = "/xl/workbook.xml".to_string();
        package.set_part(&workbook_part, MAIN_CT, workbook::TEMPLATE)?;
        package.add_relationship(
            None,
            Relationship {
                id: "rId1".into(),
                rel_type: format!("{REL_BASE}officeDocument"),
                target: "xl/workbook.xml".into(),
                external: false,
            },
        )?;
        package.set_part("/xl/styles.xml", STYLES_CT, styles::TEMPLATE)?;
        package.add_relationship(
            Some(&workbook_part),
            Relationship {
                id: "rId1".into(),
                rel_type: format!("{REL_BASE}styles"),
                target: "styles.xml".into(),
                external: false,
            },
        )?;
        let styles = Styles::template();
        Ok(XlsxFile {
            package,
            workbook_part,
            sheets: Vec::new(),
            strings: SharedStrings::default(),
            strings_part: None,
            baseline_styles: styles.model(),
            styles,
            styles_part: Some("/xl/styles.xml".into()),
            date1904: false,
            manual_calc: false,
            names: Vec::new(),
            model_names: Vec::new(),
            protection: BookProtection::default(),
            pivot_caches: Vec::new(),
        })
    }

    /// Each model sheet as it was read: sheet `i` came from file sheet `i`.
    pub fn sheet_origins(&self) -> SheetOrigins {
        SheetOrigins((0..self.sheets.len()).map(Some).collect())
    }

    /// Saves, matching the model's sheets to the file's by name. A sheet
    /// renamed while the number of sheets stayed the same is matched by
    /// position among those left over.
    pub fn save(&self, workbook: &Workbook) -> Result<Vec<u8>, Error> {
        let mut origins = vec![None; workbook.sheets.len()];
        let mut used = vec![false; self.sheets.len()];
        self.match_by_name(workbook, &mut origins, &mut used);
        let free: Vec<usize> = (0..self.sheets.len()).filter(|&o| !used[o]).collect();
        let open: Vec<usize> = (0..origins.len())
            .filter(|&i| origins[i].is_none())
            .collect();
        if free.len() == open.len() {
            for (i, o) in open.into_iter().zip(free) {
                origins[i] = Some(o);
            }
        }
        self.save_with_origins(workbook, &SheetOrigins(origins))
    }

    fn match_by_name(&self, workbook: &Workbook, origins: &mut [Option<usize>], used: &mut [bool]) {
        for (i, s) in workbook.sheets.iter().enumerate() {
            if origins[i].is_some() {
                continue;
            }
            let lower = s.name.to_lowercase();
            if let Some(o) = (0..self.sheets.len())
                .find(|&o| !used[o] && self.sheets[o].name.to_lowercase() == lower)
            {
                origins[i] = Some(o);
                used[o] = true;
            }
        }
    }

    /// Saves with an explicit sheet mapping. A new sheet with the name of a
    /// file sheet that is otherwise unused (a removal that was undone) takes
    /// that sheet's place, so its charts and other content come back.
    pub fn save_with_origins(
        &self,
        workbook: &Workbook,
        origins: &SheetOrigins,
    ) -> Result<Vec<u8>, Error> {
        let mut origins = origins.0.clone();
        if origins.len() != workbook.sheets.len() {
            return Err(Error::BadOrigins(format!(
                "{} origins for {} sheets",
                origins.len(),
                workbook.sheets.len()
            )));
        }
        let mut used = vec![false; self.sheets.len()];
        for o in origins.iter().flatten() {
            if *o >= used.len() || used[*o] {
                return Err(Error::BadOrigins(format!(
                    "sheet {o} is used twice or not there"
                )));
            }
            used[*o] = true;
        }
        self.match_by_name(workbook, &mut origins, &mut used);
        workbook.check_limits()?;
        if workbook.sheets.is_empty() {
            return Err(Error::NoSheets);
        }
        self.write(workbook, &origins)
    }

    fn write(&self, workbook: &Workbook, origins: &[Option<usize>]) -> Result<Vec<u8>, Error> {
        let mut package = self.package.clone();
        let mut styles = StyleWriter::new(&self.styles, &self.baseline_styles, &workbook.styles)?;
        let mut strings = StringWriter::new(&self.strings);
        let mut links = Links::default();
        let formulas = Formulas::new(workbook);
        let metadata = links::linked(&package, &self.workbook_part, "/sheetMetadata")?.map(|m| m.1);
        let mut dynamic = {
            let bytes = metadata.as_deref().and_then(|m| package.part(m));
            Dynamic::new(bytes.map(|b| xml::utf8(b, "metadata.xml")).transpose()?)?
        };
        let mut cells_changed = false;
        let wb_part = self.workbook_part.clone();
        let wb_dir = wb_part.rsplit_once('/').map_or("", |(d, _)| d).to_string();
        let mut entries = Vec::new();
        let mut with_pivots: Vec<pivots::SheetPivots<'_>> = Vec::new();
        let mut parts = Vec::new();
        let mut next_sheet = 1;

        for (i, model) in workbook.sheets.iter().enumerate() {
            let original = origins[i];
            if let Some(o) = original {
                if let Some(part) = &self.sheets[o].part {
                    parts.push((i, Some(o), part.clone()));
                    links.elements.clear();
                    notes::write(&mut package, part, &model.comments, o + 1, &mut links)?;
                    drawings::write(&mut package, part, &model.drawings, &mut links)?;
                    page_setup::write_pictures(&mut package, part, model, &mut links)?;
                    let old = &self.sheets[o].links;
                    cell_links::write(&mut package, part, old, &model.links, &mut links)?;
                    with_pivots.push((part.clone(), &self.sheets[o].pivots, &model.pivots));
                    let old = &self.sheets[o].tables;
                    let spelled = formulas.sheet(i);
                    tables::write(&mut package, part, old, model, spelled, &mut links)?;
                    let bytes = package.part(part).ok_or(Error::Missing("worksheet part"))?;
                    let text = xml::utf8(bytes, part)?;
                    let ctx = self.context(part);
                    if let Some(p) = sheet::patch(
                        text,
                        &ctx,
                        model,
                        &links,
                        formulas.sheet(i),
                        &mut styles,
                        &mut strings,
                        &mut dynamic,
                    )? {
                        cells_changed |= p.values_changed;
                        replace(&mut package, part, SHEET_CT, p.text)?;
                    }
                }
                entries.push(workbook::Entry {
                    original,
                    name: model.name.clone(),
                    state: model.tab.state,
                    new_rel: None,
                });
                continue;
            }
            let name = loop {
                let name = format!("{wb_dir}/worksheets/sheet{next_sheet}.xml");
                next_sheet += 1;
                if package.part(&name).is_none() {
                    break name;
                }
            };
            package.set_part(&name, SHEET_CT, sheet::TEMPLATE)?;
            parts.push((i, None, name.clone()));
            let block = self.sheets.len() + i + 1;
            links.elements.clear();
            notes::write(&mut package, &name, &model.comments, block, &mut links)?;
            drawings::write(&mut package, &name, &model.drawings, &mut links)?;
            page_setup::write_pictures(&mut package, &name, model, &mut links)?;
            cell_links::write(&mut package, &name, &[], &model.links, &mut links)?;
            let spelled = formulas.sheet(i);
            tables::write(&mut package, &name, &[], model, spelled, &mut links)?;
            with_pivots.push((name.clone(), &[], &model.pivots));
            let ctx = self.context(&name);
            let template = sheet::TEMPLATE;
            if let Some(p) = sheet::patch(
                template,
                &ctx,
                model,
                &links,
                formulas.sheet(i),
                &mut styles,
                &mut strings,
                &mut dynamic,
            )? {
                cells_changed |= model.cells.values().any(|c| c.formula.is_some());
                replace(&mut package, &name, SHEET_CT, p.text)?;
            }
            let id = package.unused_relationship_id(Some(&wb_part))?;
            package.add_relationship(
                Some(&wb_part),
                Relationship {
                    id: id.clone(),
                    rel_type: format!("{REL_BASE}worksheet"),
                    target: relative(&wb_dir, &name),
                    external: false,
                },
            )?;
            entries.push(workbook::Entry {
                original: None,
                name: model.name.clone(),
                state: model.tab.state,
                new_rel: Some(id),
            });
        }

        for (i, original, part) in &parts {
            let on = tables_filter::is_marked(&workbook.names, *i);
            let was = original.is_some_and(|o| tables_filter::is_marked(&self.model_names, o));
            if on || was {
                let bytes = package.part(part).ok_or(Error::Missing("worksheet part"))?;
                let new = tables_filter::mark(xml::utf8(bytes, part)?, part, on)?;
                if let Some(new) = new {
                    replace(&mut package, part, SHEET_CT, new)?;
                }
            }
        }
        pivots::write(
            &mut package,
            &wb_part,
            &self.pivot_caches,
            &with_pivots,
            &mut |code| styles.format_id(code),
            workbook.date1904,
        )?;
        if let Some(text) = dynamic.text.filter(|_| dynamic.used) {
            match &metadata {
                Some(part) if package.part(part).is_some() => {
                    replace(&mut package, part, arrays::CT, text)?
                }
                _ => self.add_part(
                    &mut package,
                    "metadata.xml",
                    arrays::CT,
                    "sheetMetadata",
                    text,
                )?,
            }
        }
        if let Some(text) = styles.finish()? {
            match &self.styles_part {
                Some(part) if package.part(part).is_some() => {
                    replace(&mut package, part, STYLES_CT, text)?
                }
                _ => self.add_part(&mut package, "styles.xml", STYLES_CT, "styles", text)?,
            }
        }
        if strings.has_additions() {
            let existing = self
                .strings_part
                .as_deref()
                .and_then(|p| package.part(p))
                .map(|b| xml::utf8(b, "sharedStrings.xml"))
                .transpose()?;
            let text = strings.finish(existing)?;
            match (&self.strings_part, existing.is_some()) {
                (Some(part), true) => replace(&mut package, part, STRINGS_CT, text)?,
                _ => self.add_part(
                    &mut package,
                    "sharedStrings.xml",
                    STRINGS_CT,
                    "sharedStrings",
                    text,
                )?,
            }
        }

        let removed: Vec<usize> = (0..self.sheets.len())
            .filter(|o| !origins.contains(&Some(*o)))
            .collect();
        let in_order = origins.len() == self.sheets.len()
            && origins.iter().enumerate().all(|(i, o)| *o == Some(i));
        let renamed = entries
            .iter()
            .any(|e| e.original.is_some_and(|o| self.sheets[o].name != e.name));
        let hidden = entries
            .iter()
            .any(|e| e.original.is_some_and(|o| self.sheets[o].state != e.state));
        let structure = !in_order || renamed || hidden;
        let names_changed = workbook.names != self.model_names;
        let recalc = cells_changed || !removed.is_empty() || renamed || names_changed;
        let filters: BTreeMap<usize, Option<CellRange>> = workbook
            .sheets
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let new = s.filter.as_ref().map(|f| f.range);
                let old = origins[i].and_then(|o| self.sheets[o].filter);
                (new != old).then_some((i, new))
            })
            .collect();
        let date_changed = workbook.date1904 != self.date1904;
        let calc_changed = workbook.manual_calc != self.manual_calc;
        let protection = (workbook.protection != self.protection).then_some(&workbook.protection);

        let marked = date_changed || calc_changed || protection.is_some();
        if structure || recalc || marked || !filters.is_empty() {
            let text = xml::utf8(
                package
                    .part(&wb_part)
                    .ok_or(Error::Missing("workbook part"))?,
                workbook::PART,
            )?;
            let names: Vec<String> = self.sheets.iter().map(|s| s.name.clone()).collect();
            let changes = workbook::Changes {
                entries: &entries,
                original_names: &names,
                structure,
                recalc,
                date1904: date_changed.then_some(workbook.date1904),
                manual_calc: calc_changed.then_some(workbook.manual_calc),
                names: &workbook.names,
                formulas: &formulas,
                file_names: &self.names,
                filters,
                protection,
            };
            if let Some(new) = workbook::patch(text, &changes)? {
                replace(&mut package, &wb_part, MAIN_CT, new)?;
            }
            let renames = workbook::renames(&entries, &names);
            if !renames.is_empty() {
                rewrite_charts(&mut package, &renames, &links.charts)?;
            }
        }
        if recalc || structure {
            self.remove_calc_chain(&mut package)?;
        }
        if !removed.is_empty() {
            let ids: Vec<String> = removed
                .iter()
                .map(|o| self.sheets[*o].rel_id.clone())
                .collect();
            links::unlink(&mut package, &wb_part, &ids)?;
        }
        Ok(package.save()?)
    }

    fn context<'a>(&'a self, part: &'a str) -> sheet::Context<'a> {
        sheet::Context {
            strings: &self.strings,
            xf_count: self.styles.xf_count(),
            date1904: self.date1904,
            part,
            looks: &self.styles.looks,
            palette: &self.styles.palette,
        }
    }

    /// Adds a part next to the workbook, linked from it.
    fn add_part(
        &self,
        package: &mut Package,
        file: &str,
        content_type: &str,
        rel: &str,
        text: String,
    ) -> Result<(), Error> {
        let dir = self.workbook_part.rsplit_once('/').map_or("", |(d, _)| d);
        let name = format!("{dir}/{file}");
        package.set_part(&name, content_type, text)?;
        let id = package.unused_relationship_id(Some(&self.workbook_part))?;
        package.add_relationship(
            Some(&self.workbook_part),
            Relationship {
                id,
                rel_type: format!("{REL_BASE}{rel}"),
                target: file.to_string(),
                external: false,
            },
        )?;
        Ok(())
    }

    /// The calculation chain lists formula cells in the order Excel last
    /// computed them; after edits it is wrong, and Excel rebuilds it.
    fn remove_calc_chain(&self, package: &mut Package) -> Result<(), Error> {
        let wb = self.workbook_part.as_str();
        for rel in package.relationships(Some(wb))? {
            if rel.rel_type.ends_with("/calcChain") && !rel.external {
                let part = resolve_target(Some(wb), &rel.target)?;
                package.remove_part(&part);
                package.remove_part(&ed_opc::rels_part_name(Some(&part)));
                package.remove_relationship(Some(wb), &rel.id)?;
            }
        }
        Ok(())
    }
}

/// Follows renamed and removed sheets in chart series formulas.
fn rewrite_charts(
    package: &mut Package,
    renames: &std::collections::HashMap<String, Option<String>>,
    done: &[String],
) -> Result<(), Error> {
    let charts: Vec<String> = package
        .part_names()
        .into_iter()
        .filter(|n| {
            package
                .content_type(n)
                .is_some_and(|t| t.ends_with("drawingml.chart+xml") || t.ends_with("chartex+xml"))
        })
        .map(str::to_string)
        .filter(|n| !done.contains(n))
        .collect();
    for name in charts {
        let Some(bytes) = package.part(&name) else {
            continue;
        };
        let text = xml::utf8(bytes, &name)?;
        if let Some(new) = workbook::patch_chart(text, renames, &name)? {
            replace(package, &name, "application/xml", new)?;
        }
    }
    Ok(())
}

/// Replaces a part's bytes, keeping its content type.
fn replace(package: &mut Package, part: &str, default: &str, text: String) -> Result<(), Error> {
    let ct = package.content_type(part).unwrap_or(default).to_string();
    package.set_part(part, &ct, text.into_bytes())?;
    Ok(())
}

/// A target for `part` relative to the directory `dir`.
fn relative(dir: &str, part: &str) -> String {
    match part.strip_prefix(dir).and_then(|r| r.strip_prefix('/')) {
        Some(rest) => rest.to_string(),
        None => part.to_string(),
    }
}
