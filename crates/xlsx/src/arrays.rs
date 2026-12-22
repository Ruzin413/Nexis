//! Array formulas. The file lists the cells an array fills as cells with a
//! value and no formula; the model keeps those values with the formula.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use ed_model::sheet::{Cell, CellRange, CellRef, CellValue, Sheet, Spill};
use ed_model::sheet_ops::{MAX_COLS, MAX_ROWS};

use crate::Error;
use crate::xml;

pub(crate) const CT: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheetMetadata+xml";

/// Most cells of one array that are taken over from a file. Larger ones get
/// their values when they are calculated.
const MAX_CELLS: u64 = 1 << 21;

const NEW: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<metadata xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">",
    "</metadata>"
);

const TYPE: &str = "metadataType name=\"XLDAPR\" minSupportedVersion=\"120000\" copy=\"1\" pasteAll=\"1\" pasteValues=\"1\" merge=\"1\" splitFirst=\"1\" rowColShift=\"1\" clearFormats=\"1\" clearComments=\"1\" assign=\"1\" coerce=\"1\" cellMeta=\"1\"/";

/// Schema order of the children of `<metadata>`.
const ORDER: &[&str] = &[
    "metadataTypes",
    "metadataStrings",
    "mdxMetadata",
    "futureMetadata",
    "cellMetadata",
    "valueMetadata",
    "extLst",
];

/// How cells say that their formula is a dynamic array: the `cm` they carry,
/// and the metadata part it points into.
#[derive(Debug, Default)]
pub(crate) struct Dynamic {
    pub cm: usize,
    /// The part's new text, needed once a cell uses `cm`.
    pub text: Option<String>,
    pub used: bool,
}

impl Dynamic {
    pub fn new(part: Option<&str>) -> Result<Dynamic, Error> {
        let text = part.unwrap_or(NEW);
        let name = "metadata.xml";
        let root = xml::root(text, name)?;
        let sections = xml::children(text, &root, name)?;
        let find = |n: &str| sections.iter().find(|s| s.local == n);
        let count = |n: &str| -> Result<Vec<xml::Node>, Error> {
            find(n).map_or(Ok(Vec::new()), |s| xml::children(text, s, name))
        };
        let types = count("metadataTypes")?;
        let mut kind = None;
        for (i, t) in types.iter().enumerate() {
            let attrs = xml::tag_attrs(t.tag(text), name)?;
            if xml::get(&attrs, "name") == Some("XLDAPR") {
                kind = Some(i + 1);
            }
        }
        let cells = count("cellMetadata")?;
        if let Some(kind) = kind {
            for (i, bk) in cells.iter().enumerate() {
                if let [rc] = xml::children(text, bk, name)?.as_slice() {
                    let attrs = xml::tag_attrs(rc.tag(text), name)?;
                    if xml::get(&attrs, "t") == Some(&kind.to_string()) {
                        return Ok(Dynamic {
                            cm: i + 1,
                            ..Dynamic::default()
                        });
                    }
                }
            }
        }
        // Part or all of it is missing.
        let p = &root.prefix;
        let mut edits = Vec::new();
        let mut add = |section: &str, item: String, old: usize| -> Result<(), Error> {
            let total = (old + 1).to_string();
            match find(section) {
                Some(s) => {
                    let tag = xml::set_attrs(s.tag(text), &[("count", Some(&total))], name)?;
                    let inner = &text[s.inner()];
                    let new = format!("{}{inner}{item}</{p}{section}>", xml::open_tag(&tag));
                    edits.push((s.range(), new));
                }
                None => {
                    let at = xml::insert_at(&root, &sections, ORDER, section);
                    edits.push((
                        at..at,
                        format!("<{p}{section} count=\"1\">{item}</{p}{section}>"),
                    ));
                }
            }
            Ok(())
        };
        let new_kind = kind.unwrap_or(types.len() + 1);
        if kind.is_none() {
            add("metadataTypes", format!("<{p}{TYPE}>"), types.len())?;
        }
        let item = format!("<{p}bk><{p}rc t=\"{new_kind}\" v=\"0\"/></{p}bk>");
        add("cellMetadata", item, cells.len())?;
        if kind.is_none() {
            let at = xml::insert_at(&root, &sections, ORDER, "futureMetadata");
            let new = format!(
                "<{p}futureMetadata name=\"XLDAPR\" count=\"1\"><{p}bk><{p}extLst><{p}ext uri=\"{{bdbb8cdc-fa1e-496e-a857-3c3f30c029c3}}\"><xda:dynamicArrayProperties xmlns:xda=\"http://schemas.microsoft.com/office/spreadsheetml/2017/dynamicarray\" fDynamic=\"1\" fCollapsed=\"0\"/></{p}ext></{p}extLst></{p}bk></{p}futureMetadata>"
            );
            // Between the two others where all go in at one place.
            edits.insert(edits.len() - 1, (at..at, new));
        }
        Ok(Dynamic {
            cm: cells.len() + 1,
            text: Some(xml::splice(text, edits)),
            used: false,
        })
    }
}

