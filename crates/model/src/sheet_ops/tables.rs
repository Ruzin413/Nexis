//! Tables follow the cells under them, and formulas follow the tables.
//!
//! The functions here give the operations for what a user does to a table;
//! the caller applies them as one step.

use std::collections::BTreeMap;

use super::*;
use crate::sheet::{
    CellValue, DEFAULT_TABLE_STYLE, Filter, Table, TableColumn, TableLook, TableLooks, Total,
    free_name, same_name,
};

/// What happened to a table, for rewriting formulas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TableChange {
    Renamed {
        old: String,
        new: String,
    },
    Removed {
        name: String,
    },
    ColumnRenamed {
        table: String,
        old: String,
        new: String,
    },
    ColumnRemoved {
        table: String,
        name: String,
    },
}

impl TableChange {
    /// Whether one of the tables may be named in `formula`: a quick look
    /// before it is read.
    pub fn any_in(changes: &[TableChange], formula: &str) -> bool {
        let is_in = |name: &str| match name.is_ascii() {
            true => {
                let mut parts = formula.as_bytes().windows(name.len().max(1));
                parts.any(|w| w.eq_ignore_ascii_case(name.as_bytes()))
            }
            false => formula.to_lowercase().contains(&name.to_lowercase()),
        };
        changes.iter().any(|c| match c {
            TableChange::Renamed { old: name, .. }
            | TableChange::Removed { name }
            | TableChange::ColumnRenamed { table: name, .. }
            | TableChange::ColumnRemoved { table: name, .. } => is_in(name),
        })
    }
}

/// What a user typed into cells, as operations.
#[derive(Clone, Debug, Default)]
pub struct TableEdit {
    /// The cells, and new names for columns whose header was among them.
    pub typed: Vec<SheetOp>,
    /// What tables do on their own then: they grow, and fill a column with
    /// its formula. As a step of its own, undo takes back only this first.
    pub auto: Vec<SheetOp>,
}

/// Why something cannot be done to a table, in words for the user.
pub type Refusal = &'static str;

const NO_TABLE: Refusal = "The table is not there any more.";
const NO_ROOM: Refusal = "There is no room for the table on the sheet.";

/// The changes that lead from `old` to `new`, one after another.
pub(super) fn table_changes(old: &[Table], new: &[Table]) -> Vec<TableChange> {
    let mut out = Vec::new();
    for t in old {
        let Some(now) = new.iter().find(|n| n.id == t.id) else {
            out.push(TableChange::Removed {
                name: t.name.clone(),
            });
            continue;
        };
        if now.name != t.name {
            out.push(TableChange::Renamed {
                old: t.name.clone(),
                new: now.name.clone(),
            });
        }
        let names: HashMap<u32, &str> = now.columns.iter().map(|c| (c.id, &*c.name)).collect();
        for c in &t.columns {
            match names.get(&c.id) {
                None => out.push(TableChange::ColumnRemoved {
                    table: now.name.clone(),
                    name: c.name.clone(),
                }),
                Some(n) if *n != c.name => out.push(TableChange::ColumnRenamed {
                    table: now.name.clone(),
                    old: c.name.clone(),
                    new: (*n).to_owned(),
                }),
                _ => {}
            }
        }
    }
    out
}

pub(super) fn tables_fit(tables: &[Table]) -> bool {
    let apart = |(i, t): (usize, &Table)| {
        let mut others = tables[..i].iter();
        others.all(|o| o.id != t.id && !o.range.intersects(&t.range))
    };
    tables.iter().all(Table::is_valid) && tables.iter().enumerate().all(apart)
}

/// Whether tables keep a header and a row of data when these rows go.
pub(super) fn check_delete(
    sheet: &Sheet,
    axis: Axis,
    at: u32,
    count: u32,
) -> Result<(), SheetError> {
    if axis == Axis::Cols {
        return Ok(());
    }
    let last = at + count - 1;
    let inside = |r: u32| (at..=last).contains(&r);
    for t in &sheet.tables {
        let data = t.data();
        if inside(t.range.top) && inside(t.range.bottom) {
            continue;
        }
        if t.header_row().is_some_and(inside) || (inside(data.top) && inside(data.bottom)) {
            return Err(SheetError::TableRows(t.name.clone()));
        }
    }
    Ok(())
}

pub(super) fn shift_tables(sheet: &mut Sheet, axis: Axis, at: u32, count: u32, insert: bool) {
    for mut t in std::mem::take(&mut sheet.tables) {
        let old = t.range;
        let (first, last) = match axis {
            Axis::Rows => (old.top, old.bottom),
            Axis::Cols => (old.left, old.right),
        };
        let Some((from, to)) = moved(first, last, at, count, axis, insert) else {
            // Without its filter, the rows show again.
            if t.filter.is_some_and(|f| !f.columns.is_empty()) {
                sheet.hidden_rows.set(old.top, old.bottom, None);
            }
            continue;
        };
        match axis {
            Axis::Rows => {
                let gone = !insert && (at..at + count).contains(&old.bottom);
                (t.range.top, t.range.bottom) = (from, to);
                t.totals &= !gone;
            }
            Axis::Cols => {
                (t.range.left, t.range.right) = (from, to);
                if insert && at > first && at <= last {
                    for i in 0..count {
                        t.add_column((at - first + i) as usize, "");
                    }
                } else if !insert {
                    let mut col = first;
                    t.columns.retain(|_| {
                        col += 1;
                        !(at..at + count).contains(&(col - 1))
                    });
                }
                // Pushed off the end of the sheet.
                t.columns.truncate((to - from + 1) as usize);
            }
        }
        if let Some(mut f) = t.filter.take() {
            if axis == Axis::Cols {
                let columns = std::mem::take(&mut f.columns).into_iter();
                let place = |(c, k)| {
                    let col = old.left + c;
                    Some((moved(col, col, at, count, axis, insert)?.0 - from, k))
                };
                f.columns = columns.filter_map(place).collect();
            }
            f.range = t.filter_range();
            t.filter = Some(f);
        }
        sheet.tables.push(t);
    }
}

