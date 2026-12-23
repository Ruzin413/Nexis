//! Tables in the book: how formulas see them, and what they do on their own
//! when cells in or beside them are filled in.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use ed_formula::{
    CellAddr, Expr, TableColumns, TableInfo, TableRef, TableRows, bind_tables, hide_own_table,
    parse, shift_table_columns, table_to_cells,
};
use ed_model::history::Transaction;
use ed_model::sheet::{
    Cell, CellRange, CellRef, CellValue, Pivot, Style, StyleId, Table, TableLook, TableLooks,
    Theme, Total, Workbook,
};
use ed_model::sheet_ops::{
    SheetOp, TableEdit, add_table_row, change_table, create_table, edit_cells, rename_table,
    resize_table, set_total, show_header, show_totals, table_to_range,
};

use crate::book::{Book, BookError, Tracked, rewrite_formula};
use crate::entry::{Entry, EntryError};
use crate::filter::FilterOf;
use crate::nav::Rect;

/// The tables of a workbook as formulas see them.
#[derive(Default)]
pub(crate) struct TableIndex {
    /// By sheet, with the ids of the tables.
    sheets: Vec<Vec<(u32, TableInfo)>>,
    /// Sheet and place there by name in lower case.
    names: HashMap<String, (usize, usize)>,
}

/// How one table was and is; `None` where there is none.
pub(crate) type Changed = (Option<TableInfo>, Option<TableInfo>);

impl TableIndex {
    pub fn new(wb: &Workbook) -> Self {
        let mut index = TableIndex::default();
        if wb.sheets.iter().all(|s| s.tables.is_empty()) {
            return index;
        }
        for (i, s) in wb.sheets.iter().enumerate() {
            let list: Vec<_> = s.tables.iter().map(|t| (t.id, info(i, t))).collect();
            for (n, (_, t)) in list.iter().enumerate() {
                index.names.insert(t.name.to_lowercase(), (i, n));
            }
            index.sheets.push(list);
        }
        index
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    pub fn named(&self, name: &str) -> Option<&TableInfo> {
        if self.names.is_empty() {
            return None;
        }
        let (sheet, i) = *self.names.get(&name.to_lowercase())?;
        Some(&self.sheets[sheet][i].1)
    }

    pub fn at(&self, cell: CellAddr) -> Option<&TableInfo> {
        let list = self.sheets.get(cell.sheet as usize)?;
        let holds = |t: &TableInfo| {
            (t.area.first_row..=t.area.last_row).contains(&cell.row)
                && (t.area.first_col..=t.area.last_col).contains(&cell.col)
        };
        list.iter().map(|(_, t)| t).find(|t| holds(t))
    }

    /// The tables that are not as they were in `old`.
    pub fn changes(&self, old: &TableIndex) -> Vec<Changed> {
        let mut out = Vec::new();
        for i in 0..self.sheets.len().max(old.sheets.len()) {
            let of = |index: &TableIndex| index.sheets.get(i).cloned().unwrap_or_default();
            let mut before: HashMap<u32, TableInfo> = of(old).into_iter().collect();
            for (id, now) in of(self) {
                let was = before.remove(&id);
                if was.as_ref() != Some(&now) {
                    out.push((was, Some(now)));
                }
            }
            out.extend(before.into_values().map(|was| (Some(was), None)));
        }
        out
    }
}

fn info(sheet: usize, t: &Table) -> TableInfo {
    TableInfo {
        name: t.name.clone(),
        area: ed_formula::Area {
            sheet: sheet as u32,
            first_row: t.range.top,
            first_col: t.range.left,
            last_row: t.range.bottom,
            last_col: t.range.right,
        },
        header: t.header,
        totals: t.totals,
        columns: t.columns.iter().map(|c| c.name.clone()).collect(),
    }
}

/// Styles made ready for painting, by name.
type Made = HashMap<String, Option<Arc<TableLooks>>>;

/// The styles in use, made ready once, and a table shown on trial.
#[derive(Default)]
pub(crate) struct Looks {
    made: RefCell<(Theme, Made)>,
    trial: Option<(usize, Table)>,
    pivot: Option<(usize, Pivot)>,
}

impl Looks {
    fn of(&self, style: &Option<String>, theme: &Theme) -> Option<Arc<TableLooks>> {
        let name = style.as_ref()?;
        let mut made = self.made.borrow_mut();
        if made.0 != *theme {
            *made = (*theme, HashMap::new());
        }
        if let Some(known) = made.1.get(name) {
            return known.clone();
        }
        let new = TableLooks::new(name, theme).map(Arc::new);
        made.1.insert(name.clone(), new.clone());
        new
    }
}

/// Writes what a user put into cells. Tables whose header is among them
/// rename their columns. Returns what tables do on their own then.
pub(crate) fn put_cells(
    tx: &mut Transaction<'_, Tracked>,
    sheet: usize,
    cells: Vec<(CellRef, Option<Cell>)>,
) -> Result<Vec<SheetOp>, BookError> {
    let s = tx.doc().wb.sheets.get(sheet);
    if let Some(s) = s.filter(|s| !s.pivots.is_empty()) {
        let inside = |at: &CellRef| s.pivots.iter().any(|p| p.full_range().contains(*at));
        if cells.iter().any(|(at, _)| inside(at)) {
            return Err(BookError::Refused(
                "This cell shows a result of a pivot table. Change the data it is made from, then refresh it",
            ));
        }
    }
    let TableEdit { typed, auto } = edit_cells(&tx.doc().wb, sheet, cells, rewrite_formula);
    for op in &typed {
        tx.apply(op)?;
    }
    Ok(auto)
}

impl Book {
    /// The table `at` is in.
    pub fn table_of(&self, sheet: usize, at: CellRef) -> Option<&Table> {
        self.sheet(sheet)?.table_at(at)
    }

