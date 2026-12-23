//! Spreadsheet operations: [`Document`] for [`Workbook`].
//!
//! Formula text is not rewritten here when rows, columns or sheets change.
//! An operation that moves cells, renames or removes a sheet carries a
//! [`Formulas`] value: [`Formulas::Rewrite`] calls a function from the
//! formula crate on every formula, and the inverse operation carries the old
//! text in [`Formulas::Set`], so undo restores it exactly.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::history::Document;
use crate::sheet::{
    Anchor, BookDesign, BookProtection, Cell, CellLink, CellRange, CellRef, Corner, DefinedName,
    DrawingKind, PartKind, Pivot, Sheet, SheetPart, Style, StyleId, Table, Workbook, sparks_fit,
    usable_merges,
};
use crate::suggest::Inspect;

mod outline;
mod pivots;
mod sheets;
mod tables;

pub use outline::{OutlineChange, change_outline};
pub use pivots::{
    PivotArea, PivotItem, PivotRecords, PivotSpot, PivotUpdate, ShowFn, new_pivot, refresh_all,
    refresh_pivot, remove_pivot, update_pivot,
};
pub use sheets::{copy_sheet, free_copy_name};
pub use tables::{
    Refusal, TableChange, TableEdit, add_table_row, change_table, create_table, delete_rows,
    edit_cells, free_table_name, inserted_rows, rename_table, resize_table, set_total, show_header,
    show_totals, table_to_range,
};

/// A cell with its position.
pub type Entry = (CellRef, Cell);

pub const MAX_ROWS: u32 = 1_048_576;
pub const MAX_COLS: u32 = 16_384;
/// Excel counts sheet names in UTF-16 code units.
pub const MAX_SHEET_NAME: usize = 31;
pub const MAX_COL_WIDTH: f64 = 255.0;
/// Points.
pub const MAX_ROW_HEIGHT: f64 = 409.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    Rows,
    Cols,
}

impl Axis {
    pub fn limit(self) -> u32 {
        match self {
            Axis::Rows => MAX_ROWS,
            Axis::Cols => MAX_COLS,
        }
    }

    fn of(self, at: CellRef) -> u32 {
        match self {
            Axis::Rows => at.row,
            Axis::Cols => at.col,
        }
    }

    fn with(self, at: CellRef, v: u32) -> CellRef {
        match self {
            Axis::Rows => CellRef { row: v, ..at },
            Axis::Cols => CellRef { col: v, ..at },
        }
    }
}

/// What happened to the workbook's structure, for rewriting formulas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StructureChange<'a> {
    Inserted {
        sheet: &'a str,
        axis: Axis,
        at: u32,
        count: u32,
    },
    Deleted {
        sheet: &'a str,
        axis: Axis,
        at: u32,
        count: u32,
    },
    SheetRenamed {
        old: &'a str,
        new: &'a str,
    },
    SheetRemoved {
        name: &'a str,
    },
    /// Tables or their columns were renamed or removed, one after another.
    Tables(&'a [TableChange]),
    /// The formula goes into a cell so many rows and columns further on.
    Copied {
        rows: i64,
        cols: i64,
    },
}