/// Writes the names of new columns into the header cells of columns
/// `at..at + count`.
pub(super) fn fill_headers(sheet: &mut Sheet, at: u32, count: u32) {
    let Sheet { tables, cells, .. } = sheet;
    for t in tables {
        let Some(row) = t.header_row() else { continue };
        for (i, c) in t.columns.iter().enumerate() {
            let at_cell = CellRef {
                row,
                col: t.range.left + i as u32,
            };
            if !(at..at + count).contains(&at_cell.col) {
                continue;
            }
            // It looks like the header cell before it.
            let before = at_cell.col.checked_sub(1).map(|col| CellRef { row, col });
            let style = before.and_then(|b| cells.get(&b)).map(|c| c.style);
            let cell = cells.entry(at_cell).or_insert_with(|| Cell {
                style: style.unwrap_or_default(),
                ..Cell::default()
            });
            if is_blank(cell) {
                cell.value = CellValue::Text(c.name.clone());
            }
        }
    }
}

impl Workbook {
    pub(super) fn check_table_names(
        &self,
        sheet: Option<usize>,
        tables: &[Table],
    ) -> Result<(), SheetError> {
        let others = self.tables().filter(|(i, _)| Some(*i) != sheet);
        let mut seen: HashSet<String> = others.map(|(_, t)| t.name.to_lowercase()).collect();
        for t in tables {
            if !seen.insert(t.name.to_lowercase()) {
                return Err(SheetError::DuplicateTable(t.name.clone()));
            }
        }
        Ok(())
    }

    pub(super) fn change_tables(
        &mut self,
        sheet: usize,
        tables: &[Table],
        formulas: &Formulas,
    ) -> Result<SheetOp, SheetError> {
        self.check_sheet(sheet)?;
        check_part(&SheetPart::Tables(tables.to_vec()))?;
        self.check_table_names(Some(sheet), tables)?;
        if let Formulas::Set(list) = formulas {
            self.check_formula_targets(list, |s, p| Some((s, p)))?;
        }
        let old = std::mem::replace(&mut self.sheets[sheet].tables, tables.to_vec());
        let changes = table_changes(&old, tables);
        let restored = [SheetPart::Tables(old.clone())];
        let (texts, more) = match formulas {
            Formulas::Set(list) => (self.set_formulas(list), Vec::new()),
            Formulas::Rewrite(_) => self.follow_tables(formulas, &changes, sheet, &restored),
        };
        let inverse = SheetOp::ChangeTables {
            sheet,
            tables: old,
            formulas: Formulas::Set(texts),
        };
        Ok(with_more(inverse, more))
    }

    /// Rewrites all formulas after tables changed. Returns what restores them.
    pub(super) fn follow_tables(
        &mut self,
        formulas: &Formulas,
        changes: &[TableChange],
        own: usize,
        restored: &[SheetPart],
    ) -> (Vec<FormulaText>, Vec<SheetOp>) {
        if changes.is_empty() || matches!(formulas, Formulas::Set(_)) {
            return Default::default();
        }
        let change = StructureChange::Tables(changes);
        let old = self.update_formulas(formulas, change, |_, _| false);
        (old, self.follow(formulas, change, own, restored))
    }

    fn found(&self, sheet: usize, id: u32) -> Result<(&Sheet, usize), Refusal> {
        let s = self.sheets.get(sheet).ok_or(NO_TABLE)?;
        let i = s.tables.iter().position(|t| t.id == id).ok_or(NO_TABLE)?;
        Ok((s, i))
    }
}

fn is_blank(cell: &Cell) -> bool {
    cell.value == CellValue::Empty && cell.formula.is_none()
}

fn blank_at(sheet: &Sheet, at: CellRef) -> bool {
    sheet.cells.get(&at).is_none_or(is_blank)
}

/// The text a header cell with this content gets.
fn header_text(cell: Option<&Cell>) -> String {
    let text = match cell.map(|c| &c.value) {
        None | Some(CellValue::Empty) => String::new(),
        Some(CellValue::Text(s) | CellValue::Error(s)) => s.clone(),
        Some(CellValue::Number(n)) => n.to_string(),
        Some(CellValue::Bool(b)) => b.to_string().to_uppercase(),
    };
    // Excel's limit.
    text.chars().take(255).collect()
}

fn text_cell(text: &str, style: StyleId) -> Cell {
    Cell {
        value: CellValue::Text(text.to_owned()),
        style,
        ..Cell::default()
    }
}

fn formula_cell(text: String, style: StyleId) -> Cell {
    Cell {
        formula: Some(text),
        style,
        ..Cell::default()
    }
}

/// `formula` for a cell so many rows further down.
fn copied(rewrite: RewriteFn, host: &str, formula: &str, rows: i64) -> String {
    let change = StructureChange::Copied { rows, cols: 0 };
    rewrite(formula, host, &change).unwrap_or_else(|| formula.to_owned())
}

/// The formula of column `i` for row `row`, made from the one in `near`,
/// a data row, where that cell still has it.
fn column_formula(
    sheet: &Sheet,
    t: &Table,
    i: usize,
    near: u32,
    row: u32,
    rewrite: RewriteFn,
) -> Option<String> {
    let formula = t.columns[i].formula.as_ref()?;
    let col = t.range.left + i as u32;
    let cell = sheet.cells.get(&CellRef { row: near, col });
    let (text, from) = match cell.and_then(|c| c.formula.as_ref()) {
        Some(f) => (f, near),
        None => (formula, t.data().top),
    };
    let rows = i64::from(row) - i64::from(from);
    Some(copied(rewrite, &sheet.name, text, rows))
}