    /// Lets the tables do what they do on their own, as an undo step after
    /// the one that caused it.
    pub(crate) fn follow_up(&mut self, auto: Vec<SheetOp>) {
        if !auto.is_empty() {
            // Not being able to grow is no reason to refuse what was typed.
            let _ = self.apply("Extend the table", &auto);
        }
    }

    /// Writes cells as a user does, with other operations in the same step.
    pub(crate) fn put(
        &mut self,
        label: &str,
        sheet: usize,
        cells: Vec<(CellRef, Option<Cell>)>,
        more: Vec<SheetOp>,
    ) -> Result<(), BookError> {
        let auto = self.transact(label, |tx| {
            for op in &more {
                tx.apply(op)?;
            }
            put_cells(tx, sheet, cells)
        })?;
        self.follow_up(auto);
        Ok(())
    }

    /// The formula as the workbook keeps it: with the names of the tables it
    /// uses, which must be there.
    pub(crate) fn bound(
        &self,
        sheet: usize,
        at: CellRef,
        entry: Entry,
    ) -> Result<Entry, EntryError> {
        let Entry::Formula(f) = &entry else {
            return Ok(entry);
        };
        if self.tables().is_empty() && !f.contains('[') {
            return Ok(entry);
        }
        let Ok(mut expr) = parse(f) else {
            return Ok(entry);
        };
        let cell = CellAddr::new(sheet as u32, at.row, at.col);
        match bind_tables(&mut expr, cell, &self.source()) {
            Ok(()) => Ok(Entry::Formula(expr.to_formula())),
            Err(e) => Err(EntryError::Formula {
                message: e.to_string(),
                position: f.len() + 1,
            }),
        }
    }

    /// A formula as people read it in the cell `at`: without the name of the
    /// table it stands in.
    pub(crate) fn unbound(&self, sheet: usize, at: CellRef, formula: &str) -> Option<String> {
        let table = self.table_of(sheet, at).filter(|_| formula.contains('['))?;
        let mut expr = parse(formula).ok()?;
        hide_own_table(&mut expr, &table.name);
        Some(expr.to_formula())
    }