/// An array formula's size, as files and comparisons need it.
pub(crate) fn size_only(range: CellRange) -> Arc<Spill> {
    Arc::new(Spill {
        rows: range.bottom - range.top + 1,
        cols: range.right - range.left + 1,
        values: Vec::new(),
    })
}

/// Moves the values that arrays put into other cells to their formulas.
pub(crate) fn absorb(sheet: &mut Sheet) {
    let arrays: Vec<(CellRef, Arc<Spill>)> = sheet
        .cells
        .iter()
        .filter_map(|(at, c)| Some((*at, c.spill.clone()?)))
        .filter(|(_, s)| u64::from(s.rows) * u64::from(s.cols) > 1)
        .collect();
    for (at, size) in arrays {
        // One that an earlier array covers has gone.
        if u64::from(size.rows) * u64::from(size.cols) > MAX_CELLS {
            continue;
        }
        let mut values = Vec::with_capacity((size.rows * size.cols) as usize);
        for row in at.row..at.row + size.rows {
            for col in at.col..at.col + size.cols {
                let p = CellRef { row, col };
                if p == at {
                    let own = sheet.cells.get(&p).map(|c| c.value.clone());
                    values.push(own.unwrap_or_default());
                    continue;
                }
                let band = sheet.band_style(p);
                let Some(cell) = sheet.cells.get_mut(&p) else {
                    values.push(CellValue::Empty);
                    continue;
                };
                if cell.formula.is_some() {
                    values.push(cell.value.clone());
                    continue;
                }
                values.push(std::mem::take(&mut cell.value));
                if cell.style == band {
                    sheet.cells.remove(&p);
                }
            }
        }
        if let Some(cell) = sheet.cells.get_mut(&at) {
            cell.spill = Some(Arc::new(Spill { values, ..*size }));
        }
    }
}

/// The cells as the file lists them: the ones arrays fill among them.
pub(crate) fn listed(sheet: &Sheet) -> Cow<'_, BTreeMap<CellRef, Cell>> {
    let arrays: Vec<(CellRef, Arc<Spill>)> = sheet
        .cells
        .iter()
        .filter_map(|(at, c)| Some((*at, c.spill.clone()?)))
        .collect();
    if arrays.is_empty() {
        return Cow::Borrowed(&sheet.cells);
    }
    let mut cells = sheet.cells.clone();
    for (at, spill) in arrays {
        let fits = u64::from(at.row) + u64::from(spill.rows) <= u64::from(MAX_ROWS)
            && u64::from(at.col) + u64::from(spill.cols) <= u64::from(MAX_COLS)
            && spill.is_wide();
        if fits {
            for (i, value) in spill.values.iter().enumerate().skip(1) {
                let i = i as u32;
                let p = CellRef {
                    row: at.row + i / spill.cols,
                    col: at.col + i % spill.cols,
                };
                let cell = cells.entry(p).or_insert_with(|| Cell {
                    style: sheet.band_style(p),
                    ..Cell::default()
                });
                if cell.formula.is_none() && cell.value == CellValue::Empty {
                    cell.value = value.clone();
                }
            }
        }
        if let Some(cell) = cells.get_mut(&at) {
            let (rows, cols) = if fits {
                (spill.rows, spill.cols)
            } else {
                (1, 1)
            };
            cell.spill = Some(Arc::new(Spill {
                rows,
                cols,
                values: Vec::new(),
            }));
        }
    }
    Cow::Owned(cells)
}