/// The operations for typing or pasting `cells`. Use it in place of
/// [`SheetOp::SetCell`] wherever a user changes content: typing right below
/// or beside a table makes it grow, and a changed header renames its column.
/// Costs nothing more on a sheet without tables.
pub fn edit_cells(
    wb: &Workbook,
    sheet: usize,
    cells: Vec<(CellRef, Option<Cell>)>,
    rewrite: RewriteFn,
) -> TableEdit {
    let mut edit = TableEdit::default();
    let touched = wb.sheets.get(sheet).filter(|s| {
        let near = |t: &Table| {
            let reach = CellRange {
                bottom: t.range.bottom + 1,
                right: t.range.right + 1,
                ..t.range
            };
            cells.iter().any(|(at, _)| reach.contains(*at))
        };
        s.tables.iter().any(near)
    });
    let Some(s) = touched else {
        edit.typed = cells
            .into_iter()
            .map(|(at, cell)| SheetOp::SetCell { sheet, at, cell })
            .collect();
        return edit;
    };

    let mut new: BTreeMap<CellRef, Option<Cell>> = cells.into_iter().collect();
    let mut tables = s.tables.clone();
    for t in &mut tables {
        rename_columns(t, &mut new);
        read_totals(t, &new);
    }
    let set = |(at, cell): (&CellRef, &Option<Cell>)| SheetOp::SetCell {
        sheet,
        at: *at,
        cell: cell.clone(),
    };
    edit.typed = new.iter().map(set).collect();
    if tables != s.tables {
        edit.typed.push(SheetOp::ChangeTables {
            sheet,
            tables: tables.clone(),
            formulas: Formulas::Rewrite(rewrite),
        });
    }

    let before = tables.clone();
    let mut fill = Vec::new();
    for i in 0..tables.len() {
        grow(s, &mut tables, i, &new, rewrite, &mut fill);
        calculate(s, &mut tables[i], &new, rewrite, &mut fill);
    }
    if tables != before {
        edit.auto.push(SheetOp::ChangeTables {
            sheet,
            tables,
            formulas: Formulas::default(),
        });
    }
    edit.auto.extend(fill.into_iter().map(|(at, cell)| {
        let cell = Some(cell);
        SheetOp::SetCell { sheet, at, cell }
    }));
    edit
}

/// Renames columns whose header cell is among `new`, and makes these cells
/// the text a header has to be.
fn rename_columns(t: &mut Table, new: &mut BTreeMap<CellRef, Option<Cell>>) {
    let Some(row) = t.header_row() else { return };
    let from = CellRef {
        row,
        col: t.range.left,
    };
    let to = CellRef {
        row,
        col: t.range.right,
    };
    for (at, cell) in new.range_mut(from..=to) {
        let i = (at.col - t.range.left) as usize;
        let old = std::mem::take(&mut t.columns[i].name);
        let mut text = header_text(cell.as_ref());
        // A formula has no result yet that could be the name.
        if text.is_empty() && cell.as_ref().is_some_and(|c| c.formula.is_some()) {
            text = old;
        }
        let name = t.free_name(&text);
        let style = cell.as_ref().map(|c| c.style).unwrap_or_default();
        *cell = Some(text_cell(&name, style));
        t.columns[i].name = name;
    }
}

/// Takes what was typed into the total row for the totals of the columns.
fn read_totals(t: &mut Table, new: &BTreeMap<CellRef, Option<Cell>>) {
    let Some(row) = t.total_row() else { return };
    let range = |col| CellRef { row, col };
    for (at, cell) in new.range(range(t.range.left)..=range(t.range.right)) {
        let c = &mut t.columns[(at.col - t.range.left) as usize];
        c.total = match cell {
            Some(Cell {
                formula: Some(f), ..
            }) => {
                let kinds = [
                    Total::Average,
                    Total::Count,
                    Total::CountNumbers,
                    Total::Max,
                    Total::Min,
                    Total::StdDev,
                    Total::Sum,
                    Total::Var,
                ];
                let same = |k: &Total| {
                    k.formula(&t.name, &c.name)
                        .is_some_and(|g| same_name(&g, f))
                };
                let known = kinds.into_iter().find(same);
                known.unwrap_or_else(|| Total::Custom(f.clone()))
            }
            Some(Cell {
                value: CellValue::Text(s),
                ..
            }) => Total::Label(s.clone()),
            _ => Total::None,
        };
    }
}

/// Lets table `i` take in what was typed right below or right beside it.
fn grow(
    s: &Sheet,
    tables: &mut [Table],
    i: usize,
    new: &BTreeMap<CellRef, Option<Cell>>,
    rewrite: RewriteFn,
    fill: &mut Vec<(CellRef, Cell)>,
) {
    let typed = |at| matches!(new.get(&at), Some(Some(c)) if !is_blank(c));
    let old = tables[i].range;
    let mut range = old;
    // The next row or column joins if something was typed there and nothing
    // was there before.
    let joins = |part: CellRange| {
        let mut cells = (part.top..=part.bottom)
            .flat_map(|row| (part.left..=part.right).map(move |col| CellRef { row, col }));
        let free = |r: &CellRange| !r.intersects(&part);
        part.is_valid()
            && tables
                .iter()
                .enumerate()
                .all(|(j, t)| j == i || free(&t.range))
            && s.merges.iter().all(free)
            && cells.clone().any(typed)
            && cells.all(|at| new.contains_key(&at) || blank_at(s, at))
    };
    if !tables[i].totals {
        let below = |r: CellRange| CellRange {
            top: r.bottom + 1,
            bottom: r.bottom + 1,
            ..r
        };
        while joins(below(range)) {
            range.bottom += 1;
        }
    }
    let beside = |r: CellRange| CellRange {
        left: r.right + 1,
        right: r.right + 1,
        ..r
    };
    while joins(beside(range)) {
        range.right += 1;
    }
    if range == old {
        return;
    }
    let t = &mut tables[i];
    let last = t.data().bottom;
    t.range = range;
    for col in old.right + 1..=range.right {
        let at = CellRef {
            row: range.top,
            col,
        };
        let cell = new.get(&at).and_then(Option::as_ref);
        let text = if t.header {
            header_text(cell)
        } else {
            String::new()
        };
        t.add_column(t.columns.len(), &text);
        if t.header {
            let beside = CellRef { col: col - 1, ..at };
            let style = cell.map_or_else(|| s.style_at(beside), |c| c.style);
            let name = t.columns.last().map_or("", |c| c.name.as_str());
            fill.push((at, text_cell(name, style)));
        }
    }
    fit_filter(t);
    let t = &tables[i];
    for row in last + 1..=t.data().bottom {
        fill.extend(row_like(s, t, last, row, old.right, new, rewrite));
    }
}