    /// A formula filled so many columns to the side: `Sales[Jan]` goes on
    /// with `Sales[Feb]`.
    pub(crate) fn next_columns<'a>(
        &self,
        sheet: usize,
        at: CellRef,
        formula: &'a str,
        by: i64,
    ) -> Cow<'a, str> {
        if by == 0 || self.tables().is_empty() || !formula.contains('[') {
            return Cow::Borrowed(formula);
        }
        let Ok(mut expr) = parse(formula) else {
            return Cow::Borrowed(formula);
        };
        let cell = CellAddr::new(sheet as u32, at.row, at.col);
        shift_table_columns(&mut expr, by, cell, &self.source());
        Cow::Owned(expr.to_formula())
    }

    /// What clicking `r` puts into a formula typed in the cell `host`: a
    /// part of a table by its name, or else the cells.
    pub fn pointed(&self, sheet: usize, host: CellRef, r: Rect) -> String {
        self.table_part(sheet, host, r).unwrap_or_else(|| r.name())
    }

    fn table_part(&self, sheet: usize, host: CellRef, r: Rect) -> Option<String> {
        let t = self.table_of(sheet, r.top_left())?;
        let all = Rect::from(t.range);
        let data = Rect::from(t.data());
        if r.right > all.right {
            return None;
        }
        let rows = match (r.top, r.bottom) {
            (a, b) if a == b && a == host.row && data.contains(r.top_left()) => TableRows::ThisRow,
            lines if lines == (data.top, data.bottom) => TableRows::Data,
            lines if lines == (all.top, all.bottom) => TableRows::All,
            lines if lines == (all.top, data.bottom) => TableRows::HeadersAndData,
            lines if lines == (data.top, all.bottom) => TableRows::DataAndTotals,
            (a, b) if a == b && t.header_row() == Some(a) => TableRows::Headers,
            (a, b) if a == b && t.total_row() == Some(a) => TableRows::Totals,
            _ => return None,
        };
        let name = |col| t.column_at(col).map(|c| c.name.clone());
        let columns = match (r.left, r.right) == (all.left, all.right) && r.cols() > 1 {
            true => None,
            false => Some(TableColumns {
                first: name(r.left)?,
                last: (r.right > r.left).then(|| name(r.right)).flatten(),
            }),
        };
        let mut expr = match (rows, &columns) {
            (TableRows::Data, None) => Expr::Name(t.name.clone()),
            _ => Expr::Table(Box::new(TableRef {
                table: Some(t.name.clone()),
                rows,
                columns,
            })),
        };
        if self.table_of(sheet, host).is_some_and(|h| h.id == t.id) {
            hide_own_table(&mut expr, &t.name);
        }
        Some(expr.to_formula())
    }

    /// The look that a table or pivot table gives a cell.
    pub fn table_look(&self, sheet: usize, at: CellRef) -> Option<TableLook> {
        let s = self.sheet(sheet)?;
        let trial = self.looks.trial.as_ref().filter(|t| t.0 == sheet);
        if s.tables.is_empty() && s.pivots.is_empty() && trial.is_none() {
            return None;
        }
        let looks = |style| self.looks.of(style, &self.workbook().theme);
        if let Some((_, t)) = trial.filter(|t| t.1.range.contains(at)) {
            return Some(looks(&t.style)?.table(t, at));
        }
        if let Some(t) = s.table_at(at) {
            return Some(looks(&t.style)?.table(t, at));
        }
        let p = s.pivots.iter().find(|p| p.full_range().contains(at))?;
        let trial = self.looks.pivot.as_ref();
        let trial = trial.filter(|t| t.0 == sheet && t.1.id == p.id);
        let p = trial.map_or(p, |t| &t.1);
        Some(looks(&p.style)?.pivot(p, at))
    }

    /// Draws a table, or cells as if they were one, in a look on trial;
    /// `None` ends it. The workbook does not change.
    pub fn try_look(&mut self, trial: Option<(usize, Table)>) {
        self.looks.trial = trial;
    }

    /// The same for a pivot table.
    pub fn try_pivot_look(&mut self, trial: Option<(usize, Pivot)>) {
        self.looks.pivot = trial;
    }

    /// The style a cell is drawn with: its own over that of its table.
    pub fn drawn_style(&self, sheet: usize, at: CellRef) -> Cow<'_, Style> {
        let own = self.cell_style(sheet, at);
        let Some(look) = self.table_look(sheet, at) else {
            return Cow::Borrowed(own);
        };
        let mut style = own.clone();
        style.bold |= look.bold;
        // The colour all cells begin with is not one somebody chose.
        let normal = self.style(StyleId(0)).font_color;
        let chosen = style.font_color.filter(|c| Some(*c) != normal);
        style.font_color = chosen.or(look.font).or(normal);
        style.fill_color = style.fill_color.or(look.fill);
        let (b, l) = (&mut style.borders, look.borders);
        b.left = b.left.or(l.left);
        b.right = b.right.or(l.right);
        b.top = b.top.or(l.top);
        b.bottom = b.bottom.or(l.bottom);
        Cow::Owned(style)
    }

    /// What a new table for a selection covers, and whether its first row
    /// looks like a header.
    pub fn table_guess(&self, sheet: usize, sel: Rect) -> (Rect, bool) {
        let whole = sel.full_rows() || sel.full_cols();
        let (found, header) = self.table_at(sheet, sel);
        if sel.is_cell() || whole {
            return (found, header || self.first_row_names(sheet, found));
        }
        (sel, self.first_row_names(sheet, sel))
    }

    /// Whether the first row could be the names of columns: a different text
    /// in every cell, and something below them.
    pub(crate) fn first_row_names(&self, sheet: usize, r: Rect) -> bool {
        let mut seen = std::collections::HashSet::new();
        let below = Rect {
            top: r.top + 1,
            ..r
        };
        r.rows() > 1
            && !self.is_blank(sheet, below)
            && (r.left..=r.right).all(|col| {
                let at = CellRef { row: r.top, col };
                match &*self.value_at(sheet, at) {
                    CellValue::Text(t) => !t.trim().is_empty() && seen.insert(t.to_lowercase()),
                    _ => false,
                }
            })
    }

    /// Makes a table and returns its cells. Without a header in the first
    /// row, one is put above it.
    pub fn create_table(
        &mut self,
        sheet: usize,
        r: Rect,
        header: bool,
        style: Option<&str>,
    ) -> Result<Rect, BookError> {
        let mut ops = create_table(self.workbook(), sheet, r.into(), header, rewrite_formula)
            .map_err(BookError::Refused)?;
        if let (Some(style), Some(SheetOp::ChangeTables { tables, .. })) = (style, ops.last_mut())
            && let Some(t) = tables.last_mut()
        {
            t.style = Some(style.to_owned());
        }
        self.apply("Create a table", &ops)?;
        let tables = self.sheet(sheet).map(|s| s.tables.as_slice());
        let made = tables.and_then(|t| t.last());
        Ok(made.map_or(r, |t| t.range.into()))
    }

    /// Changes how a table looks, or its filter.
    pub fn change_table(
        &mut self,
        sheet: usize,
        id: u32,
        label: &str,
        f: impl FnOnce(&mut Table),
    ) -> Result<(), BookError> {
        let op = change_table(self.workbook(), sheet, id, rewrite_formula, f)
            .map_err(BookError::Refused)?;
        Ok(self.apply(label, &[op])?)
    }

    pub fn rename_table(&mut self, sheet: usize, id: u32, name: &str) -> Result<(), BookError> {
        let op = rename_table(self.workbook(), sheet, id, name, rewrite_formula)
            .map_err(BookError::Refused)?;
        Ok(self.apply("Rename the table", &[op])?)
    }

    pub fn show_totals(&mut self, sheet: usize, id: u32, show: bool) -> Result<(), BookError> {
        let ops = show_totals(self.workbook(), sheet, id, show, "Total", rewrite_formula)
            .map_err(BookError::Refused)?;
        Ok(self.apply("Total row", &ops)?)
    }

    /// Shows or hides the header row. Its names stay.
    pub fn show_header(&mut self, sheet: usize, id: u32, show: bool) -> Result<(), BookError> {
        if !show {
            // Without the header there are no filter buttons.
            let open = self.filter_of(sheet, FilterOf::Table(id));
            if open.is_some_and(|f| !f.columns.is_empty()) {
                return Err(BookError::Refused(
                    "Show all rows of the table before you hide its header",
                ));
            }
        }
        let ops = show_header(self.workbook(), sheet, id, show, rewrite_formula)
            .map_err(BookError::Refused)?;
        Ok(self.apply("Header row", &ops)?)
    }

    /// Changes what the total row shows for the column at sheet column `col`.
    pub fn set_total(
        &mut self,
        sheet: usize,
        id: u32,
        col: u32,
        total: Total,
    ) -> Result<(), BookError> {
        let ops = set_total(self.workbook(), sheet, id, col, total, rewrite_formula)
            .map_err(BookError::Refused)?;
        Ok(self.apply("Total row", &ops)?)
    }

    /// Lets a table end at another cell. A total row moves to the last row
    /// of `r`.
    pub fn resize_table(&mut self, sheet: usize, id: u32, r: Rect) -> Result<(), BookError> {
        let mut tables = self.sheet(sheet).into_iter().flat_map(|s| &s.tables);
        let Some(t) = tables.find(|t| t.id == id) else {
            return Ok(());
        };
        let (totals, header) = (t.totals, t.header);
        let mut range = CellRange::from(r);
        if totals {
            if r.rows() < 2 + u32::from(header) {
                return Err(BookError::Refused(
                    "The table needs at least one row of data.",
                ));
            }
            range.bottom -= 1;
        }
        let refused = BookError::Refused;
        self.transact("Resize the table", |tx| {
            if totals {
                let wb = &tx.doc().wb;
                let ops = show_totals(wb, sheet, id, false, "Total", rewrite_formula);
                ops.map_err(refused)?
                    .iter()
                    .try_for_each(|op| tx.apply(op))?;
            }
            let ops = resize_table(&tx.doc().wb, sheet, id, range, rewrite_formula);
            ops.map_err(refused)?
                .iter()
                .try_for_each(|op| tx.apply(op))?;
            if totals {
                let wb = &tx.doc().wb;
                let ops = show_totals(wb, sheet, id, true, "Total", rewrite_formula);
                ops.map_err(refused)?
                    .iter()
                    .try_for_each(|op| tx.apply(op))?;
            }
            Ok(())
        })
    }

    /// Adds a row at the end of the data.
    pub fn add_table_row(&mut self, sheet: usize, id: u32) -> Result<(), BookError> {
        let ops = add_table_row(self.workbook(), sheet, id, rewrite_formula)
            .map_err(BookError::Refused)?;
        Ok(self.apply("Add a row", &ops)?)
    }

    /// Makes plain cells of a table, which look the same.
    pub fn table_to_range(&mut self, sheet: usize, id: u32) -> Result<(), BookError> {
        let found = self
            .sheet(sheet)
            .and_then(|s| Some((s, s.tables.iter().find(|t| t.id == id)?)));
        let Some((s, table)) = found else {
            return Ok(());
        };
        let (info, name) = (info(sheet, table), s.name.clone());
        let to_cells = |formula: &str, host: usize, at: CellRef| {
            if !formula.contains('[') && !contains_name(formula, &info.name) {
                return None;
            }
            let mut expr = parse(formula).ok()?;
            let before = expr.clone();
            let cell = CellAddr::new(host as u32, at.row, at.col);
            table_to_cells(&mut expr, &info, &name, cell);
            (expr != before).then(|| expr.to_formula())
        };
        let ops = table_to_range(self.workbook(), sheet, id, rewrite_formula, &to_cells)
            .map_err(BookError::Refused)?;
        Ok(self.apply("Turn the table into cells", &ops)?)
    }
}

/// A quick look whether a formula may use a name.
fn contains_name(formula: &str, name: &str) -> bool {
    formula.to_lowercase().contains(&name.to_lowercase())
}