/// Rewrites one formula (text without `=`) that sits on sheet `host` after
/// `change`. Returns `None` to leave it unchanged. Cells inserted with
/// content are not passed to it.
pub type RewriteFn = fn(formula: &str, host: &str, change: &StructureChange<'_>) -> Option<String>;

/// How formula text follows a structural change.
#[derive(Clone, Debug)]
pub enum Formulas {
    Rewrite(RewriteFn),
    /// Set these formula texts after the change, positions as they are after
    /// it. Each must name a cell that has a formula. Empty leaves all as is.
    Set(Vec<FormulaText>),
}

impl Default for Formulas {
    fn default() -> Self {
        Formulas::Set(Vec::new())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FormulaText {
    pub sheet: usize,
    pub at: CellRef,
    pub text: String,
}

/// An edit to a workbook. Sheets are addressed by index.
#[derive(Clone, Debug)]
pub enum SheetOp {
    /// `None` clears the cell.
    SetCell {
        sheet: usize,
        at: CellRef,
        cell: Option<Cell>,
    },
    /// Creates an empty cell if there is none.
    SetStyle {
        sheet: usize,
        at: CellRef,
        style: StyleId,
    },
    /// Appends a style; its id is the old number of styles.
    AddStyle(Style),
    /// Fails while a cell uses the last style.
    RemoveLastStyle,
    /// `None` returns the column to the default width.
    SetColWidth {
        sheet: usize,
        col: u32,
        width: Option<f64>,
    },
    /// Formats a whole row or column, for the cells that do not exist.
    SetBandStyle {
        sheet: usize,
        axis: Axis,
        index: u32,
        style: Option<StyleId>,
    },
    /// Shifts rows or columns from `at` on by `count` and fills the gap with
    /// `cells` (at their final positions), row or column `styles` and, for
    /// columns, `widths`.
    Insert {
        sheet: usize,
        axis: Axis,
        at: u32,
        count: u32,
        cells: Vec<(CellRef, Cell)>,
        widths: Vec<(u32, f64)>,
        styles: Vec<(u32, StyleId)>,
        /// Set after the change, in place of the ones that follow from it.
        parts: Vec<SheetPart>,
        formulas: Formulas,
    },
    /// `styles` go to the last `count` rows or columns, which become free.
    Delete {
        sheet: usize,
        axis: Axis,
        at: u32,
        count: u32,
        styles: Vec<(u32, StyleId)>,
        /// Set after the change, in place of the ones that follow from it.
        parts: Vec<SheetPart>,
        formulas: Formulas,
    },
    /// Replaces the merged ranges, row heights, hidden rows or columns,
    /// frozen panes or filter.
    SetPart {
        sheet: usize,
        part: SheetPart,
    },
    /// Replaces the tables of a sheet. Formulas follow those that are renamed
    /// or gone, and their columns, told apart by their ids.
    ChangeTables {
        sheet: usize,
        tables: Vec<Table>,
        formulas: Formulas,
    },
    /// Puts the cells of `range` in another order of rows, as sorting does:
    /// row `i` of the range gets what row `from[i]` had, counted from its
    /// top. Then sets `formulas`, positions as they are after it.
    Reorder {
        sheet: usize,
        range: CellRange,
        from: Vec<u32>,
        formulas: Vec<FormulaText>,
    },
    /// `formulas` are set after the sheet is added, on other sheets.
    AddSheet {
        index: usize,
        sheet: Box<Sheet>,
        formulas: Vec<FormulaText>,
    },
    RemoveSheet {
        index: usize,
        formulas: Formulas,
    },
    RenameSheet {
        index: usize,
        name: String,
        formulas: Formulas,
    },
    /// Takes the sheet out at `from` and puts it in at `to`.
    MoveSheet {
        from: usize,
        to: usize,
    },
    /// Replaces all defined names.
    SetNames(Vec<DefinedName>),
    /// Locks the order and names of the sheets, or not.
    SetBookProtection(Box<BookProtection>),
    /// Another theme, with the styles as they are in it; made by
    /// [`Workbook::designed`].
    SetDesign(Box<BookDesign>),
    /// Applies all of these in order, or none if one fails.
    Batch(Vec<SheetOp>),
}

impl SheetOp {
    pub fn set_cell(sheet: usize, at: CellRef, cell: Cell) -> Self {
        SheetOp::SetCell {
            sheet,
            at,
            cell: Some(cell),
        }
    }

    pub fn clear_cell(sheet: usize, at: CellRef) -> Self {
        SheetOp::SetCell {
            sheet,
            at,
            cell: None,
        }
    }

    pub fn insert(sheet: usize, axis: Axis, at: u32, count: u32) -> Self {
        let (cells, widths, styles, parts, formulas) = Default::default();
        SheetOp::Insert {
            sheet,
            axis,
            at,
            count,
            cells,
            widths,
            styles,
            parts,
            formulas,
        }
    }

    pub fn delete(sheet: usize, axis: Axis, at: u32, count: u32) -> Self {
        SheetOp::Delete {
            sheet,
            axis,
            at,
            count,
            styles: Vec::new(),
            parts: Vec::new(),
            formulas: Formulas::default(),
        }
    }

    pub fn add_sheet(index: usize, name: impl Into<String>) -> Self {
        let sheet = Box::new(Sheet {
            name: name.into(),
            ..Sheet::default()
        });
        SheetOp::AddSheet {
            index,
            sheet,
            formulas: Vec::new(),
        }
    }

    pub fn remove_sheet(index: usize) -> Self {
        SheetOp::RemoveSheet {
            index,
            formulas: Formulas::default(),
        }
    }

    pub fn rename_sheet(index: usize, name: impl Into<String>) -> Self {
        SheetOp::RenameSheet {
            index,
            name: name.into(),
            formulas: Formulas::default(),
        }
    }

    /// Rewrites formulas with `f` if this operation moves cells or renames or
    /// removes a sheet.
    pub fn rewriting(mut self, f: RewriteFn) -> Self {
        match &mut self {
            SheetOp::Insert { formulas, .. }
            | SheetOp::Delete { formulas, .. }
            | SheetOp::RemoveSheet { formulas, .. }
            | SheetOp::ChangeTables { formulas, .. }
            | SheetOp::RenameSheet { formulas, .. } => *formulas = Formulas::Rewrite(f),
            _ => {}
        }
        self
    }
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum SheetError {
    #[error("there is no sheet {0}")]
    NoSheet(usize),
    #[error("cell {0:?} is outside the sheet")]
    CellOutOfRange(CellRef),
    #[error("column {0} is outside the sheet")]
    ColumnOutOfRange(u32),
    #[error("{count} {axis:?} from {at} do not fit in the sheet")]
    RangeOutOfRange { axis: Axis, at: u32, count: u32 },
    #[error("inserting would push cells or column widths off the end of the sheet")]
    PushedOff,
    #[error("content to insert lies outside the inserted range")]
    ContentOutsideRange,
    #[error("column width {0} is not between 0 and 255")]
    BadWidth(f64),
    #[error("the {0:?} do not fit the sheet")]
    BadPart(PartKind),
    #[error("a workbook needs a sheet that can be seen")]
    LastSheet,
    #[error("the new order of rows does not fit the range")]
    BadOrder,
    #[error("there is no style {0}")]
    NoStyle(u32),
    #[error("style {0} is still in use")]
    StyleInUse(u32),
    #[error("sheet name {name:?} {reason}")]
    BadSheetName { name: String, reason: &'static str },
    #[error("a sheet named {0:?} already exists")]
    DuplicateSheetName(String),
    #[error("the name {0:?} is there twice or belongs to no sheet")]
    BadName(String),
    #[error("the table {0} needs its header row and one row of data")]
    TableRows(String),
    #[error("a table named {0:?} already exists")]
    DuplicateTable(String),
    #[error("this would change a part of the pivot table {0}")]
    PivotCut(String),
    /// Refused by the protection of the sheet or workbook, with the reason.
    #[error("{0}")]
    Protected(&'static str),
    #[error("cell {at:?} on sheet {sheet} has no formula to set")]
    NoFormula { sheet: usize, at: CellRef },
}

/// Checks Excel's rules for a sheet name, apart from uniqueness.
pub fn check_sheet_name(name: &str) -> Result<(), SheetError> {
    let bad = |reason| {
        Err(SheetError::BadSheetName {
            name: name.to_owned(),
            reason,
        })
    };
    if name.is_empty() {
        return bad("is empty");
    }
    if name.encode_utf16().count() > MAX_SHEET_NAME {
        return bad("is longer than 31 characters");
    }
    if name.contains([':', '\\', '/', '?', '*', '[', ']']) {
        return bad("contains one of : \\ / ? * [ ]");
    }
    if name.starts_with('\'') || name.ends_with('\'') {
        return bad("starts or ends with an apostrophe");
    }
    Ok(())
}

fn check_cell(at: CellRef) -> Result<(), SheetError> {
    if at.row < MAX_ROWS && at.col < MAX_COLS {
        Ok(())
    } else {
        Err(SheetError::CellOutOfRange(at))
    }
}

fn check_col(col: u32) -> Result<(), SheetError> {
    if col < MAX_COLS {
        Ok(())
    } else {
        Err(SheetError::ColumnOutOfRange(col))
    }
}

fn check_width(width: f64) -> Result<(), SheetError> {
    if (0.0..=MAX_COL_WIDTH).contains(&width) {
        Ok(())
    } else {
        Err(SheetError::BadWidth(width))
    }
}

/// Returns the end of the band.
fn check_band(axis: Axis, at: u32, count: u32) -> Result<u32, SheetError> {
    match at.checked_add(count) {
        Some(end) if count > 0 && end <= axis.limit() => Ok(end),
        _ => Err(SheetError::RangeOutOfRange { axis, at, count }),
    }
}

/// Moves cells (and column widths) on `axis` from `at` on: by `count`
/// towards the end when inserting, else back by `count` after removing the
/// band `at..at + count`, which is returned.
fn shift(
    sheet: &mut Sheet,
    axis: Axis,
    at: u32,
    count: u32,
    insert: bool,
) -> (Vec<Entry>, Vec<(u32, f64)>) {
    let end = at + count;
    let tail = match axis {
        Axis::Rows => sheet.cells.split_off(&CellRef { row: at, col: 0 }),
        Axis::Cols => std::mem::take(&mut sheet.cells),
    };
    let mut removed = Vec::new();
    for (p, cell) in tail {
        let v = axis.of(p);
        if v < at {
            sheet.cells.insert(p, cell);
        } else if insert {
            sheet.cells.insert(axis.with(p, v + count), cell);
        } else if v < end {
            removed.push((p, cell));
        } else {
            sheet.cells.insert(axis.with(p, v - count), cell);
        }
    }
    let mut removed_widths = Vec::new();
    if axis == Axis::Cols {
        for (col, width) in sheet.col_widths.split_off(&at) {
            if insert {
                sheet.col_widths.insert(col + count, width);
            } else if col < end {
                removed_widths.push((col, width));
            } else {
                sheet.col_widths.insert(col - count, width);
            }
        }
    }
    (removed, removed_widths)
}

fn band_styles(sheet: &mut Sheet, axis: Axis) -> &mut BTreeMap<u32, StyleId> {
    match axis {
        Axis::Rows => &mut sheet.row_styles,
        Axis::Cols => &mut sheet.col_styles,
    }
}

/// [`shift`] for the formats of whole rows or columns. Inserting returns
/// those pushed off the end of the sheet, at their old places.
fn shift_styles(
    sheet: &mut Sheet,
    axis: Axis,
    at: u32,
    count: u32,
    insert: bool,
) -> Vec<(u32, StyleId)> {
    let styles = band_styles(sheet, axis);
    let mut removed = Vec::new();
    for (i, style) in styles.split_off(&at) {
        if insert && i + count < axis.limit() {
            styles.insert(i + count, style);
        } else if insert || i < at + count {
            removed.push((i, style));
        } else {
            styles.insert(i - count, style);
        }
    }
    removed
}

/// Where the lines `first..=last` are after a change; `None` when deleted.
fn moved(
    first: u32,
    last: u32,
    at: u32,
    count: u32,
    axis: Axis,
    insert: bool,
) -> Option<(u32, u32)> {
    if insert {
        let to = |i: u32| if i >= at { i.saturating_add(count) } else { i };
        return (to(first) < axis.limit()).then(|| (to(first), to(last).min(axis.limit() - 1)));
    }
    let end = at + count;
    let (from, to) = (
        if first < at {
            first
        } else {
            first.max(end) - count
        },
        if last < at {
            last
        } else if last < end {
            at.checked_sub(1)?
        } else {
            last - count
        },
    );
    (from <= to && (first < at || last >= end)).then_some((from, to))
}

/// Moves a drawing with the cells under it. One whose cells are all deleted
/// keeps its size.
fn shift_anchor(anchor: Anchor, axis: Axis, at: u32, count: u32, insert: bool) -> Anchor {
    let last = axis.limit() - 1;
    let place = |c: Corner| {
        let v = axis.of(c.cell);
        let gone = !insert && v >= at && v - at < count;
        let to = match v {
            v if v < at => v,
            v if insert => v.saturating_add(count).min(last),
            _ if gone => at,
            v => v - count,
        };
        let mut c = Corner {
            cell: axis.with(c.cell, to),
            ..c
        };
        if gone {
            match axis {
                Axis::Rows => c.dy = 0,
                Axis::Cols => c.dx = 0,
            }
        }
        (c, gone)
    };
    match anchor {
        Anchor::Cells { from, to, sized } => {
            let ((a, first_gone), (b, last_gone)) = (place(from), place(to));
            let to = if !sized || (first_gone && last_gone) {
                let length = axis.of(to.cell).saturating_sub(axis.of(from.cell));
                let v = axis.of(a.cell).saturating_add(length).min(last);
                Corner {
                    cell: axis.with(to.cell, v),
                    ..to
                }
            } else {
                b
            };
            Anchor::Cells { from: a, to, sized }
        }
        Anchor::Cell {
            from,
            width,
            height,
        } => Anchor::Cell {
            from: place(from).0,
            width,
            height,
        },
        fixed => fixed,
    }
}

/// Passes the formulas in rules, validations and charts through `f`. Returns
/// the parts as they were where one changed.
fn rewrite_parts(sheet: &mut Sheet, f: &mut dyn FnMut(&str) -> Option<String>) -> Vec<SheetPart> {
    let mut change = |list: Vec<&mut String>| {
        let mut any = false;
        for text in list {
            if let Some(new) = f(text).filter(|new| new != text) {
                *text = new;
                any = true;
            }
        }
        any
    };
    let mut old = Vec::new();
    if !sheet.rules.is_empty() {
        let mut rules = sheet.rules.clone();
        if change(rules.iter_mut().flat_map(|r| r.formulas_mut()).collect()) {
            old.push(sheet.set_part(SheetPart::Rules(rules)));
        }
    }
    if !sheet.validations.is_empty() {
        let mut list = sheet.validations.clone();
        if change(list.iter_mut().flat_map(|v| v.formulas_mut()).collect()) {
            old.push(sheet.set_part(SheetPart::Validations(list)));
        }
    }
    if !sheet.tables.is_empty() {
        let mut list = sheet.tables.clone();
        if change(list.iter_mut().flat_map(|t| t.formulas_mut()).collect()) {
            old.push(sheet.set_part(SheetPart::Tables(list)));
        }
    }
    if !sheet.pivots.is_empty() {
        let mut list = sheet.pivots.clone();
        if change(list.iter_mut().map(|p| &mut p.source).collect()) {
            old.push(sheet.set_part(SheetPart::Pivots(list)));
        }
    }
    if !sheet.drawings.is_empty() {
        let mut list = sheet.drawings.clone();
        let refs = list.iter_mut().flat_map(|d| match &mut d.kind {
            DrawingKind::Chart(c) => c.refs.iter_mut().collect(),
            _ => Vec::new(),
        });
        if change(refs.collect()) {
            old.push(sheet.set_part(SheetPart::Drawings(list)));
        }
    }
    if !sheet.sparks.is_empty() {
        let mut list = sheet.sparks.clone();
        if change(list.iter_mut().flat_map(|g| g.formulas_mut()).collect()) {
            old.push(sheet.set_part(SheetPart::Sparks(list)));
        }
    }
    if sheet.links.iter().any(|l| l.place().is_some()) {
        let mut list = sheet.links.clone();
        let mut any = false;
        for link in &mut list {
            if let Some(place) = link.place()
                && let Some(new) = f(place).filter(|new| new != place)
            {
                link.target = format!("#{new}");
                any = true;
            }
        }
        if any {
            old.push(sheet.set_part(SheetPart::Links(list)));
        }
    }
    old
}

/// `op`, followed by `more` if there is any.
fn with_more(op: SheetOp, more: Vec<SheetOp>) -> SheetOp {
    if more.is_empty() {
        return op;
    }
    SheetOp::Batch(std::iter::once(op).chain(more).collect())
}

/// Moves everything around the cells with them.
fn shift_parts(sheet: &mut Sheet, axis: Axis, at: u32, count: u32, insert: bool) {
    let limit = axis.limit();
    macro_rules! shift {
        ($runs:expr) => {
            if insert {
                $runs.insert_lines(at, count, limit)
            } else {
                $runs.delete_lines(at, count)
            }
        };
    }
    let range = |r: &CellRange| {
        let (a, b) = match axis {
            Axis::Rows => (r.top, r.bottom),
            Axis::Cols => (r.left, r.right),
        };
        let (a, b) = moved(a, b, at, count, axis, insert)?;
        Some(match axis {
            Axis::Rows => CellRange {
                top: a,
                bottom: b,
                ..*r
            },
            Axis::Cols => CellRange {
                left: a,
                right: b,
                ..*r
            },
        })
    };
    let keep = |ranges: &mut Vec<CellRange>| {
        *ranges = ranges.iter().filter_map(range).collect();
        !ranges.is_empty()
    };
    sheet.rules.retain_mut(|r| keep(&mut r.ranges));
    sheet.validations.retain_mut(|v| keep(&mut v.ranges));
    sheet.links.retain_mut(|l| match range(&l.range) {
        Some(r) => {
            l.range = r;
            true
        }
        None => false,
    });
    sheet
        .protection
        .edit_ranges
        .retain_mut(|r| keep(&mut r.ranges));
    sheet.sparks.retain_mut(|g| {
        g.sparks.retain_mut(|s| {
            let v = axis.of(s.at);
            let to = moved(v, v, at, count, axis, insert);
            if let Some((v, _)) = to {
                s.at = axis.with(s.at, v);
            }
            to.is_some()
        });
        !g.sparks.is_empty()
    });
    if !sheet.comments.is_empty() {
        sheet.comments = std::mem::take(&mut sheet.comments)
            .into_iter()
            .filter_map(|(p, c)| {
                let v = axis.of(p);
                Some((axis.with(p, moved(v, v, at, count, axis, insert)?.0), c))
            })
            .collect();
    }
    if !sheet.scenarios.list.is_empty() {
        let cell = |p: CellRef| {
            let v = axis.of(p);
            Some(axis.with(p, moved(v, v, at, count, axis, insert)?.0))
        };
        sheet.scenarios.shift(cell, range);
    }
    for d in &mut sheet.drawings {
        d.anchor = shift_anchor(d.anchor, axis, at, count, insert);
    }
    if let Some(mut f) = sheet.filter.take() {
        let old = f.range;
        let header_gone = axis == Axis::Rows && !insert && (at..at + count).contains(&old.top);
        match range(&old).filter(|_| !header_gone) {
            Some(new) => {
                if axis == Axis::Cols {
                    f.columns = std::mem::take(&mut f.columns)
                        .into_iter()
                        .filter_map(|(c, k)| {
                            let col = old.left + c;
                            Some((moved(col, col, at, count, axis, insert)?.0 - new.left, k))
                        })
                        .collect();
                }
                f.range = new;
                sheet.filter = Some(f);
            }
            // Without its filter, the rows show again.
            None => sheet.hidden_rows.set(old.top, old.bottom, None),
        }
    }
    match axis {
        Axis::Rows => {
            shift!(sheet.row_heights);
            shift!(sheet.hidden_rows);
        }
        Axis::Cols => shift!(sheet.hidden_cols),
    }
    sheet.outline.shift(axis, at, count, insert);
    sheet.page.shift_breaks(axis, at, count, insert);
    let merges = sheet.merges.iter().filter_map(range).collect();
    sheet.merges = usable_merges(merges);
    sheet.pivots.retain_mut(|p| match range(&p.range) {
        Some(r) => {
            p.range = r;
            true
        }
        None => false,
    });
    tables::shift_tables(sheet, axis, at, count, insert);
}

/// [`shift_parts`], then sets `parts`. Returns the old ones that changed, and
/// those that shifting back would not restore: a rule for a whole column ends
/// at the last row before and after an insertion, but not after its undo.
fn change_parts(
    sheet: &mut Sheet,
    axis: Axis,
    at: u32,
    count: u32,
    insert: bool,
    parts: &[SheetPart],
) -> Vec<SheetPart> {
    let mut old: Vec<SheetPart> = PartKind::ALL.into_iter().map(|k| sheet.part(k)).collect();
    shift_parts(sheet, axis, at, count, insert);
    for p in parts {
        sheet.set_part(p.clone());
    }
    let mut back = Sheet::default();
    for kind in PartKind::ALL {
        back.set_part(sheet.part(kind));
    }
    shift_parts(&mut back, axis, at, count, !insert);
    old.retain(|p| sheet.part(p.kind()) != *p || back.part(p.kind()) != *p);
    old
}

fn ranges_fit(ranges: &[CellRange]) -> bool {
    !ranges.is_empty() && ranges.iter().all(CellRange::is_valid)
}

fn check_part(part: &SheetPart) -> Result<(), SheetError> {
    let ok = match part {
        SheetPart::Merges(list) => usable_merges(list.clone()) == *list,
        SheetPart::RowHeights(h) => {
            h.is_valid(MAX_ROWS)
                && h.runs()
                    .iter()
                    .all(|r| (0.0..=MAX_ROW_HEIGHT).contains(&r.value))
        }
        SheetPart::HiddenRows(h) => h.is_valid(MAX_ROWS),
        SheetPart::HiddenCols(h) => h.is_valid(MAX_COLS),
        SheetPart::Frozen(f) => f.rows < MAX_ROWS && f.cols < MAX_COLS,
        SheetPart::Filter(None) => true,
        SheetPart::Filter(Some(f)) => {
            let width = f.range.right.saturating_sub(f.range.left);
            f.range.is_valid() && f.columns.keys().all(|c| *c <= width)
        }
        SheetPart::Rules(list) => list.iter().all(|r| ranges_fit(&r.ranges)),
        SheetPart::Validations(list) => list.iter().all(|v| ranges_fit(&v.ranges)),
        SheetPart::Comments(list) => list.keys().all(|at| check_cell(*at).is_ok()),
        SheetPart::Drawings(list) => list.iter().all(|d| match d.anchor {
            Anchor::Cells { from, to, .. } => {
                check_cell(from.cell).is_ok() && check_cell(to.cell).is_ok()
            }
            Anchor::Cell { from, .. } => check_cell(from.cell).is_ok(),
            Anchor::Sheet { .. } => true,
        }),
        SheetPart::Tables(list) => tables::tables_fit(list),
        SheetPart::Pivots(list) => list.iter().all(Pivot::is_valid),
        SheetPart::PageSetup(p) => p.is_valid(),
        SheetPart::Outline(o) => o.rows.is_valid(MAX_ROWS) && o.cols.is_valid(MAX_COLS),
        SheetPart::Links(list) => list.iter().all(CellLink::is_valid),
        SheetPart::Sparks(list) => sparks_fit(list),
        SheetPart::Protection(p) => p.is_valid(),
        SheetPart::Scenarios(s) => s.is_valid(),
        SheetPart::Screen(_) | SheetPart::Tab(_) => true,
    };
    if ok {
        Ok(())
    } else {
        Err(SheetError::BadPart(part.kind()))
    }
}

fn check_parts(sheet: &Sheet) -> Result<(), SheetError> {
    PartKind::ALL
        .into_iter()
        .try_for_each(|k| check_part(&sheet.part(k)))
}

/// Fails if the cells from `at` to before `end` go, or new ones come before
/// `at`, inside a pivot table that stays.
fn check_pivots(sheet: &Sheet, axis: Axis, at: u32, end: u32) -> Result<(), SheetError> {
    for p in &sheet.pivots {
        let r = p.full_range();
        let (first, last) = match axis {
            Axis::Rows => (r.top, r.bottom),
            Axis::Cols => (r.left, r.right),
        };
        let apart = end <= first || at > last;
        if !apart && !(at <= first && end > last) {
            return Err(SheetError::PivotCut(p.name.clone()));
        }
    }
    Ok(())
}

fn has_content_from(sheet: &Sheet, axis: Axis, from: u32) -> bool {
    match axis {
        Axis::Rows => sheet
            .cells
            .range(CellRef { row: from, col: 0 }..)
            .next()
            .is_some(),
        Axis::Cols => {
            sheet.cells.keys().any(|p| p.col >= from)
                || sheet.col_widths.range(from..).next().is_some()
        }
    }
}

impl Workbook {
    /// Checks what operations rely on: valid and unique sheet names, cells
    /// and widths inside the sheet, known styles. A file reader should repair
    /// or reject a workbook that fails, because an undo that would restore
    /// such a state is refused.
    pub fn check_limits(&self) -> Result<(), SheetError> {
        for (i, sheet) in self.sheets.iter().enumerate() {
            check_sheet_name(&sheet.name)?;
            self.check_unique(&sheet.name, Some(i))?;
            for (p, c) in &sheet.cells {
                check_cell(*p)?;
                self.check_style(c.style)?;
            }
            for (&col, &width) in &sheet.col_widths {
                check_col(col)?;
                check_width(width)?;
            }
            self.check_band_styles(sheet)?;
            check_parts(sheet)?;
        }
        for (i, sheet) in self.sheets.iter().enumerate() {
            self.check_table_names(Some(i), &sheet.tables)?;
        }
        self.check_names(&self.names)
    }

    fn check_band_styles(&self, sheet: &Sheet) -> Result<(), SheetError> {
        for (axis, styles) in [
            (Axis::Rows, &sheet.row_styles),
            (Axis::Cols, &sheet.col_styles),
        ] {
            for (&at, &style) in styles {
                check_band(axis, at, 1)?;
                self.check_style(style)?;
            }
        }
        Ok(())
    }

    fn check_sheet(&self, sheet: usize) -> Result<(), SheetError> {
        if sheet < self.sheets.len() {
            Ok(())
        } else {
            Err(SheetError::NoSheet(sheet))
        }
    }

    /// Style 0 is the default and always valid, even with no styles listed.
    fn check_style(&self, style: StyleId) -> Result<(), SheetError> {
        if (style.0 as usize) < self.styles.len().max(1) {
            Ok(())
        } else {
            Err(SheetError::NoStyle(style.0))
        }
    }

    fn check_unique(&self, name: &str, except: Option<usize>) -> Result<(), SheetError> {
        let lower = name.to_lowercase();
        let taken = self
            .sheets
            .iter()
            .enumerate()
            .any(|(i, s)| Some(i) != except && s.name.to_lowercase() == lower);
        if taken {
            Err(SheetError::DuplicateSheetName(name.to_owned()))
        } else {
            Ok(())
        }
    }

    /// Checks that each entry names a cell with a formula once the operation
    /// is done. `before` maps a position after the operation to the one it
    /// has now, or `None` if the operation itself creates that cell.
    fn check_formula_targets(
        &self,
        list: &[FormulaText],
        before: impl Fn(usize, CellRef) -> Option<(usize, CellRef)>,
    ) -> Result<(), SheetError> {
        for f in list {
            let no_formula = SheetError::NoFormula {
                sheet: f.sheet,
                at: f.at,
            };
            check_cell(f.at).map_err(|_| no_formula.clone())?;
            let cell = before(f.sheet, f.at).and_then(|(s, p)| self.sheets.get(s)?.cells.get(&p));
            if cell.is_none_or(|c| c.formula.is_none()) {
                return Err(no_formula);
            }
        }
        Ok(())
    }

    /// Changes formula text after a structural change. Returns the old
    /// texts, in the order that restores them.
    fn update_formulas(
        &mut self,
        formulas: &Formulas,
        change: StructureChange<'_>,
        skip: impl Fn(usize, CellRef) -> bool,
    ) -> Vec<FormulaText> {
        match formulas {
            Formulas::Set(list) => self.set_formulas(list),
            Formulas::Rewrite(f) => {
                let mut old = Vec::new();
                for (i, sheet) in self.sheets.iter_mut().enumerate() {
                    let Sheet { name, cells, .. } = sheet;
                    for (p, cell) in cells.iter_mut() {
                        let Some(text) = cell.formula.as_mut() else {
                            continue;
                        };
                        if skip(i, *p) {
                            continue;
                        }
                        if let Some(new) = f(text, name, &change).filter(|new| new != text) {
                            let text = std::mem::replace(text, new);
                            old.push(FormulaText {
                                sheet: i,
                                at: *p,
                                text,
                            });
                        }
                    }
                }
                old
            }
        }
    }

    fn check_names(&self, names: &[DefinedName]) -> Result<(), SheetError> {
        let mut seen = HashSet::with_capacity(names.len());
        for n in names {
            let fits = n.sheet.is_none_or(|s| s < self.sheets.len());
            if !fits || n.name.is_empty() || !seen.insert((n.sheet, n.name.to_lowercase())) {
                return Err(SheetError::BadName(n.name.clone()));
            }
        }
        Ok(())
    }

    /// Follows sheets that moved with the names that belong to them; those
    /// of a sheet that is gone go with it.
    fn move_name_sheets(&mut self, to: impl Fn(usize) -> Option<usize>) {
        self.names.retain_mut(|n| match n.sheet {
            None => true,
            Some(s) => {
                n.sheet = to(s);
                n.sheet.is_some()
            }
        });
    }

    /// Rewrites the formulas outside of cells after a structural change.
    /// Returns what restores them; the parts of sheet `own` in `restored`
    /// are restored already.
    fn follow(
        &mut self,
        formulas: &Formulas,
        change: StructureChange<'_>,
        own: usize,
        restored: &[SheetPart],
    ) -> Vec<SheetOp> {
        let Formulas::Rewrite(f) = formulas else {
            return Vec::new();
        };
        let mut undo = Vec::new();
        let mut names: Option<Vec<DefinedName>> = None;
        for i in 0..self.names.len() {
            let n = &self.names[i];
            let host = n.sheet.and_then(|s| self.sheets.get(s));
            let host = host.map_or("", |s| s.name.as_str());
            if let Some(new) = f(&n.formula, host, &change).filter(|new| *new != n.formula) {
                names.get_or_insert_with(|| self.names.clone());
                self.names[i].formula = new;
            }
        }
        undo.extend(names.map(SheetOp::SetNames));
        for (i, sheet) in self.sheets.iter_mut().enumerate() {
            let host = sheet.name.clone();
            let old = rewrite_parts(sheet, &mut |text| f(text, &host, &change));
            let old = old
                .into_iter()
                .filter(|p| i != own || !restored.iter().any(|r| r.kind() == p.kind()));
            undo.extend(old.map(|part| SheetOp::SetPart { sheet: i, part }));
        }
        undo
    }

    fn set_formulas(&mut self, list: &[FormulaText]) -> Vec<FormulaText> {
        let mut old = Vec::with_capacity(list.len());
        for f in list {
            let slot = self
                .sheets
                .get_mut(f.sheet)
                .and_then(|s| s.cells.get_mut(&f.at))
                .and_then(|c| c.formula.as_mut());
            if let Some(slot) = slot {
                let text = std::mem::replace(slot, f.text.clone());
                old.push(FormulaText {
                    sheet: f.sheet,
                    at: f.at,
                    text,
                });
            }
        }
        old.reverse();
        old
    }

    fn set_cell(
        &mut self,
        sheet: usize,
        at: CellRef,
        cell: &Option<Cell>,
    ) -> Result<SheetOp, SheetError> {
        self.check_sheet(sheet)?;
        check_cell(at)?;
        if let Some(c) = cell {
            self.check_style(c.style)?;
        }
        let cells = &mut self.sheets[sheet].cells;
        let old = match cell {
            Some(c) => cells.insert(at, c.clone()),
            None => cells.remove(&at),
        };
        Ok(SheetOp::SetCell {
            sheet,
            at,
            cell: old,
        })
    }

    fn set_style(
        &mut self,
        sheet: usize,
        at: CellRef,
        style: StyleId,
    ) -> Result<SheetOp, SheetError> {
        self.check_sheet(sheet)?;
        check_cell(at)?;
        self.check_style(style)?;
        let cells = &mut self.sheets[sheet].cells;
        Ok(match cells.get_mut(&at) {
            Some(c) => SheetOp::SetStyle {
                sheet,
                at,
                style: std::mem::replace(&mut c.style, style),
            },
            None => {
                cells.insert(
                    at,
                    Cell {
                        style,
                        ..Cell::default()
                    },
                );
                SheetOp::SetCell {
                    sheet,
                    at,
                    cell: None,
                }
            }
        })
    }

    fn remove_last_style(&mut self) -> Result<SheetOp, SheetError> {
        let last = self
            .styles
            .len()
            .checked_sub(1)
            .ok_or(SheetError::NoStyle(0))?;
        let id = StyleId(last as u32);
        // Style 0 is the default, which a workbook without styles also has.
        let in_use = |s: &Sheet| {
            let mut bands = s.row_styles.values().chain(s.col_styles.values());
            bands.any(|b| *b == id) || s.cells.values().any(|c| c.style == id)
        };
        if last > 0 && self.sheets.iter().any(in_use) {
            return Err(SheetError::StyleInUse(id.0));
        }
        let style = self.styles.pop().ok_or(SheetError::NoStyle(0))?;
        Ok(SheetOp::AddStyle(style))
    }

    fn set_col_width(
        &mut self,
        sheet: usize,
        col: u32,
        width: Option<f64>,
    ) -> Result<SheetOp, SheetError> {
        self.check_sheet(sheet)?;
        check_col(col)?;
        if let Some(w) = width {
            check_width(w)?;
        }
        let widths = &mut self.sheets[sheet].col_widths;
        let old = match width {
            Some(w) => widths.insert(col, w),
            None => widths.remove(&col),
        };
        Ok(SheetOp::SetColWidth {
            sheet,
            col,
            width: old,
        })
    }

    fn set_band_style(
        &mut self,
        sheet: usize,
        axis: Axis,
        index: u32,
        style: Option<StyleId>,
    ) -> Result<SheetOp, SheetError> {
        self.check_sheet(sheet)?;
        check_band(axis, index, 1)?;
        if let Some(s) = style {
            self.check_style(s)?;
        }
        let styles = band_styles(&mut self.sheets[sheet], axis);
        let old = match style {
            Some(s) => styles.insert(index, s),
            None => styles.remove(&index),
        };
        Ok(SheetOp::SetBandStyle {
            sheet,
            axis,
            index,
            style: old,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn insert(
        &mut self,
        sheet: usize,
        axis: Axis,
        at: u32,
        count: u32,
        cells: &[(CellRef, Cell)],
        widths: &[(u32, f64)],
        styles: &[(u32, StyleId)],
        parts: &[SheetPart],
        formulas: &Formulas,
    ) -> Result<SheetOp, SheetError> {
        self.check_sheet(sheet)?;
        let end = check_band(axis, at, count)?;
        parts.iter().try_for_each(check_part)?;
        if has_content_from(&self.sheets[sheet], axis, axis.limit() - count) {
            return Err(SheetError::PushedOff);
        }
        check_pivots(&self.sheets[sheet], axis, at, at)?;
        let in_band = |p: CellRef| (at..end).contains(&axis.of(p));
        for (p, c) in cells {
            check_cell(*p)?;
            if !in_band(*p) {
                return Err(SheetError::ContentOutsideRange);
            }
            self.check_style(c.style)?;
        }
        for &(col, width) in widths {
            if axis != Axis::Cols || !(at..end).contains(&col) {
                return Err(SheetError::ContentOutsideRange);
            }
            check_width(width)?;
        }
        for &(index, style) in styles {
            if !(at..end).contains(&index) {
                return Err(SheetError::ContentOutsideRange);
            }
            self.check_style(style)?;
        }
        if let Formulas::Set(list) = formulas {
            self.check_formula_targets(list, |s, p| match axis.of(p) {
                v if s != sheet || v < at => Some((s, p)),
                v if v >= end => Some((s, axis.with(p, v - count))),
                _ => None,
            })?;
        }

        let target = &mut self.sheets[sheet];
        shift(target, axis, at, count, true);
        target.cells.extend(cells.iter().cloned());
        target.col_widths.extend(widths.iter().copied());
        let pushed_off = shift_styles(target, axis, at, count, true);
        band_styles(target, axis).extend(styles.iter().copied());
        let old_parts = change_parts(target, axis, at, count, true, parts);
        if axis == Axis::Cols {
            tables::fill_headers(target, at, count);
        }
        let name = target.name.clone();
        let change = StructureChange::Inserted {
            sheet: &name,
            axis,
            at,
            count,
        };
        let mut old = self.update_formulas(formulas, change, |s, p| s == sheet && in_band(p));
        for f in &mut old {
            let v = axis.of(f.at);
            if f.sheet == sheet && v >= end {
                f.at = axis.with(f.at, v - count);
            }
        }
        let more = self.follow(formulas, change, sheet, &old_parts);
        let inverse = SheetOp::Delete {
            sheet,
            axis,
            at,
            count,
            styles: pushed_off,
            parts: old_parts,
            formulas: Formulas::Set(old),
        };
        Ok(with_more(inverse, more))
    }

    #[allow(clippy::too_many_arguments)]
    fn delete(
        &mut self,
        sheet: usize,
        axis: Axis,
        at: u32,
        count: u32,
        styles: &[(u32, StyleId)],
        parts: &[SheetPart],
        formulas: &Formulas,
    ) -> Result<SheetOp, SheetError> {
        self.check_sheet(sheet)?;
        check_band(axis, at, count)?;
        parts.iter().try_for_each(check_part)?;
        tables::check_delete(&self.sheets[sheet], axis, at, count)?;
        check_pivots(&self.sheets[sheet], axis, at, at + count)?;
        for &(index, style) in styles {
            if !(axis.limit() - count..axis.limit()).contains(&index) {
                return Err(SheetError::ContentOutsideRange);
            }
            self.check_style(style)?;
        }
        if let Formulas::Set(list) = formulas {
            self.check_formula_targets(list, |s, p| match axis.of(p) {
                v if s != sheet || v < at => Some((s, p)),
                v => Some((s, axis.with(p, v.checked_add(count)?))),
            })?;
        }

        let target = &mut self.sheets[sheet];
        let (cells, widths) = shift(target, axis, at, count, false);
        let removed_styles = shift_styles(target, axis, at, count, false);
        band_styles(target, axis).extend(styles.iter().copied());
        let old_parts = change_parts(target, axis, at, count, false, parts);
        let name = target.name.clone();
        let change = StructureChange::Deleted {
            sheet: &name,
            axis,
            at,
            count,
        };
        let texts = self.update_formulas(formulas, change, |_, _| false);
        let own = &self.sheets[sheet];
        let changes = old_parts.iter().find_map(|p| match p {
            SheetPart::Tables(old) => Some(tables::table_changes(old, &own.tables)),
            _ => None,
        });
        let more = self.follow(formulas, change, sheet, &old_parts);
        let (mut old, mut undo) =
            self.follow_tables(formulas, &changes.unwrap_or_default(), sheet, &old_parts);
        // What changed last is restored first.
        old.extend(texts);
        undo.extend(more);
        for f in &mut old {
            let v = axis.of(f.at);
            if f.sheet == sheet && v >= at {
                f.at = axis.with(f.at, v + count);
            }
        }
        let inverse = SheetOp::Insert {
            sheet,
            axis,
            at,
            count,
            cells,
            widths,
            styles: removed_styles,
            parts: old_parts,
            formulas: Formulas::Set(old),
        };
        Ok(with_more(inverse, undo))
    }

    fn set_part(&mut self, sheet: usize, part: &SheetPart) -> Result<SheetOp, SheetError> {
        self.check_sheet(sheet)?;
        check_part(part)?;
        if let SheetPart::Tables(list) = part {
            self.check_table_names(Some(sheet), list)?;
        }
        if let SheetPart::Tab(tab) = part
            && !tab.is_shown()
            && !self.others_shown(sheet)
        {
            return Err(SheetError::LastSheet);
        }
        let part = self.sheets[sheet].set_part(part.clone());
        Ok(SheetOp::SetPart { sheet, part })
    }

    fn reorder(
        &mut self,
        sheet: usize,
        range: CellRange,
        from: &[u32],
        formulas: &[FormulaText],
    ) -> Result<SheetOp, SheetError> {
        self.check_sheet(sheet)?;
        let rows = range.bottom.wrapping_sub(range.top).wrapping_add(1) as usize;
        if !range.is_valid() || from.len() != rows {
            return Err(SheetError::BadOrder);
        }
        // Where each row goes; every row must be named once.
        let mut to = vec![u32::MAX; rows];
        for (i, f) in from.iter().enumerate() {
            match to.get_mut(*f as usize) {
                Some(t) if *t == u32::MAX => *t = i as u32,
                _ => return Err(SheetError::BadOrder),
            }
        }
        self.check_formula_targets(formulas, |s, p| {
            let row = match range.contains(p) && s == sheet {
                true => range.top + from[(p.row - range.top) as usize],
                false => p.row,
            };
            Some((s, CellRef { row, ..p }))
        })?;

        let cells = &mut self.sheets[sheet].cells;
        let mut middle = cells.split_off(&CellRef {
            row: range.top,
            col: 0,
        });
        let mut below = middle.split_off(&CellRef {
            row: range.bottom + 1,
            col: 0,
        });
        let mut middle: BTreeMap<CellRef, Cell> = middle
            .into_iter()
            .map(|(p, c)| {
                let row = match range.contains(p) {
                    true => range.top + to[(p.row - range.top) as usize],
                    false => p.row,
                };
                (CellRef { row, ..p }, c)
            })
            .collect();
        cells.append(&mut middle);
        cells.append(&mut below);
        let place = |r: CellRange| {
            let within = r.top == r.bottom
                && range.contains(CellRef {
                    row: r.top,
                    col: r.left,
                });
            within.then(|| range.top + to[(r.top - range.top) as usize])
        };
        for link in &mut self.sheets[sheet].links {
            if let Some(row) = place(link.range) {
                (link.range.top, link.range.bottom) = (row, row);
            }
        }
        let comments = &mut self.sheets[sheet].comments;
        if comments.keys().any(|p| range.contains(*p)) {
            *comments = std::mem::take(comments)
                .into_iter()
                .map(|(p, c)| {
                    let row = match range.contains(p) {
                        true => range.top + to[(p.row - range.top) as usize],
                        false => p.row,
                    };
                    (CellRef { row, ..p }, c)
                })
                .collect();
        }
        let mut old = self.set_formulas(formulas);
        for f in &mut old {
            if f.sheet == sheet && range.contains(f.at) {
                f.at.row = range.top + from[(f.at.row - range.top) as usize];
            }
        }
        Ok(SheetOp::Reorder {
            sheet,
            range,
            from: to,
            formulas: old,
        })
    }

    fn add_sheet(
        &mut self,
        index: usize,
        sheet: &Sheet,
        formulas: &[FormulaText],
    ) -> Result<SheetOp, SheetError> {
        if index > self.sheets.len() {
            return Err(SheetError::NoSheet(index));
        }
        check_sheet_name(&sheet.name)?;
        self.check_unique(&sheet.name, None)?;
        for (p, c) in &sheet.cells {
            check_cell(*p)?;
            self.check_style(c.style)?;
        }
        for (&col, &width) in &sheet.col_widths {
            check_col(col)?;
            check_width(width)?;
        }
        self.check_band_styles(sheet)?;
        check_parts(sheet)?;
        self.check_table_names(None, &sheet.tables)?;
        self.check_formula_targets(formulas, |s, p| match s {
            s if s < index => Some((s, p)),
            s if s > index => Some((s - 1, p)),
            _ => None,
        })?;

        self.sheets.insert(index, sheet.clone());
        self.move_name_sheets(|s| Some(s + usize::from(s >= index)));
        let mut old = self.set_formulas(formulas);
        for f in &mut old {
            if f.sheet > index {
                f.sheet -= 1;
            }
        }
        Ok(SheetOp::RemoveSheet {
            index,
            formulas: Formulas::Set(old),
        })
    }

    fn remove_sheet(&mut self, index: usize, formulas: &Formulas) -> Result<SheetOp, SheetError> {
        self.check_sheet(index)?;
        if let Formulas::Set(list) = formulas {
            self.check_formula_targets(list, |s, p| Some((if s < index { s } else { s + 1 }, p)))?;
        }

        let names = self.names.clone();
        let removed = self.sheets.remove(index);
        self.move_name_sheets(|s| match s {
            s if s == index => None,
            s => Some(s - usize::from(s > index)),
        });
        let names_lost = names.len() != self.names.len();
        let change = StructureChange::SheetRemoved {
            name: &removed.name,
        };
        let texts = self.update_formulas(formulas, change, |_, _| false);
        // `usize::MAX`: the sheet itself is put back as it was.
        let follow = self.follow(formulas, change, usize::MAX, &[]);
        let changes = tables::table_changes(&removed.tables, &[]);
        let (mut old, mut more) = self.follow_tables(formulas, &changes, usize::MAX, &[]);
        old.extend(texts);
        more.extend(follow);
        for op in &mut more {
            if let SheetOp::SetPart { sheet, .. } = op
                && *sheet >= index
            {
                *sheet += 1;
            }
        }
        // Names as they are now would leave out the ones of this sheet.
        let names_changed = more.iter().any(|op| matches!(op, SheetOp::SetNames(_)));
        more.retain(|op| !matches!(op, SheetOp::SetNames(_)));
        if names_lost || names_changed {
            more.push(SheetOp::SetNames(names));
        }
        for f in &mut old {
            if f.sheet >= index {
                f.sheet += 1;
            }
        }
        let inverse = SheetOp::AddSheet {
            index,
            sheet: Box::new(removed),
            formulas: old,
        };
        Ok(with_more(inverse, more))
    }

    fn rename_sheet(
        &mut self,
        index: usize,
        name: &str,
        formulas: &Formulas,
    ) -> Result<SheetOp, SheetError> {
        self.check_sheet(index)?;
        check_sheet_name(name)?;
        self.check_unique(name, Some(index))?;
        if let Formulas::Set(list) = formulas {
            self.check_formula_targets(list, |s, p| Some((s, p)))?;
        }

        let old_name = std::mem::replace(&mut self.sheets[index].name, name.to_owned());
        let change = StructureChange::SheetRenamed {
            old: &old_name,
            new: name,
        };
        let old = self.update_formulas(formulas, change, |_, _| false);
        let more = self.follow(formulas, change, usize::MAX, &[]);
        let inverse = SheetOp::RenameSheet {
            index,
            name: old_name,
            formulas: Formulas::Set(old),
        };
        Ok(with_more(inverse, more))
    }

    fn move_sheet(&mut self, from: usize, to: usize) -> Result<SheetOp, SheetError> {
        self.check_sheet(from)?;
        self.check_sheet(to)?;
        let sheet = self.sheets.remove(from);
        self.sheets.insert(to, sheet);
        self.move_name_sheets(|s| {
            Some(match s {
                s if s == from => to,
                s if from < s && s <= to => s - 1,
                s if to <= s && s < from => s + 1,
                s => s,
            })
        });
        Ok(SheetOp::MoveSheet { from: to, to: from })
    }

    fn batch(&mut self, ops: &[SheetOp]) -> Result<SheetOp, SheetError> {
        Ok(SheetOp::Batch(crate::history::apply_all(self, ops)?))
    }
}

impl Document for Workbook {
    type Op = SheetOp;
    type Error = SheetError;

    fn apply(&mut self, op: &SheetOp) -> Result<SheetOp, SheetError> {
        match op {
            SheetOp::SetCell { sheet, at, cell } => self.set_cell(*sheet, *at, cell),
            SheetOp::SetStyle { sheet, at, style } => self.set_style(*sheet, *at, *style),
            SheetOp::AddStyle(style) => {
                if self.styles.len() >= u32::MAX as usize {
                    return Err(SheetError::NoStyle(u32::MAX));
                }
                self.styles.push(style.clone());
                Ok(SheetOp::RemoveLastStyle)
            }
            SheetOp::RemoveLastStyle => self.remove_last_style(),
            SheetOp::SetColWidth { sheet, col, width } => self.set_col_width(*sheet, *col, *width),
            SheetOp::SetBandStyle {
                sheet,
                axis,
                index,
                style,
            } => self.set_band_style(*sheet, *axis, *index, *style),
            SheetOp::Insert {
                sheet,
                axis,
                at,
                count,
                cells,
                widths,
                styles,
                parts,
                formulas,
            } => self.insert(
                *sheet, *axis, *at, *count, cells, widths, styles, parts, formulas,
            ),
            SheetOp::Delete {
                sheet,
                axis,
                at,
                count,
                styles,
                parts,
                formulas,
            } => self.delete(*sheet, *axis, *at, *count, styles, parts, formulas),
            SheetOp::SetPart { sheet, part } => self.set_part(*sheet, part),
            SheetOp::ChangeTables {
                sheet,
                tables,
                formulas,
            } => self.change_tables(*sheet, tables, formulas),
            SheetOp::Reorder {
                sheet,
                range,
                from,
                formulas,
            } => self.reorder(*sheet, *range, from, formulas),
            SheetOp::AddSheet {
                index,
                sheet,
                formulas,
            } => self.add_sheet(*index, sheet, formulas),
            SheetOp::RemoveSheet { index, formulas } => self.remove_sheet(*index, formulas),
            SheetOp::RenameSheet {
                index,
                name,
                formulas,
            } => self.rename_sheet(*index, name, formulas),
            SheetOp::MoveSheet { from, to } => self.move_sheet(*from, *to),
            SheetOp::SetNames(names) => {
                self.check_names(names)?;
                let old = std::mem::replace(&mut self.names, names.clone());
                Ok(SheetOp::SetNames(old))
            }
            SheetOp::SetBookProtection(new) => {
                let old = std::mem::replace(&mut self.protection, (**new).clone());
                Ok(SheetOp::SetBookProtection(Box::new(old)))
            }
            SheetOp::SetDesign(new) => {
                let old = self.swap_design((**new).clone());
                Ok(SheetOp::SetDesign(Box::new(old)))
            }
            SheetOp::Batch(ops) => self.batch(ops),
        }
    }
}

/// A place in a workbook, for suggestions.
#[derive(Clone, Debug, PartialEq)]
pub enum SheetTarget {
    /// The name of the sheet at this index.
    SheetName(usize),
    /// The whole sheet at this index.
    Sheet(usize),
    Cell {
        sheet: usize,
        at: CellRef,
    },
    ColWidth {
        sheet: usize,
        col: u32,
    },
    /// The format of a whole row or column.
    BandStyle {
        sheet: usize,
        axis: Axis,
        index: u32,
    },
    /// Rows or columns `at..at + count`.
    Band {
        sheet: usize,
        axis: Axis,
        at: u32,
        count: u32,
    },
    Style(u32),
    /// The merged ranges, row heights and so on.
    Part {
        sheet: usize,
        kind: PartKind,
    },
    Range {
        sheet: usize,
        range: CellRange,
    },
    /// The defined names.
    Names,
    /// The protection of the workbook.
    Protection,
}

/// The content of a [`SheetTarget`]; `None` where there is nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum SheetValue {
    Name(Option<String>),
    Sheet(Option<Box<Sheet>>),
    Cell(Option<Cell>),
    Width(Option<f64>),
    /// Cells and, for columns, widths in the band.
    Band {
        cells: Vec<(CellRef, Cell)>,
        widths: Vec<(u32, f64)>,
    },
    Style(Option<Style>),
    BandStyle(Option<StyleId>),
    Part(Option<SheetPart>),
    /// The cells of a range.
    Cells(Vec<(CellRef, Cell)>),
    Names(Vec<DefinedName>),
    Protection(Box<BookProtection>),
}

impl Inspect for Workbook {
    type Target = SheetTarget;
    type Value = SheetValue;

    fn targets(&self, op: &SheetOp) -> Vec<SheetTarget> {
        use SheetTarget as T;
        match *op {
            SheetOp::SetCell { sheet, at, .. } | SheetOp::SetStyle { sheet, at, .. } => {
                vec![T::SheetName(sheet), T::Cell { sheet, at }]
            }
            SheetOp::AddStyle(_) => vec![T::Style(self.styles.len() as u32)],
            SheetOp::RemoveLastStyle => self
                .styles
                .len()
                .checked_sub(1)
                .map(|i| T::Style(i as u32))
                .into_iter()
                .collect(),
            SheetOp::SetColWidth { sheet, col, .. } => {
                vec![T::SheetName(sheet), T::ColWidth { sheet, col }]
            }
            SheetOp::SetBandStyle {
                sheet, axis, index, ..
            } => vec![T::SheetName(sheet), T::BandStyle { sheet, axis, index }],
            SheetOp::Insert {
                sheet,
                axis,
                at,
                count,
                ..
            }
            | SheetOp::Delete {
                sheet,
                axis,
                at,
                count,
                ..
            } => {
                vec![
                    T::SheetName(sheet),
                    T::Band {
                        sheet,
                        axis,
                        at,
                        count,
                    },
                ]
            }
            SheetOp::SetPart { sheet, ref part } => {
                let kind = part.kind();
                vec![T::SheetName(sheet), T::Part { sheet, kind }]
            }
            SheetOp::ChangeTables { sheet, .. } => {
                let kind = PartKind::Tables;
                vec![T::SheetName(sheet), T::Part { sheet, kind }]
            }
            SheetOp::Reorder { sheet, range, .. } => {
                vec![T::SheetName(sheet), T::Range { sheet, range }]
            }
            SheetOp::AddSheet { index, .. } | SheetOp::RenameSheet { index, .. } => {
                vec![T::SheetName(index)]
            }
            SheetOp::RemoveSheet { index, .. } => vec![T::Sheet(index)],
            SheetOp::MoveSheet { from, to } if from == to => vec![T::SheetName(from)],
            SheetOp::MoveSheet { from, to } => vec![T::SheetName(from), T::SheetName(to)],
            SheetOp::SetNames(_) => vec![T::Names],
            SheetOp::SetBookProtection(_) => vec![T::Protection],
            SheetOp::SetDesign(_) => vec![T::Style(0)],
            SheetOp::Batch(ref ops) => {
                let mut all: Vec<T> = Vec::new();
                for t in ops.iter().flat_map(|op| self.targets(op)) {
                    if !all.contains(&t) {
                        all.push(t);
                    }
                }
                all
            }
        }
    }

    fn read(&self, target: &SheetTarget) -> SheetValue {
        let sheet = |i: usize| self.sheets.get(i);
        match *target {
            SheetTarget::SheetName(i) => SheetValue::Name(sheet(i).map(|s| s.name.clone())),
            SheetTarget::Sheet(i) => SheetValue::Sheet(sheet(i).map(|s| Box::new(s.clone()))),
            SheetTarget::Cell { sheet: i, at } => {
                SheetValue::Cell(sheet(i).and_then(|s| s.cells.get(&at)).cloned())
            }
            SheetTarget::ColWidth { sheet: i, col } => {
                SheetValue::Width(sheet(i).and_then(|s| s.col_widths.get(&col)).copied())
            }
            SheetTarget::BandStyle {
                sheet: i,
                axis,
                index,
            } => SheetValue::BandStyle(sheet(i).and_then(|s| {
                let styles = match axis {
                    Axis::Rows => &s.row_styles,
                    Axis::Cols => &s.col_styles,
                };
                styles.get(&index).copied()
            })),
            SheetTarget::Band {
                sheet: i,
                axis,
                at,
                count,
            } => {
                let end = at.saturating_add(count);
                let (mut cells, mut widths) = (Vec::new(), Vec::new());
                if let Some(s) = sheet(i) {
                    cells = match axis {
                        Axis::Rows => band_rows(&s.cells, at, end),
                        Axis::Cols => s
                            .cells
                            .iter()
                            .filter(|(p, _)| (at..end).contains(&p.col))
                            .map(clone_entry)
                            .collect(),
                    };
                    if axis == Axis::Cols {
                        widths = s.col_widths.range(at..end).map(|(&c, &w)| (c, w)).collect();
                    }
                }
                SheetValue::Band { cells, widths }
            }
            SheetTarget::Part { sheet: i, kind } => {
                SheetValue::Part(sheet(i).map(|s| s.part(kind)))
            }
            SheetTarget::Range { sheet: i, range } => SheetValue::Cells(match sheet(i) {
                Some(s) => band_rows(&s.cells, range.top, range.bottom.saturating_add(1))
                    .into_iter()
                    .filter(|(p, _)| range.contains(*p))
                    .collect(),
                None => Vec::new(),
            }),
            SheetTarget::Style(i) => SheetValue::Style(self.styles.get(i as usize).cloned()),
            SheetTarget::Names => SheetValue::Names(self.names.clone()),
            SheetTarget::Protection => SheetValue::Protection(Box::new(self.protection.clone())),
        }
    }

    /// Formula results are left out: they change on every recalculation.
    fn same(then: &SheetValue, now: &SheetValue) -> bool {
        fn cells<'a>(
            a: impl ExactSizeIterator<Item = (&'a CellRef, &'a Cell)>,
            b: impl ExactSizeIterator<Item = (&'a CellRef, &'a Cell)>,
        ) -> bool {
            a.len() == b.len() && a.zip(b).all(|((p, a), (q, b))| p == q && same_cell(a, b))
        }
        match (then, now) {
            (SheetValue::Cell(Some(a)), SheetValue::Cell(Some(b))) => same_cell(a, b),
            (SheetValue::Sheet(Some(a)), SheetValue::Sheet(Some(b))) => {
                a.name == b.name
                    && a.col_widths == b.col_widths
                    && a.col_styles == b.col_styles
                    && a.row_styles == b.row_styles
                    && PartKind::ALL.iter().all(|k| a.part(*k) == b.part(*k))
                    && cells(a.cells.iter(), b.cells.iter())
            }
            (
                SheetValue::Band {
                    cells: a,
                    widths: wa,
                },
                SheetValue::Band {
                    cells: b,
                    widths: wb,
                },
            ) => wa == wb && cells(a.iter().map(|(p, c)| (p, c)), b.iter().map(|(p, c)| (p, c))),
            (SheetValue::Cells(a), SheetValue::Cells(b)) => {
                cells(a.iter().map(|(p, c)| (p, c)), b.iter().map(|(p, c)| (p, c)))
            }
            _ => then == now,
        }
    }
}

fn same_cell(a: &Cell, b: &Cell) -> bool {
    a.formula == b.formula && a.style == b.style && (a.formula.is_some() || a.value == b.value)
}

fn clone_entry((p, c): (&CellRef, &Cell)) -> (CellRef, Cell) {
    (*p, c.clone())
}

fn band_rows(cells: &BTreeMap<CellRef, Cell>, at: u32, end: u32) -> Vec<(CellRef, Cell)> {
    cells
        .range(CellRef { row: at, col: 0 }..CellRef { row: end, col: 0 })
        .map(clone_entry)
        .collect()
}

#[cfg(test)]
mod tests;