/// The cells of a new data row that looks like row `near`, up to column
/// `right`: formats and the formulas of calculated columns.
fn row_like(
    s: &Sheet,
    t: &Table,
    near: u32,
    row: u32,
    right: u32,
    new: &BTreeMap<CellRef, Option<Cell>>,
    rewrite: RewriteFn,
) -> Vec<(CellRef, Cell)> {
    let mut out = Vec::new();
    for col in t.range.left..=right {
        let at = CellRef { row, col };
        let style = s.style_at(CellRef { row: near, col });
        if let Some(Some(cell)) = new.get(&at)
            && !is_blank(cell)
        {
            if cell.style == StyleId::default() && style != cell.style {
                out.push((
                    at,
                    Cell {
                        style,
                        ..cell.clone()
                    },
                ));
            }
            continue;
        }
        let i = (col - t.range.left) as usize;
        let formula = column_formula(s, t, i, near, row, rewrite);
        if formula.is_some() || style != s.style_at(at) {
            out.push((
                at,
                Cell {
                    formula,
                    style,
                    ..Cell::default()
                },
            ));
        }
    }
    out
}

/// Fills a column with the formula typed into one of its cells, if the
/// others are blank or have the formula of the column.
fn calculate(
    s: &Sheet,
    t: &mut Table,
    new: &BTreeMap<CellRef, Option<Cell>>,
    rewrite: RewriteFn,
    fill: &mut Vec<(CellRef, Cell)>,
) {
    let data = t.data();
    let (from, to) = (
        CellRef {
            row: data.top,
            col: data.left,
        },
        CellRef {
            row: data.bottom,
            col: data.right,
        },
    );
    let mut typed = new
        .range(from..=to)
        .filter(|(at, _)| data.contains(**at))
        .filter_map(|(at, cell)| Some((*at, cell.as_ref()?.formula.as_ref()?)));
    // Several formulas at once were pasted, and stay as they are.
    let (Some((at, formula)), None) = (typed.next(), typed.next()) else {
        return;
    };
    let i = (at.col - data.left) as usize;
    let host = &s.name;
    let from_first = |row: u32| i64::from(row) - i64::from(data.top);
    let first = copied(rewrite, host, formula, -from_first(at.row));
    let old = t.columns[i].formula.replace(first.clone());
    if old.as_ref() == Some(&first) {
        return;
    }
    let others = (data.top..=data.bottom).filter(|row| *row != at.row);
    let fits = |row: u32| {
        let at = CellRef { row, ..at };
        let cell = match new.get(&at) {
            Some(cell) => cell.as_ref(),
            None => s.cells.get(&at),
        };
        match cell {
            Some(Cell {
                formula: Some(f), ..
            }) => old
                .as_ref()
                .is_some_and(|o| f == o || copied(rewrite, host, o, from_first(row)) == *f),
            cell => cell.is_none_or(is_blank),
        }
    };
    if !others.clone().all(fits) {
        t.columns[i].formula = old;
        return;
    }
    fill.retain(|(p, _)| p.col != at.col || !data.contains(*p) || *p == at);
    fill.extend(others.map(|row| {
        let at = CellRef { row, ..at };
        let text = copied(rewrite, host, &first, from_first(row));
        (at, formula_cell(text, s.style_at(at)))
    }));
}

fn fit_filter(t: &mut Table) {
    let range = t.filter_range();
    if let Some(f) = &mut t.filter {
        f.range = range;
    }
}

fn change(sheet: usize, tables: Vec<Table>, rewrite: RewriteFn) -> SheetOp {
    SheetOp::ChangeTables {
        sheet,
        tables,
        formulas: Formulas::Rewrite(rewrite),
    }
}

fn set(sheet: usize, at: CellRef, cell: Option<Cell>) -> SheetOp {
    SheetOp::SetCell { sheet, at, cell }
}

/// The cells of the calculated columns for rows that are to be inserted, for
/// the `cells` of [`SheetOp::Insert`].
pub fn inserted_rows(
    wb: &Workbook,
    sheet: usize,
    at: u32,
    count: u32,
    rewrite: RewriteFn,
) -> Vec<Entry> {
    let Some(s) = wb.sheets.get(sheet) else {
        return Vec::new();
    };
    let change = StructureChange::Inserted {
        sheet: &s.name,
        axis: Axis::Rows,
        at,
        count,
    };
    let mut out = Vec::new();
    for t in &s.tables {
        if at <= t.range.top || at > t.range.bottom {
            continue;
        }
        let data = t.data();
        let (near, now) = match at > data.top {
            true => (at - 1, at - 1),
            false => (data.top, data.top.saturating_add(count)),
        };
        for i in 0..t.columns.len() {
            let Some(text) = column_formula(s, t, i, near, near, rewrite) else {
                continue;
            };
            let text = rewrite(&text, &s.name, &change).unwrap_or(text);
            let col = t.range.left + i as u32;
            let style = s.style_at(CellRef { row: near, col });
            for row in at..at.saturating_add(count).min(MAX_ROWS) {
                let rows = i64::from(row) - i64::from(now);
                let text = copied(rewrite, &s.name, &text, rows);
                out.push((CellRef { row, col }, formula_cell(text, style)));
            }
        }
    }
    out
}

/// Deletes rows like Excel: a table that would lose all its data keeps one
/// blank row, and the header row of a table that stays cannot be deleted.
pub fn delete_rows(
    wb: &Workbook,
    sheet: usize,
    at: u32,
    count: u32,
    rewrite: RewriteFn,
) -> Result<Vec<SheetOp>, Refusal> {
    let tables = wb.sheets.get(sheet).map_or(&[][..], |s| &s.tables);
    let inside = |r: u32| r >= at && r - at < count;
    let mut kept = Vec::new();
    for t in tables {
        let data = t.data();
        if inside(t.range.top) && inside(t.range.bottom) {
            continue;
        }
        if t.header_row().is_some_and(inside) {
            return Err("The header row of a table cannot be deleted without the table.");
        }
        if inside(data.top) && inside(data.bottom) {
            kept.push(data.top);
        }
    }
    kept.sort_unstable();
    kept.dedup();
    let mut ops = Vec::new();
    let mut end = at.saturating_add(count);
    for row in kept.iter().rev().copied().chain([at.wrapping_sub(1)]) {
        let from = row.wrapping_add(1);
        if from < end {
            let op = SheetOp::delete(sheet, Axis::Rows, from, end - from);
            ops.push(op.rewriting(rewrite));
        }
        end = row;
    }
    // The rows left are now next to each other, from `at` on.
    for (i, row) in kept.iter().enumerate() {
        for (p, c) in band_rows(&wb.sheets[sheet].cells, *row, row + 1) {
            let place = CellRef {
                row: at + i as u32,
                ..p
            };
            let left = (c.style != StyleId::default()).then(|| Cell {
                style: c.style,
                ..Cell::default()
            });
            ops.push(set(sheet, place, left));
        }
    }
    Ok(ops)
}

/// Makes a table of `range`. `header` tells that its first row holds the
/// names of the columns; else a row for them is inserted above it.
pub fn create_table(
    wb: &Workbook,
    sheet: usize,
    mut range: CellRange,
    header: bool,
    rewrite: RewriteFn,
) -> Result<Vec<SheetOp>, Refusal> {
    let s = wb.sheets.get(sheet).ok_or(NO_ROOM)?;
    let mut ops = Vec::new();
    // A header needs a row below it, and a row above needs a header.
    if !header || range.top == range.bottom {
        range.bottom += 1;
    }
    if !range.is_valid() {
        return Err(NO_ROOM);
    }
    if s.tables.iter().any(|t| t.range.intersects(&range)) {
        return Err("A table cannot overlap another table.");
    }
    if s.pivots.iter().any(|p| p.range.intersects(&range)) {
        return Err("A table cannot overlap a pivot table.");
    }
    let mut merges = s.merges.clone();
    merges.retain(|m| !m.intersects(&range));
    if merges != s.merges {
        ops.push(SheetOp::SetPart {
            sheet,
            part: SheetPart::Merges(merges),
        });
    }
    if let Some(f) = &s.filter
        && f.range.intersects(&range)
    {
        let mut rows = s.hidden_rows.clone();
        rows.set(f.range.top, f.range.bottom, None);
        for part in [SheetPart::Filter(None), SheetPart::HiddenRows(rows)] {
            ops.push(SheetOp::SetPart { sheet, part });
        }
    }
    if !header {
        ops.push(SheetOp::insert(sheet, Axis::Rows, range.top, 1).rewriting(rewrite));
    }
    let id = wb.tables().map(|(_, t)| t.id).max().unwrap_or(0);
    let name = (1..).map(|i: u32| format!("Table{i}"));
    let mut name = name.skip_while(|n| wb.table_name_problem(n, None).is_some());
    let mut t = Table {
        id: id.saturating_add(1),
        name: name.next().unwrap_or_default(),
        range,
        header: true,
        style: Some(DEFAULT_TABLE_STYLE.to_owned()),
        row_stripes: true,
        ..Table::default()
    };
    t.filter = Some(Box::new(Filter {
        range,
        columns: BTreeMap::new(),
    }));
    for col in range.left..=range.right {
        let at = CellRef {
            row: range.top,
            col,
        };
        let cell = s.cells.get(&at).filter(|_| header);
        t.add_column(t.columns.len(), &header_text(cell));
        let name = &t.columns[t.columns.len() - 1].name;
        let new = text_cell(name, cell.map(|c| c.style).unwrap_or_default());
        if cell != Some(&new) {
            ops.push(set(sheet, at, Some(new)));
        }
    }
    if header {
        find_formulas(s, &mut t, rewrite);
    }
    let mut tables = s.tables.clone();
    if !header {
        shift_table_rows(&mut tables, range.top);
    }
    tables.push(t);
    ops.push(change(sheet, tables, rewrite));
    Ok(ops)
}

/// Gives the columns whose cells all have the same formula, seen from their
/// own row, that formula, so that new rows get it too.
fn find_formulas(s: &Sheet, t: &mut Table, rewrite: RewriteFn) {
    let data = t.data();
    for (col, column) in (data.left..=data.right).zip(&mut t.columns) {
        let formula = |row| {
            let cell = s.cells.get(&CellRef { row, col })?;
            // A formula over several cells belongs to them alone.
            cell.formula.as_ref().filter(|_| cell.spill.is_none())
        };
        let Some(first) = formula(data.top) else {
            continue;
        };
        let same = |row| {
            let rows = i64::from(row) - i64::from(data.top);
            formula(row).is_some_and(|f| copied(rewrite, &s.name, first, rows) == *f)
        };
        if (data.top + 1..=data.bottom).all(same) {
            column.formula = Some(first.clone());
        }
    }
}

/// Where tables are after one row is inserted at `at`.
fn shift_table_rows(tables: &mut Vec<Table>, at: u32) {
    let mut s = Sheet {
        tables: std::mem::take(tables),
        ..Sheet::default()
    };
    shift_tables(&mut s, Axis::Rows, at, 1, true);
    *tables = s.tables;
}

/// Changes the style, the bands or the filter of a table with `f`, which must
/// leave its cells and columns alone.
pub fn change_table(
    wb: &Workbook,
    sheet: usize,
    id: u32,
    rewrite: RewriteFn,
    f: impl FnOnce(&mut Table),
) -> Result<SheetOp, Refusal> {
    let (s, i) = wb.found(sheet, id)?;
    let mut tables = s.tables.clone();
    f(&mut tables[i]);
    Ok(change(sheet, tables, rewrite))
}

pub fn rename_table(
    wb: &Workbook,
    sheet: usize,
    id: u32,
    name: &str,
    rewrite: RewriteFn,
) -> Result<SheetOp, Refusal> {
    match wb.table_name_problem(name, Some(id)) {
        Some(why) => Err(why),
        None => change_table(wb, sheet, id, rewrite, |t| t.name = name.to_owned()),
    }
}

/// Shows or hides the header row. Hidden, the columns keep their names, but
/// the table has no filter then.
pub fn show_header(
    wb: &Workbook,
    sheet: usize,
    id: u32,
    show: bool,
    rewrite: RewriteFn,
) -> Result<Vec<SheetOp>, Refusal> {
    let (s, i) = wb.found(sheet, id)?;
    let mut tables = s.tables.clone();
    let mut ops = Vec::new();
    let range = tables[i].range;
    if tables[i].header == show {
        return Ok(ops);
    }
    if !show {
        let row = range.top;
        for col in range.left..=range.right {
            ops.push(set(sheet, CellRef { row, col }, None));
        }
        let t = &mut tables[i];
        t.header = false;
        t.filter = None;
        t.range.top += 1;
        ops.push(change(sheet, tables, rewrite));
        return Ok(ops);
    }
    // It goes into the row above if that is free, or else into a new one.
    let above = range.top.checked_sub(1).map(|row| CellRange {
        top: row,
        bottom: row,
        ..range
    });
    let free = |line: &CellRange| {
        let mut cells = (line.left..=line.right).map(|col| CellRef { row: line.top, col });
        let apart = |r: &CellRange| !r.intersects(line);
        cells.all(|at| blank_at(s, at))
            && s.merges.iter().all(apart)
            && s.tables.iter().all(|t| apart(&t.range))
            && s.pivots.iter().all(|p| apart(&p.range))
    };
    let row = match above.filter(free) {
        Some(line) => line.top,
        None => {
            ops.push(SheetOp::insert(sheet, Axis::Rows, range.top, 1).rewriting(rewrite));
            shift_table_rows(&mut tables, range.top);
            range.top
        }
    };
    let t = &mut tables[i];
    t.range.top = row;
    t.header = true;
    t.filter = Some(Box::new(Filter {
        range: t.filter_range(),
        columns: BTreeMap::new(),
    }));
    for (col, c) in (range.left..).zip(&t.columns) {
        let cell = text_cell(&c.name, StyleId::default());
        ops.push(set(sheet, CellRef { row, col }, Some(cell)));
    }
    ops.push(change(sheet, tables, rewrite));
    Ok(ops)
}

/// Shows or hides the total row. The first time the first column gets a
/// label and the last one a sum, or a count where it has no numbers.
pub fn show_totals(
    wb: &Workbook,
    sheet: usize,
    id: u32,
    show: bool,
    label: &str,
    rewrite: RewriteFn,
) -> Result<Vec<SheetOp>, Refusal> {
    let (s, i) = wb.found(sheet, id)?;
    let mut tables = s.tables.clone();
    let mut ops = Vec::new();
    if tables[i].totals == show {
        return Ok(ops);
    }
    if !show {
        let t = &mut tables[i];
        for col in t.range.left..=t.range.right {
            let row = t.range.bottom;
            ops.push(set(sheet, CellRef { row, col }, None));
        }
        t.totals = false;
        t.range.bottom -= 1;
        ops.push(change(sheet, tables, rewrite));
        return Ok(ops);
    }
    let row = tables[i].range.bottom + 1;
    let line = CellRange {
        top: row,
        bottom: row,
        ..tables[i].range
    };
    if !line.is_valid() {
        return Err(NO_ROOM);
    }
    let mut cols = line.left..=line.right;
    let free = |r: &CellRange| !r.intersects(&line);
    if !cols.all(|col| blank_at(s, CellRef { row, col }))
        || !s.merges.iter().all(free)
        || !s.tables.iter().all(|t| free(&t.range))
        || !s.pivots.iter().all(|p| free(&p.range))
    {
        ops.push(SheetOp::insert(sheet, Axis::Rows, row, 1).rewriting(rewrite));
        shift_table_rows(&mut tables, row);
    }
    let t = &mut tables[i];
    let data = t.data();
    t.range.bottom = row;
    t.totals = true;
    if t.columns.iter().all(|c| c.total == Total::None) {
        // The last column with amounts; a sum of dates says nothing.
        let amount = |c: &Cell| {
            let style = wb.styles.get(c.style.0 as usize);
            matches!(c.value, CellValue::Number(_))
                && !style.is_some_and(|s| is_date(&s.number_format))
        };
        let sum = (data.left..=data.right).rev().find(|&col| {
            let mut rows = data.top..=data.bottom;
            rows.any(|row| s.cells.get(&CellRef { row, col }).is_some_and(amount))
        });
        if t.columns.len() > 1 {
            t.columns[0].total = Total::Label(label.to_owned());
        }
        let last = t.columns.len().saturating_sub(1);
        let col = sum.map_or(last, |col| (col - data.left) as usize);
        // Numbers only in the first column of several: it keeps the label.
        let (col, total) = match sum {
            Some(_) if col > 0 || last == 0 => (col, Total::Sum),
            _ => (last, Total::Count),
        };
        if let Some(c) = t.columns.get_mut(col) {
            c.total = total;
        }
    }
    let t = &tables[i];
    let cells = t.columns.iter().enumerate().filter_map(|(i, c)| {
        let col = t.range.left + i as u32;
        let cell = total_cell(s, t, c, col)?;
        Some(set(sheet, CellRef { row, col }, Some(cell)))
    });
    ops.extend(cells);
    // The formulas in the cells need the table, but not to be entered.
    ops.push(change(sheet, tables, rewrite));
    Ok(ops)
}

/// Whether a number format shows dates or times.
fn is_date(code: &str) -> bool {
    let (mut quoted, mut bracket) = (false, false);
    let mut chars = code.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '\\' | '_' | '*' => {
                chars.next();
            }
            '[' => bracket = true,
            ']' => bracket = false,
            'y' | 'Y' | 'm' | 'M' | 'd' | 'D' | 'h' | 'H' | 's' | 'S' if !bracket => return true,
            _ => {}
        }
    }
    false
}

fn total_cell(s: &Sheet, t: &Table, c: &TableColumn, col: u32) -> Option<Cell> {
    let style = match c.total {
        Total::Count | Total::CountNumbers => StyleId::default(),
        _ => s.style_at(CellRef {
            row: t.data().bottom,
            col,
        }),
    };
    match &c.total {
        Total::None => None,
        Total::Label(text) => Some(text_cell(text, StyleId::default())),
        total => Some(formula_cell(total.formula(&t.name, &c.name)?, style)),
    }
}

/// Changes what the total row shows for the column at sheet column `col`.
pub fn set_total(
    wb: &Workbook,
    sheet: usize,
    id: u32,
    col: u32,
    total: Total,
    rewrite: RewriteFn,
) -> Result<Vec<SheetOp>, Refusal> {
    let (s, i) = wb.found(sheet, id)?;
    let mut tables = s.tables.clone();
    let t = &mut tables[i];
    let left = t.range.left;
    let column = col.checked_sub(left).map(|c| c as usize);
    let column = column.filter(|c| *c < t.columns.len()).ok_or(NO_TABLE)?;
    t.columns[column].total = total;
    let t = &tables[i];
    let mut ops = Vec::new();
    if let Some(row) = t.total_row() {
        let cell = total_cell(s, t, &t.columns[column], col);
        ops.push(set(sheet, CellRef { row, col }, cell));
    }
    ops.push(change(sheet, tables, rewrite));
    Ok(ops)
}

/// Gives a table another range with the same header row, as dragging its
/// corner does. A total row moves to the new end.
pub fn resize_table(
    wb: &Workbook,
    sheet: usize,
    id: u32,
    range: CellRange,
    rewrite: RewriteFn,
) -> Result<Vec<SheetOp>, Refusal> {
    let (s, i) = wb.found(sheet, id)?;
    let mut tables = s.tables.clone();
    let old = tables[i].clone();
    if old.totals {
        return Err("Turn off the total row to give the table another size.");
    }
    if range.top != old.range.top {
        return Err("The header row of the table must stay in its row.");
    }
    if !range.intersects(&old.range) {
        return Err("The new range must overlap the table.");
    }
    if !range.is_valid() || range.bottom < range.top + u32::from(old.header) {
        return Err("The table needs at least one row of data.");
    }
    let others = s.tables.iter().filter(|t| t.id != id).map(|t| &t.range);
    let mut others = others.chain(s.pivots.iter().map(|p| &p.range));
    if others.any(|r| r.intersects(&range)) {
        return Err("A table cannot overlap another table.");
    }
    if s.merges.iter().any(|m| m.intersects(&range)) {
        return Err("A table cannot have merged cells.");
    }
    let t = &mut tables[i];
    t.range = range;
    t.columns.retain({
        let mut col = old.range.left;
        move |_| {
            col += 1;
            (range.left..=range.right).contains(&(col - 1))
        }
    });
    if let Some(mut f) = t.filter.take() {
        let columns = std::mem::take(&mut f.columns).into_iter();
        let place = |(c, k)| {
            let col = old.range.left + c;
            let inside = (range.left..=range.right).contains(&col);
            inside.then(|| (col - range.left, k))
        };
        f.columns = columns.filter_map(place).collect();
        t.filter = Some(f);
    }
    fit_filter(t);
    let mut ops = Vec::new();
    for col in range.left..=range.right {
        if (old.range.left..=old.range.right).contains(&col) {
            continue;
        }
        let at = CellRef {
            row: range.top,
            col,
        };
        let cell = s.cells.get(&at).filter(|_| t.header);
        let i = (col - range.left) as usize;
        t.add_column(i, &header_text(cell));
        if t.header {
            let new = text_cell(&t.columns[i].name, s.style_at(at));
            ops.push(set(sheet, at, Some(new)));
        }
    }
    let t = &tables[i];
    let last = old.data().bottom;
    for row in last + 1..=t.data().bottom {
        for (i, c) in t.columns.iter().enumerate() {
            let col = t.range.left + i as u32;
            let at = CellRef { row, col };
            if c.formula.is_some() && blank_at(s, at) {
                let text = column_formula(s, t, i, last, row, rewrite);
                let style = s.style_at(CellRef { row: last, col });
                ops.push(set(sheet, at, text.map(|f| formula_cell(f, style))));
            }
        }
    }
    ops.push(change(sheet, tables, rewrite));
    Ok(ops)
}

/// Adds a row at the end of the data, as Tab in the last cell does. The new
/// row is the one after the last before.
pub fn add_table_row(
    wb: &Workbook,
    sheet: usize,
    id: u32,
    rewrite: RewriteFn,
) -> Result<Vec<SheetOp>, Refusal> {
    let (s, i) = wb.found(sheet, id)?;
    let t = &s.tables[i];
    let last = t.data().bottom;
    let row = last + 1;
    let line = CellRange {
        top: row,
        bottom: row,
        ..t.range
    };
    let free = !t.totals
        && line.is_valid()
        && (line.left..=line.right).all(|col| blank_at(s, CellRef { row, col }))
        && s.merges.iter().all(|m| !m.intersects(&line))
        && s.pivots.iter().all(|p| !p.range.intersects(&line))
        && s.tables.iter().all(|t| !t.range.intersects(&line));
    if !free && row >= MAX_ROWS {
        return Err(NO_ROOM);
    }
    let mut ops = Vec::new();
    let mut tables = s.tables.clone();
    if !free {
        ops.push(SheetOp::insert(sheet, Axis::Rows, row, 1).rewriting(rewrite));
        shift_table_rows(&mut tables, row);
    }
    if !t.totals {
        let t = &mut tables[i];
        t.range.bottom += 1;
        fit_filter(t);
        ops.push(change(sheet, tables, rewrite));
    }
    let cells = row_like(s, t, last, row, t.range.right, &BTreeMap::new(), rewrite);
    ops.extend(cells.into_iter().map(|(at, c)| set(sheet, at, Some(c))));
    Ok(ops)
}

/// Turns a table into plain cells that look the same. `to_cells` rewrites a
/// formula in a cell so that it names cells in place of the table's parts;
/// `None` leaves it.
pub fn table_to_range(
    wb: &Workbook,
    sheet: usize,
    id: u32,
    rewrite: RewriteFn,
    to_cells: &dyn Fn(&str, usize, CellRef) -> Option<String>,
) -> Result<Vec<SheetOp>, Refusal> {
    let (s, i) = wb.found(sheet, id)?;
    let t = &s.tables[i];
    let mut formulas = Vec::new();
    for (i, other) in wb.sheets.iter().enumerate() {
        for (at, c) in &other.cells {
            let text = c.formula.as_ref().and_then(|f| to_cells(f, i, *at));
            formulas.extend(text.map(|text| FormulaText {
                sheet: i,
                at: *at,
                text,
            }));
        }
    }
    // Before the formulas change, as this sets whole cells.
    let mut ops = keep_look(wb, sheet, t);
    let mut names = wb.names.clone();
    let first = CellRef { row: 0, col: 0 };
    for n in &mut names {
        if let Some(text) = to_cells(&n.formula, n.sheet.unwrap_or(0), first) {
            n.formula = text;
        }
    }
    if names != wb.names {
        ops.push(SheetOp::SetNames(names));
    }
    ops.push(SheetOp::ChangeTables {
        sheet,
        tables: s.tables.clone(),
        formulas: Formulas::Set(formulas),
    });
    if t.filter.as_ref().is_some_and(|f| !f.columns.is_empty()) {
        let mut rows = s.hidden_rows.clone();
        rows.set(t.range.top, t.range.bottom, None);
        let part = SheetPart::HiddenRows(rows);
        ops.push(SheetOp::SetPart { sheet, part });
    }
    let mut left = s.tables.clone();
    left.remove(i);
    ops.push(change(sheet, left, rewrite));
    Ok(ops)
}

/// Above this a table's blank cells do not get its colours.
const MAX_BLANKS: u64 = 1_000_000;

/// Gives the cells the look that the table's style lends them.
fn keep_look(wb: &Workbook, sheet: usize, t: &Table) -> Vec<SheetOp> {
    let style = t.style.as_deref();
    let Some(looks) = style.and_then(|s| TableLooks::new(s, &wb.theme)) else {
        return Vec::new();
    };
    let s = &wb.sheets[sheet];
    let mut new: Vec<Style> = Vec::new();
    // There are few pairs, however long the table is.
    let mut known: Vec<(StyleId, TableLook, StyleId)> = Vec::new();
    let mut cells = Vec::new();
    let mut paint = |at: CellRef| {
        let old = s.cells.get(&at);
        let base = old.map_or_else(|| s.style_at(at), |c| c.style);
        let look = looks.table(t, at);
        let found = known.iter().find(|(b, l, _)| *b == base && *l == look);
        let id = found.map(|f| f.2).unwrap_or_else(|| {
            let old = wb.styles.get(base.0 as usize).cloned().unwrap_or_default();
            let style = with_look(old, &look);
            let mut all = wb.styles.iter().chain(&new);
            let id = all.position(|s| *s == style).unwrap_or_else(|| {
                new.push(style);
                wb.styles.len() + new.len() - 1
            });
            let id = StyleId(id as u32);
            known.push((base, look, id));
            id
        });
        if id != base {
            let mut cell = old.cloned().unwrap_or_default();
            cell.style = id;
            cells.push(set(sheet, at, Some(cell)));
        }
    };
    let r = t.range;
    let (rows, cols) = (r.top..=r.bottom, r.left..=r.right);
    if u64::from(r.bottom - r.top + 1) * u64::from(r.right - r.left + 1) <= MAX_BLANKS {
        for row in rows {
            cols.clone().for_each(|col| paint(CellRef { row, col }));
        }
    } else {
        s.cells
            .keys()
            .filter(|at| r.contains(**at))
            .for_each(|at| paint(*at));
    }
    let mut ops: Vec<SheetOp> = new.into_iter().map(SheetOp::AddStyle).collect();
    ops.extend(cells);
    ops
}

/// What the cell itself says counts more than what the table says.
fn with_look(mut style: Style, look: &TableLook) -> Style {
    style.bold |= look.bold;
    style.font_color = style.font_color.or(look.font);
    style.fill_color = style.fill_color.or(look.fill);
    let (own, table) = (&mut style.borders, &look.borders);
    own.left = own.left.or(table.left);
    own.right = own.right.or(table.right);
    own.top = own.top.or(table.top);
    own.bottom = own.bottom.or(table.bottom);
    style
}

/// A name like `base` that no table of the workbook has, for a copied sheet.
pub fn free_table_name(wb: &Workbook, base: &str) -> String {
    free_name(base, |n| wb.table_name_problem(n, None).is_some())
}
