//! A workbook with undo history and formulas kept up to date.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ed_formula::date::ymd_from_serial;
use ed_formula::{
    Area, CellAddr, CellSource, CellStore, DateTime, DependencyGraph, ErrorKind, Expr,
    RecalcOptions, RecalcReport, StructuralChange, TableInfo, Value, apply_structural_change,
    delete_sheet, delete_table, delete_table_columns, is_array_formula_with_names, parse,
    rename_sheet, rename_table, rename_table_column, shift_relative,
};
use ed_model::history::{Document, History, Transaction};
use ed_model::sheet::{
    BookDesign, Border, Borders, Cell, CellRange, CellRef, CellValue, DEFAULT_FONT_NAME,
    DEFAULT_FONT_SIZE, HAlign, PartKind, Permission, Sheet, SheetPart, Spill, Style, StyleId,
    VAlign, Workbook, cut_ranges, origin,
};
use ed_model::sheet_ops::{
    Axis, Formulas, MAX_COLS, MAX_ROWS, SheetError, SheetOp, SheetTarget, SheetValue,
    StructureChange, TableChange, delete_rows, inserted_rows,
};
use ed_model::suggest::{Inspect, Proposed};

use crate::changed::Changed as Touched;
use crate::charts::ChartCache;
use crate::clip::shift_formula;
use crate::entry::{Entry, EntryError, edit_text, parse_entry};
use crate::format::{is_general, show};
use crate::nav::{Rect, has_content};
use crate::protect::{self, Opened};
use crate::rules::{RuleCache, move_formulas};
use crate::sparks::SparkCache;
use crate::table::{Looks, TableIndex, put_cells};
use crate::table_criteria::{left_out, list_in};
use crate::trace_names::Stale;

#[derive(Clone, Debug, PartialEq)]
pub enum BookError {
    Entry(EntryError),
    Sheet(SheetError),
    /// Why an edit is refused, in words for the user.
    Refused(&'static str),
}

impl fmt::Display for BookError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BookError::Entry(e) => e.fmt(f),
            BookError::Sheet(e) => e.fmt(f),
            BookError::Refused(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for BookError {}

impl From<EntryError> for BookError {
    fn from(e: EntryError) -> Self {
        BookError::Entry(e)
    }
}

impl From<SheetError> for BookError {
    fn from(e: SheetError) -> Self {
        BookError::Sheet(e)
    }
}

/// Why suggested operations could not be accepted. Nothing was changed.
#[derive(Clone, Debug, PartialEq)]
pub enum AcceptError {
    /// Content changed since the suggestion was made.
    Conflict(Box<Changed>),
    Failed(SheetError),
}

/// Content that is not what a suggestion was based on.
#[derive(Clone, Debug, PartialEq)]
pub struct Changed {
    pub target: SheetTarget,
    pub expected: SheetValue,
    pub found: SheetValue,
}

impl fmt::Display for AcceptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AcceptError::Conflict(_) => f.write_str("the cells changed since the suggestion"),
            AcceptError::Failed(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for AcceptError {}

impl From<SheetError> for AcceptError {
    fn from(e: SheetError) -> Self {
        AcceptError::Failed(e)
    }
}

/// What an applied operation touched, so formulas can follow.
#[derive(Clone, Copy, Debug)]
enum Touch {
    Cell(usize, CellRef),
    Band {
        sheet: usize,
        axis: Axis,
        at: u32,
    },
    /// Rows changed places.
    Order(usize, CellRange),
    /// Rows were hidden or shown, which SUBTOTAL looks at.
    HiddenRows,
    Merges,
    /// Conditional formatting.
    Rules,
    /// Defined names, which any formula may use.
    Names,
    /// Tables, with formulas that were rewritten or not.
    Tables {
        rewritten: bool,
    },
    Sheets,
    /// Sparklines, or columns that were hidden or shown: only what is drawn
    /// from cells changes.
    Drawn,
    Other,
}

/// The workbook as the history sees it: every applied operation is logged.
pub struct Tracked {
    pub(crate) wb: Workbook,
    log: Vec<Touch>,
    names: Names,
    tables: TableIndex,
    /// Every sheet added, removed or moved, in the order applied.
    sheet_moves: Vec<SheetMove>,
    /// What undo or redo changes, while it does.
    changed: Option<Touched>,
    /// The protection is heeded: off while something is undone.
    guard: Arc<AtomicBool>,
    opened: Opened,
    /// What was done, for a second book that follows this one.
    ops: Option<Vec<SheetOp>>,
}

/// A sheet added, removed or moved: what a file needs to follow to know
/// which of its sheets each model sheet came from. See
/// [`Book::sheet_moves`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetMove {
    Added(usize),
    Removed(usize),
    Moved { from: usize, to: usize },
}

impl SheetMove {
    /// The same change as a sheet operation, without the sheet's content,
    /// for code that follows operations (such as `ed_xlsx::SheetOrigins`).
    pub fn as_op(self) -> SheetOp {
        match self {
            SheetMove::Added(index) => SheetOp::AddSheet {
                index,
                sheet: Box::default(),
                formulas: Vec::new(),
            },
            SheetMove::Removed(index) => SheetOp::remove_sheet(index),
            SheetMove::Moved { from, to } => SheetOp::MoveSheet { from, to },
        }
    }
}

impl Document for Tracked {
    type Op = SheetOp;
    type Error = SheetError;

    fn apply(&mut self, op: &SheetOp) -> Result<SheetOp, SheetError> {
        if self.guard.load(Ordering::Relaxed) {
            protect::check(&self.wb, &self.opened, op)?;
        }
        let inverse = self.wb.apply(op)?;
        self.note(op);
        if let Some(changed) = &mut self.changed {
            changed.note(op);
        }
        if let Some(ops) = &mut self.ops {
            ops.push(op.clone());
        }
        Ok(inverse)
    }
}

impl Tracked {
    /// What decides how a formula is linked: sheets and names, no values.
    fn source(&self) -> Store<'_, &Workbook> {
        Store {
            wb: &self.wb,
            names: &self.names,
            tables: &self.tables,
            cols_used: &[],
            merge_reach: &[],
            arrays: Vec::new(),
        }
    }

    /// Marks a new formula that gives an array, as typing it does.
    fn as_typed<'a>(&self, op: &'a SheetOp) -> Cow<'a, SheetOp> {
        if let SheetOp::SetCell {
            sheet,
            at,
            cell: Some(cell),
        } = op
            && let Some(f) = &cell.formula
            && cell.spill.is_none()
        {
            let old = self.wb.sheets.get(*sheet).and_then(|s| s.cells.get(at));
            let same = old.is_some_and(|c| c.formula.as_ref() == Some(f));
            if !same && self.gives_array(*sheet, *at, f) {
                return Cow::Owned(SheetOp::SetCell {
                    sheet: *sheet,
                    at: *at,
                    cell: Some(Cell {
                        spill: Some(one_cell()),
                        ..cell.clone()
                    }),
                });
            }
        }
        Cow::Borrowed(op)
    }

    /// Whether Excel would let a formula typed into the cell fill others.
    fn gives_array(&self, sheet: usize, at: CellRef, formula: &str) -> bool {
        let cell = CellAddr::new(sheet as u32, at.row, at.col);
        parse(formula).is_ok_and(|e| is_array_formula_with_names(&e, cell, &self.source()))
    }

    /// Logs what an applied operation touched.
    fn note(&mut self, op: &SheetOp) {
        match *op {
            SheetOp::AddSheet { index, .. } => self.sheet_moves.push(SheetMove::Added(index)),
            SheetOp::RemoveSheet { index, .. } => self.sheet_moves.push(SheetMove::Removed(index)),
            SheetOp::MoveSheet { from, to } => self.sheet_moves.push(SheetMove::Moved { from, to }),
            _ => {}
        }
        self.log.push(match *op {
            SheetOp::Batch(ref ops) => return ops.iter().for_each(|op| self.note(op)),
            SheetOp::SetNames(_) => Touch::Names,
            SheetOp::SetCell { sheet, at, .. } => Touch::Cell(sheet, at),
            SheetOp::Reorder { sheet, range, .. } => Touch::Order(sheet, range),
            SheetOp::ChangeTables { ref formulas, .. } => Touch::Tables {
                rewritten: !matches!(formulas, Formulas::Set(texts) if texts.is_empty()),
            },
            SheetOp::SetPart { ref part, .. } => match part.kind() {
                PartKind::HiddenRows => Touch::HiddenRows,
                PartKind::Merges => Touch::Merges,
                PartKind::Rules => Touch::Rules,
                PartKind::Tables => Touch::Tables { rewritten: false },
                PartKind::Sparks | PartKind::HiddenCols => Touch::Drawn,
                _ => Touch::Other,
            },
            SheetOp::Insert {
                sheet, axis, at, ..
            } => Touch::Band { sheet, axis, at },
            SheetOp::Delete {
                sheet, axis, at, ..
            } => Touch::Band { sheet, axis, at },
            SheetOp::AddSheet { .. }
            | SheetOp::RemoveSheet { .. }
            | SheetOp::RenameSheet { .. }
            | SheetOp::MoveSheet { .. } => Touch::Sheets,
            // A style is not a value: no formula sees it.
            SheetOp::SetStyle { .. }
            | SheetOp::AddStyle(_)
            | SheetOp::RemoveLastStyle
            | SheetOp::SetColWidth { .. }
            | SheetOp::SetBandStyle { .. }
            | SheetOp::SetDesign(_)
            | SheetOp::SetBookProtection(_) => Touch::Other,
        });
    }
}

/// Rewrites formula text after a structural change, for
/// [`SheetOp::rewriting`]. Formulas that do not parse are left alone.
pub fn rewrite_formula(formula: &str, host: &str, change: &StructureChange<'_>) -> Option<String> {
    if let StructureChange::Tables(changes) = change
        && !TableChange::any_in(changes, formula)
    {
        return None;
    }
    let mut expr = parse(formula).ok()?;
    let before = expr.clone();
    let structural = |axis: Axis, at: u32, count: u32, insert: bool| match (axis, insert) {
        (Axis::Rows, true) => StructuralChange::InsertRows { at, count },
        (Axis::Rows, false) => StructuralChange::DeleteRows { at, count },
        (Axis::Cols, true) => StructuralChange::InsertColumns { at, count },
        (Axis::Cols, false) => StructuralChange::DeleteColumns { at, count },
    };
    match *change {
        StructureChange::Inserted {
            sheet,
            axis,
            at,
            count,
        } => apply_structural_change(&mut expr, host, sheet, structural(axis, at, count, true)),
        StructureChange::Deleted {
            sheet,
            axis,
            at,
            count,
        } => apply_structural_change(&mut expr, host, sheet, structural(axis, at, count, false)),
        StructureChange::SheetRenamed { old, new } => rename_sheet(&mut expr, old, new),
        StructureChange::SheetRemoved { name } => delete_sheet(&mut expr, name),
        StructureChange::Tables(changes) => follow_tables(&mut expr, changes),
        StructureChange::Copied { rows, cols } => shift_relative(&mut expr, rows, cols),
    }
    (expr != before).then(|| expr.to_formula())
}

/// Follows tables and columns that were renamed or removed.
fn follow_tables(expr: &mut Expr, changes: &[TableChange]) {
    for change in changes {
        match change {
            TableChange::Renamed { old, new } => rename_table(expr, old, new),
            TableChange::Removed { name } => delete_table(expr, name),
            TableChange::ColumnRenamed { table, old, new } => {
                rename_table_column(expr, table, old, new);
            }
            TableChange::ColumnRemoved { table, name } => {
                delete_table_columns(expr, table, std::slice::from_ref(name));
            }
        }
    }
}

pub(crate) fn sheet_index(wb: &Workbook, name: &str) -> Option<u32> {
    let lower = name.to_lowercase();
    wb.sheets
        .iter()
        .position(|s| s.name.to_lowercase() == lower)
        .map(|i| i as u32)
}

fn to_value(v: &CellValue) -> Value {
    match v {
        CellValue::Empty => Value::Blank,
        CellValue::Number(n) => Value::Number(*n),
        CellValue::Text(t) => Value::Text(t.clone()),
        CellValue::Bool(b) => Value::Bool(*b),
        CellValue::Error(e) => Value::Error(ErrorKind::from_literal(e).unwrap_or(ErrorKind::Value)),
    }
}

pub(crate) fn from_value(v: Value) -> CellValue {
    match v {
        Value::Blank => CellValue::Number(0.0),
        Value::Number(n) => CellValue::Number(n),
        Value::Text(t) => CellValue::Text(t),
        Value::Bool(b) => CellValue::Bool(b),
        Value::Error(e) => CellValue::Error(e.as_str().to_owned()),
    }
}

/// The definitions of the workbook's names, by sheet (`None` for names of
/// the whole workbook) and name in lower case.
type Names = HashMap<(Option<u32>, String), Expr>;

fn parse_names(wb: &Workbook) -> Names {
    let parsed = wb.names.iter().filter_map(|n| {
        let key = (n.sheet.map(|s| s as u32), n.name.to_lowercase());
        Some((key, parse(&n.formula).ok()?))
    });
    parsed.collect()
}

/// Cell values for the formula engine. Results are written straight into
/// the workbook, outside the history: they follow from the formulas.
struct Store<'a, W> {
    wb: W,
    names: &'a Names,
    tables: &'a TableIndex,
    /// See [`Book::cols_used`].
    cols_used: &'a [u32],
    /// See [`Book::merge_reach`].
    merge_reach: &'a [Vec<u32>],
    /// Array formulas that were calculated.
    arrays: Vec<CellAddr>,
}

impl<W: Deref<Target = Workbook>> CellSource for Store<'_, W> {
    fn value(&self, addr: CellAddr) -> Value {
        self.wb
            .sheets
            .get(addr.sheet as usize)
            .and_then(|s| {
                s.cells.get(&CellRef {
                    row: addr.row,
                    col: addr.col,
                })
            })
            .map_or(Value::Blank, |c| to_value(&c.value))
    }

    fn sheet_index(&self, name: &str) -> Option<u32> {
        sheet_index(&self.wb, name)
    }

    fn sheet_count(&self) -> Option<u32> {
        Some(self.wb.sheets.len() as u32)
    }

    fn used_extent(&self, sheet: u32) -> (u32, u32) {
        let sheet = sheet as usize;
        let last = self.wb.sheets.get(sheet).and_then(|s| {
            let (last, _) = s.cells.last_key_value()?;
            Some(last.row + 1)
        });
        let cols = self.cols_used.get(sheet).copied().unwrap_or(0);
        (last.unwrap_or(0), cols)
    }

    fn row_hidden(&self, sheet: u32, row: u32) -> bool {
        let sheet = self.wb.sheets.get(sheet as usize);
        sheet.is_some_and(|s| s.hidden_rows.contains(row))
    }

    fn defined_name(&self, sheet: Option<u32>, name: &str) -> Option<&Expr> {
        self.names.get(&(sheet, name.to_lowercase()))
    }

    fn table(&self, name: &str) -> Option<&TableInfo> {
        self.tables.named(name)
    }

    fn table_at(&self, cell: CellAddr) -> Option<&TableInfo> {
        self.tables.at(cell)
    }

    fn row_filtered(&self, sheet: u32, row: u32) -> bool {
        let i = sheet as usize;
        let sheet = self.wb.sheets.get(i);
        sheet.is_some_and(|s| filtered_out(s, row)) || left_out(self, &self.wb, i, row)
    }

    fn blocks_spill(&self, addr: CellAddr) -> bool {
        let sheet = addr.sheet as usize;
        let at = CellRef {
            row: addr.row,
            col: addr.col,
        };
        let merges = self.wb.sheets.get(sheet).map_or(&[][..], |s| &s.merges);
        let reach = self.merge_reach.get(sheet).map_or(&[][..], |v| v);
        touching(merges, reach, Rect::cell(at)).next().is_some()
    }
}

impl CellStore for Store<'_, &mut Workbook> {
    fn set_value(&mut self, addr: CellAddr, value: Value) {
        let at = CellRef {
            row: addr.row,
            col: addr.col,
        };
        if let Some(c) = self
            .wb
            .sheets
            .get_mut(addr.sheet as usize)
            .and_then(|s| s.cells.get_mut(&at))
        {
            c.value = from_value(value);
            if c.spill.is_some() {
                self.arrays.push(addr);
            }
        }
    }
}

/// The time here, for TODAY and NOW.
pub fn system_now() -> DateTime {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let secs = secs.saturating_add_signed(crate::replies::ahead());
    let days = (secs / 86_400) as i64;
    let rem = (secs % 86_400) as u32;
    let (year, month, day) = ymd_from_serial(days + 25_569, false).unwrap_or((1970, 1, 1));
    DateTime {
        year: year as i32,
        month,
        day,
        hour: rem / 3600,
        minute: rem / 60 % 60,
        second: rem % 60,
    }
}

/// Status bar figures for a selection.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    /// Cells with any content, as Excel's "Count".
    pub count: usize,
    /// Cells holding numbers.
    pub numbers: usize,
    pub sum: f64,
    pub average: Option<f64>,
}

impl Stats {
    fn add(&mut self, value: &CellValue) {
        self.count += 1;
        if let CellValue::Number(n) = value {
            self.numbers += 1;
            self.sum += n;
        }
    }
}

/// Excel's default column width as files have it: 64 pixels.
pub const DEFAULT_COL_WIDTH: f64 = 9.140625;

static DEFAULT_STYLE: Style = Style {
    number_format: String::new(),
    bold: false,
    italic: false,
    font_color: None,
    fill_color: None,
    font_name: None,
    font_size: None,
    underline: false,
    underline_kind: ed_model::sheet::UnderlineKind::Single,
    strike: false,
    script: ed_model::sheet::Script::Normal,
    h_align: HAlign::General,
    indent: 0,
    v_align: VAlign::Bottom,
    wrap: false,
    borders: Borders {
        left: None,
        right: None,
        top: None,
        bottom: None,
        diagonal: None,
    },
    unlocked: false,
    formula_hidden: false,
    turn: ed_model::sheet::Turn::Level,
    shrink: false,
    pattern: None,
    cell_style: None,
    themed: ed_model::sheet::Themed::NONE,
};

/// Most cells formatting creates in a range that is not made of whole rows
/// or columns; in larger ones only existing cells are formatted.
const MAX_FORMAT_CELLS: u64 = 200_000;

/// Which borders to set on a range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderEdges {
    /// Every edge of every cell.
    All,
    /// Around the range.
    Outside,
    Top,
    Bottom,
    Left,
    Right,
}

/// A part of a range and what formatting does to its cells.
type Restyle<'a> = (Rect, &'a dyn Fn(&mut Style));

/// The statistics worked out last, with the version, sheet and ranges.
type KnownStats = (u64, usize, Vec<Rect>, Stats);

/// A workbook in a history, with the formula engine attached. Every change
/// goes through operations, so it can be undone, and formula results are
/// recalculated for the cells it affects.
pub struct Book {
    doc: Tracked,
    history: History<Tracked>,
    graph: DependencyGraph,
    clock: fn() -> DateTime,
    evaluated: Vec<CellAddr>,
    cycles: Vec<CellAddr>,
    /// Counts changes that move cells or sheets, undo and redo included.
    structure: u64,
    /// Per sheet, a column past which every cell is blank. It only grows
    /// until cells move, so an edit does not look at the other cells.
    cols_used: Vec<u32>,
    /// Per sheet, the largest bottom among the merged ranges up to each one:
    /// finds the ranges at a row without going through all of them.
    merge_reach: Vec<Vec<u32>>,
    /// Counts changes of any kind.
    version: u64,
    stats: std::cell::RefCell<Option<KnownStats>>,
    rules: std::cell::RefCell<RuleCache>,
    pub(crate) charts: std::cell::RefCell<ChartCache>,
    pub(crate) spark_cache: std::cell::RefCell<SparkCache>,
    pub(crate) looks: Looks,
    /// What was there before a theme on trial.
    before_trial: Option<Box<BookDesign>>,
    /// What the last undo or redo changed.
    changed: Option<Touched>,
    pub(crate) stale: Stale,
}

impl Default for Book {
    fn default() -> Self {
        Self::new()
    }
}

impl Book {
    /// One empty sheet named Sheet1.
    pub fn new() -> Self {
        Self::from_workbook(Workbook {
            sheets: vec![Sheet {
                name: "Sheet1".to_owned(),
                ..Sheet::default()
            }],
            styles: vec![Style::default()],
            date1904: false,
            ..Workbook::default()
        })
    }

    /// Takes a workbook, for example one read from a file, and calculates
    /// every formula.
    pub fn from_workbook(wb: Workbook) -> Self {
        Self::with_clock(wb, system_now)
    }

    /// Like [`Book::from_workbook`], with the clock TODAY and NOW read.
    pub fn with_clock(wb: Workbook, clock: fn() -> DateTime) -> Self {
        let mut book = Self::as_it_is(wb);
        book.clock = clock;
        book.rebuild_graph();
        book.recalc(None);
        book
    }

    /// The workbook with the values it has, nothing calculated: for a copy
    /// that is only read, such as one that is printed.
    pub fn as_it_is(mut wb: Workbook) -> Self {
        if wb.sheets.is_empty() {
            wb.sheets.push(Sheet {
                name: "Sheet1".to_owned(),
                ..Sheet::default()
            });
        }
        if wb.styles.is_empty() {
            wb.styles.push(Style::default());
        }
        let mut book = Book {
            doc: Tracked {
                log: Vec::new(),
                names: Names::default(),
                tables: TableIndex::new(&wb),
                wb,
                sheet_moves: Vec::new(),
                changed: None,
                guard: Arc::default(),
                opened: Opened::default(),
                ops: None,
            },
            history: History::new(),
            graph: DependencyGraph::new(),
            clock: system_now,
            evaluated: Vec::new(),
            cycles: Vec::new(),
            structure: 0,
            cols_used: Vec::new(),
            merge_reach: Vec::new(),
            version: 0,
            stats: Default::default(),
            rules: Default::default(),
            charts: Default::default(),
            spark_cache: Default::default(),
            looks: Default::default(),
            before_trial: None,
            changed: None,
            stale: Default::default(),
        };
        book.doc.names = parse_names(&book.doc.wb);
        book.measure();
        book.index_merges();
        book.restore_arrays();
        book
    }

    /// The cells that arrays fill have their values only in the cell with the
    /// formula.
    fn restore_arrays(&mut self) {
        for (i, sheet) in self.doc.wb.sheets.iter().enumerate() {
            for (at, cell) in &sheet.cells {
                if let Some(s) = cell.spill.as_deref().filter(|s| !s.values.is_empty()) {
                    let values = s.values.iter().map(to_value).collect();
                    let anchor = CellAddr::new(i as u32, at.row, at.col);
                    self.graph.restore_spill(anchor, s.rows, s.cols, values);
                }
            }
        }
    }

    pub(crate) fn rule_cache(&self) -> &std::cell::RefCell<RuleCache> {
        &self.rules
    }

    /// The cells as the formula engine reads them.
    pub(crate) fn source(&self) -> impl CellSource {
        self.doc.source()
    }

    pub(crate) fn tables(&self) -> &TableIndex {
        &self.doc.tables
    }

    pub(crate) fn name(&self, sheet: Option<u32>, name: &str) -> Option<&Expr> {
        self.doc.names.get(&(sheet, name.to_lowercase()))
    }

    /// Rows and columns past which the sheet is blank.
    pub(crate) fn extent(&self, sheet: usize) -> (u32, u32) {
        let last = self.sheet(sheet).and_then(|s| s.cells.last_key_value());
        let mut rows = last.map_or(0, |(at, _)| at.row + 1);
        let mut cols = self.cols_used.get(sheet).copied().unwrap_or(0);
        for a in self.arrays_in(sheet, Rect::whole_sheet()) {
            rows = rows.max(a.bottom + 1);
            cols = cols.max(a.right + 1);
        }
        (rows, cols)
    }

    /// Puts cells into a sheet to be looked at only: no formula hears of
    /// them. For a book that shows what is proposed.
    pub(crate) fn lay_in(&mut self, sheet: usize, cells: Vec<(CellRef, Cell)>) {
        if let Some(s) = self.doc.wb.sheets.get_mut(sheet) {
            s.cells.extend(cells);
        }
        self.version += 1;
        self.measure();
    }

    pub(crate) fn graph(&self) -> &DependencyGraph {
        &self.graph
    }

    pub fn workbook(&self) -> &Workbook {
        &self.doc.wb
    }

    pub fn sheet_count(&self) -> usize {
        self.doc.wb.sheets.len()
    }

    /// How a sheet is shown, for changes that are no step to undo.
    pub(crate) fn screen_mut(&mut self, sheet: usize) -> Option<&mut ed_model::sheet::Screen> {
        self.doc.wb.sheets.get_mut(sheet).map(|s| &mut s.screen)
    }

    /// Where the user is on a sheet, for changes that are none of the
    /// workbook.
    pub(crate) fn spot_mut(
        &mut self,
        sheet: usize,
    ) -> Option<(
        &mut ed_model::sheet::Spot,
        Option<&mut ed_model::sheet::Split>,
    )> {
        let s = self.doc.wb.sheets.get_mut(sheet)?;
        Some((&mut s.spot, s.screen.split.as_mut()))
    }

    pub fn sheet(&self, sheet: usize) -> Option<&Sheet> {
        self.doc.wb.sheets.get(sheet)
    }

    pub fn cell(&self, sheet: usize, at: CellRef) -> Option<&Cell> {
        self.sheet(sheet)?.cells.get(&at)
    }

    pub fn style(&self, id: StyleId) -> &Style {
        self.doc
            .wb
            .styles
            .get(id.0 as usize)
            .unwrap_or(&DEFAULT_STYLE)
    }

    pub fn cell_style(&self, sheet: usize, at: CellRef) -> &Style {
        let id = self.sheet(sheet).map(|s| s.style_at(at));
        self.style(id.unwrap_or_default())
    }

    /// The font of cells whose style names none, and its size in points.
    pub fn default_font(&self) -> (&str, f64) {
        let normal = self.style(StyleId(0));
        (
            normal.font_name.as_deref().unwrap_or(DEFAULT_FONT_NAME),
            normal.font_size.unwrap_or(DEFAULT_FONT_SIZE),
        )
    }

    /// The font and size in points that `style` stands for.
    pub fn font_of<'a>(&'a self, style: &'a Style) -> (&'a str, f64) {
        let (name, size) = self.default_font();
        (
            style.font_name.as_deref().unwrap_or(name),
            style.font_size.unwrap_or(size),
        )
    }

    /// The text the cell editor and formula bar start with.
    pub fn edit_text(&self, sheet: usize, at: CellRef) -> String {
        let cell = self.cell(sheet, at);
        let formula = cell.and_then(|c| c.formula.as_ref());
        if let Some(own) = formula.and_then(|f| self.unbound(sheet, at, f)) {
            return format!("={own}");
        }
        let text = edit_text(
            cell,
            &self.cell_style(sheet, at).number_format,
            self.doc.wb.date1904,
        );
        // Nobody types a year in a pivot table: it needs no mark of a text.
        match text.strip_prefix('\'') {
            Some(plain) if self.pivot_of(sheet, at).is_some() => plain.to_owned(),
            _ => text,
        }
    }

    /// Formula cells evaluated by the last recalculation, in order.
    pub fn last_evaluated(&self) -> &[CellAddr] {
        &self.evaluated
    }

    /// Cells on a circular reference after the last recalculation.
    pub fn cycles(&self) -> &[CellAddr] {
        &self.cycles
    }

    pub(crate) fn now(&self) -> DateTime {
        (self.clock)()
    }

    pub fn set_clock(&mut self, clock: fn() -> DateTime) {
        self.clock = clock;
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    /// Grows whenever rows, columns or sheets are inserted, deleted, moved or
    /// renamed, including by undo and redo. While it stays the same, a cell
    /// position still names the same cell.
    pub fn structure_version(&self) -> u64 {
        self.structure
    }

    /// Applies suggested operations, in order, as one undo step, and
    /// recalculates. Before each operation the content it was based on is
    /// compared with the workbook; on any difference or error nothing
    /// changes.
    pub fn accept_proposed(
        &mut self,
        label: &str,
        ops: &[&Proposed<Workbook>],
    ) -> Result<(), AcceptError> {
        let r = self.guarded(label, |tx| {
            for p in ops {
                for change in &p.changes {
                    let found = tx.doc().wb.read(&change.target);
                    if !Workbook::same(&change.old, &found) {
                        return Err(AcceptError::Conflict(Box::new(Changed {
                            target: change.target.clone(),
                            expected: change.old.clone(),
                            found,
                        })));
                    }
                }
                tx.apply(&tx.doc().as_typed(&p.op))?;
            }
            Ok(())
        });
        self.sync();
        r
    }

    /// The operations of all steps so far, to be done elsewhere in the same
    /// way. New formulas come with their results.
    pub fn into_ops(mut self) -> Result<Vec<SheetOp>, SheetError> {
        self.try_design(None);
        self.history.take_forward(&mut self.doc)
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.history.undo_label()
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.history.redo_label()
    }

    pub fn is_modified(&self) -> bool {
        self.history.is_modified()
    }

    pub fn mark_saved(&mut self) {
        self.history.mark_saved();
    }

    /// No state counts as saved, for example for a recovered copy.
    pub fn mark_unsaved(&mut self) {
        self.history.mark_unsaved();
    }

    /// Every sheet added, removed or moved since the book was made, in the
    /// order applied: edits, undo, redo, accepted suggestions and the
    /// roll-back of failed steps alike, because all of them pass through
    /// the one place that applies operations. Code that maps sheets to a
    /// file follows the part of this list it has not seen yet.
    pub fn sheet_moves(&self) -> &[SheetMove] {
        &self.doc.sheet_moves
    }

    /// Whether to keep what is done from now on, for [`Self::take_ops`].
    pub(crate) fn keep_ops(&mut self, on: bool) {
        self.doc.ops = on.then(Vec::new);
    }

    /// What was done since the last time.
    pub(crate) fn take_ops(&mut self) -> Vec<SheetOp> {
        self.doc
            .ops
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    /// Applies operations as one undo step, all or nothing. Use
    /// [`rewrite_formula`] with [`SheetOp::rewriting`] for structural
    /// operations, or [`Book::insert`] and friends, which do.
    pub fn apply(&mut self, label: &str, ops: &[SheetOp]) -> Result<(), SheetError> {
        let r = self.guarded(label, |tx| ops.iter().try_for_each(|op| tx.apply(op)));
        self.sync();
        r
    }

    /// Runs `f` as one undo step; an error undoes everything it applied.
    pub fn transact<T>(
        &mut self,
        label: &str,
        f: impl FnOnce(&mut Transaction<'_, Tracked>) -> Result<T, BookError>,
    ) -> Result<T, BookError> {
        let r = self.guarded(label, f);
        self.sync();
        r
    }

    /// Runs a step under the protection of the sheets. What it did before an
    /// error is taken back without: a sheet may let rows be inserted and not
    /// deleted.
    fn guarded<T, E>(
        &mut self,
        label: &str,
        f: impl FnOnce(&mut Transaction<'_, Tracked>) -> Result<T, E>,
    ) -> Result<T, E> {
        self.try_design(None);
        let guard = self.doc.guard.clone();
        guard.store(true, Ordering::Relaxed);
        let r = self.history.transact(&mut self.doc, label, |tx| {
            let r = f(tx);
            guard.store(false, Ordering::Relaxed);
            r
        });
        debug_assert!(!self.doc.guard.load(Ordering::Relaxed));
        r
    }

    pub(crate) fn opened(&self) -> &Opened {
        &self.doc.opened
    }

    pub(crate) fn opened_mut(&mut self) -> &mut Opened {
        &mut self.doc.opened
    }

    pub(crate) fn steps(&self) -> usize {
        self.history.steps()
    }

    /// Makes one undo step of all but the first `keep` ones.
    pub(crate) fn join_steps(&mut self, keep: usize, label: &str) {
        self.history.join_steps(keep, label);
    }

    /// Shows the workbook in another theme; `None` ends that. No step to
    /// undo: whatever is done next ends it first.
    pub fn try_design(&mut self, design: Option<ed_model::doc::Theme>) {
        if let Some(old) = self.before_trial.take() {
            self.doc.wb.swap_design(*old);
            self.version += 1;
        }
        if let Some(design) = design {
            let new = self.doc.wb.designed(design);
            self.before_trial = Some(Box::new(self.doc.wb.swap_design(new)));
            self.version += 1;
        }
    }

    /// What the last undo or redo changed, once.
    pub(crate) fn take_changed(&mut self) -> Option<Touched> {
        self.changed.take()
    }

    pub fn undo(&mut self) -> bool {
        self.try_design(None);
        self.doc.changed = Some(Touched::default());
        let done = self.history.undo(&mut self.doc).unwrap_or(false);
        self.changed = self.doc.changed.take();
        self.sync();
        done
    }

    pub fn redo(&mut self) -> bool {
        self.try_design(None);
        self.doc.changed = Some(Touched::default());
        let done = self.history.redo(&mut self.doc).unwrap_or(false);
        self.changed = self.doc.changed.take();
        self.sync();
        done
    }

    /// Enters what was typed into `at` into the other cells of `ranges` too;
    /// a formula reads the cells beside each.
    pub fn repeat(
        &mut self,
        sheet: usize,
        at: CellRef,
        typed: &str,
        ranges: &[Rect],
    ) -> Result<(), BookError> {
        const MOST: u64 = 2_000_000;
        let size = |r: &Rect| u64::from(r.rows()) * u64::from(r.cols());
        if ranges.iter().map(size).sum::<u64>() > MOST {
            return Err(BookError::Refused("That is too many cells to fill at once"));
        }
        // As entered: a missing bracket is there by now.
        let formula = self.cell(sheet, at).and_then(|c| c.formula.clone());
        let date1904 = self.doc.wb.date1904;
        let mut entries = Vec::new();
        for r in ranges {
            let merges: Vec<Rect> = self.merges_in(sheet, *r).collect();
            let covered = |p| {
                let mut merges = merges.iter();
                merges.any(|m| m.contains(p) && m.top_left() != p)
            };
            for row in (r.top..=r.bottom).filter(|row| !self.left_out_row(sheet, *r, *row)) {
                for col in r.left..=r.right {
                    let p = CellRef { row, col };
                    if p == at || covered(p) {
                        continue;
                    }
                    let entry = match &formula {
                        Some(f) => Entry::Formula(shift_formula(
                            f,
                            i64::from(p.row) - i64::from(at.row),
                            i64::from(p.col) - i64::from(at.col),
                        )),
                        None => self.bound(sheet, p, parse_entry(typed, date1904)?)?,
                    };
                    entries.push((p, entry));
                }
            }
        }
        self.transact("Typing", |tx| {
            let mut cells = Vec::with_capacity(entries.len());
            for (p, entry) in entries {
                cells.push((p, entered(tx, sheet, p, entry)?));
            }
            put_cells(tx, sheet, cells)?;
            Ok(())
        })
    }

    /// Enters typed text in a cell, as pressing Enter in Excel does.
    /// A formatted number (a date, say) that would not fit a column of the
    /// default width widens the column, as Excel does on entry.
    pub fn enter(&mut self, sheet: usize, at: CellRef, text: &str) -> Result<(), BookError> {
        let date1904 = self.doc.wb.date1904;
        let entry = self.bound(sheet, at, parse_entry(text, date1904)?)?;
        let auto = self.transact("Typing", |tx| {
            let cell = entered(tx, sheet, at, entry)?;
            let auto = put_cells(tx, sheet, vec![(at, cell)])?;
            let wb = &tx.doc().wb;
            let Some(s) = wb.sheets.get(sheet) else {
                return Ok(auto);
            };
            let Some(cell) = s.cells.get(&at) else {
                return Ok(auto);
            };
            let code = &wb
                .styles
                .get(cell.style.0 as usize)
                .cloned()
                .unwrap_or_default()
                .number_format;
            if s.col_widths.contains_key(&at.col)
                || is_general(code)
                || !matches!(cell.value, CellValue::Number(_))
            {
                return Ok(auto);
            }
            let shown = show(&cell.value, code, date1904).text.unwrap_or_default();
            let needed = shown.chars().count() as f64 + 0.71;
            if needed > DEFAULT_COL_WIDTH {
                tx.apply(&SheetOp::SetColWidth {
                    sheet,
                    col: at.col,
                    width: Some(needed.min(255.0)),
                })?;
            }
            Ok(auto)
        })?;
        self.follow_up(auto);
        Ok(())
    }

    /// Enters parsed texts as one undo step.
    pub(crate) fn enter_all(
        &mut self,
        sheet: usize,
        label: &str,
        entries: Vec<(CellRef, Entry)>,
    ) -> Result<(), BookError> {
        let auto = self.transact(label, |tx| {
            let mut cells = Vec::with_capacity(entries.len());
            for (at, entry) in entries {
                cells.push((at, entered(tx, sheet, at, entry)?));
            }
            put_cells(tx, sheet, cells)
        })?;
        self.follow_up(auto);
        Ok(())
    }

    /// Enters several texts as one undo step. Text that would be a broken
    /// formula is entered as text.
    pub fn enter_many(
        &mut self,
        sheet: usize,
        label: &str,
        entries: &[(CellRef, String)],
    ) -> Result<(), BookError> {
        let date1904 = self.doc.wb.date1904;
        let entry = |(at, text): &(CellRef, String)| {
            let entry = parse_entry(text, date1904).and_then(|e| self.bound(sheet, *at, e));
            let entry = entry.unwrap_or_else(|_| Entry::Value {
                value: CellValue::Text(text.clone()),
                format: None,
            });
            (*at, entry)
        };
        let entries = entries.iter().map(entry).collect();
        self.enter_all(sheet, label, entries)
    }

    /// Clears values and formulas in a rectangle, keeping formatting, as
    /// the Delete key does.
    pub fn clear(&mut self, sheet: usize, r: Rect) -> Result<(), BookError> {
        self.clear_all(sheet, &[r])
    }

    /// Clears ranges that share no cells.
    pub fn clear_all(&mut self, sheet: usize, ranges: &[Rect]) -> Result<(), BookError> {
        let mut cells = Vec::new();
        for r in ranges {
            for (p, c) in self.cells_in(sheet, *r) {
                if has_content(c) && !self.left_out_row(sheet, *r, p.row) {
                    cells.push((*p, empty_cell(self.workbook(), sheet, *p, c.style)));
                }
            }
        }
        // A link without its text would stay behind unseen.
        let links = self.links_without(sheet, ranges);
        let more = match self.sheet(sheet) {
            Some(s) if links != s.links && self.lets(sheet, Permission::InsertLinks) => {
                let part = SheetPart::Links(links);
                vec![SheetOp::SetPart { sheet, part }]
            }
            _ => Vec::new(),
        };
        self.put("Clear", sheet, cells, more)
    }

    /// A command on `r` leaves this row alone: the filter hides it. A single
    /// row is meant as it is.
    pub(crate) fn left_out_row(&self, sheet: usize, r: Rect, row: u32) -> bool {
        r.top < r.bottom
            && (self.sheet(sheet).is_some_and(|s| filtered_out(s, row))
                || left_out(&self.source(), self.workbook(), sheet, row))
    }

    /// Existing cells inside `r`, row by row.
    pub fn cells_in(&self, sheet: usize, r: Rect) -> impl Iterator<Item = (&CellRef, &Cell)> {
        self.sheet(sheet)
            .into_iter()
            .flat_map(move |s| {
                s.cells.range(
                    CellRef { row: r.top, col: 0 }..=CellRef {
                        row: r.bottom,
                        col: MAX_COLS,
                    },
                )
            })
            .filter(move |(p, _)| p.col >= r.left && p.col <= r.right)
    }

    pub fn insert(
        &mut self,
        sheet: usize,
        axis: Axis,
        at: u32,
        count: u32,
    ) -> Result<(), SheetError> {
        let label = match axis {
            Axis::Rows => "Insert rows",
            Axis::Cols => "Insert columns",
        };
        let height = match axis {
            Axis::Rows => at.checked_sub(1).and_then(|i| {
                let s = self.sheet(sheet)?;
                s.row_heights.get(i)
            }),
            Axis::Cols => None,
        };
        let mut op = SheetOp::insert(sheet, axis, at, count).rewriting(rewrite_formula);
        // New rows and columns look like the one before them, as in Excel.
        let before = at.checked_sub(1).and_then(|i| {
            let s = self.sheet(sheet)?;
            match axis {
                Axis::Rows => s.row_styles.get(&i),
                Axis::Cols => s.col_styles.get(&i),
            }
            .copied()
        });
        if let (Some(style), SheetOp::Insert { styles, .. }) = (before, &mut op)
            && count <= axis.limit() - at.min(axis.limit())
        {
            styles.extend((at..at + count).map(|i| (i, style)));
        }
        if axis == Axis::Rows
            && let SheetOp::Insert { cells, .. } = &mut op
        {
            *cells = inserted_rows(&self.doc.wb, sheet, at, count, rewrite_formula);
        }
        let r = self.guarded(label, |tx| {
            tx.apply(&op)?;
            if let Some(h) = height {
                let mut heights = tx.doc().wb.sheets[sheet].row_heights.clone();
                heights.set(at, at + count - 1, Some(h));
                let part = SheetPart::RowHeights(heights);
                tx.apply(&SheetOp::SetPart { sheet, part })?;
            }
            Ok(())
        });
        self.sync();
        r
    }

    pub fn delete(
        &mut self,
        sheet: usize,
        axis: Axis,
        at: u32,
        count: u32,
    ) -> Result<(), SheetError> {
        let label = match axis {
            Axis::Rows => "Delete rows",
            Axis::Cols => "Delete columns",
        };
        let mut ops = self.move_origins(sheet, axis, at, count);
        let rows = axis == Axis::Rows;
        let parts = rows.then(|| delete_rows(&self.doc.wb, sheet, at, count, rewrite_formula));
        match parts {
            Some(Ok(parts)) => ops.extend(parts),
            // The operation itself says what is wrong.
            _ => ops.push(SheetOp::delete(sheet, axis, at, count).rewriting(rewrite_formula)),
        }
        self.apply(label, &ops)
    }

    /// Formulas of conditional formats and validation are relative to the
    /// first cell of their range. When that cell is about to be deleted they
    /// are written for the first one that stays.
    fn move_origins(&self, sheet: usize, axis: Axis, at: u32, count: u32) -> Vec<SheetOp> {
        let Some(s) = self.sheet(sheet) else {
            return Vec::new();
        };
        let whole = CellRange::from(Rect::whole_sheet());
        let last = at.saturating_add(count.saturating_sub(1));
        let band = match axis {
            Axis::Rows => CellRange {
                top: at,
                bottom: last,
                ..whole
            },
            Axis::Cols => CellRange {
                left: at,
                right: last,
                ..whole
            },
        };
        let follow = |ranges: &mut Vec<CellRange>, formulas: &mut dyn FnMut(CellRef, CellRef)| {
            let from = origin(ranges);
            let mut kept = ranges.clone();
            cut_ranges(&mut kept, band);
            if !band.contains(from) || kept.is_empty() {
                return false;
            }
            *ranges = kept;
            formulas(from, origin(ranges));
            true
        };
        let mut ops = Vec::new();
        let (mut rules, mut moved) = (s.rules.clone(), false);
        for r in &mut rules {
            let mut ranges = std::mem::take(&mut r.ranges);
            moved |= follow(&mut ranges, &mut |a, b| {
                move_formulas(r.formulas_mut(), a, b)
            });
            r.ranges = ranges;
        }
        if moved {
            let part = SheetPart::Rules(rules);
            ops.push(SheetOp::SetPart { sheet, part });
        }
        let (mut list, mut moved) = (s.validations.clone(), false);
        for v in &mut list {
            let mut ranges = std::mem::take(&mut v.ranges);
            moved |= follow(&mut ranges, &mut |a, b| {
                move_formulas(v.formulas_mut(), a, b)
            });
            v.ranges = ranges;
        }
        if moved {
            let part = SheetPart::Validations(list);
            ops.push(SheetOp::SetPart { sheet, part });
        }
        ops
    }

    pub fn rename_sheet(&mut self, sheet: usize, name: &str) -> Result<(), SheetError> {
        let op = SheetOp::rename_sheet(sheet, name).rewriting(rewrite_formula);
        self.apply("Rename sheet", &[op])
    }

    /// Adds a sheet after the others with the first free name `SheetN`.
    pub fn add_sheet(&mut self) -> Result<usize, SheetError> {
        let taken = |n: &str| sheet_index(&self.doc.wb, n).is_some();
        let name = (1..)
            .map(|i| format!("Sheet{i}"))
            .find(|n| !taken(n))
            .unwrap_or_default();
        let index = self.sheet_count();
        self.apply("Add sheet", &[SheetOp::add_sheet(index, name)])?;
        Ok(index)
    }

    pub fn remove_sheet(&mut self, sheet: usize) -> Result<(), SheetError> {
        if !self.workbook().others_shown(sheet) {
            return Err(SheetError::LastSheet);
        }
        let op = SheetOp::remove_sheet(sheet).rewriting(rewrite_formula);
        self.apply("Delete sheet", &[op])
    }

    /// Width in characters; `None` returns to the default.
    pub fn set_col_width(
        &mut self,
        sheet: usize,
        col: u32,
        width: Option<f64>,
    ) -> Result<(), SheetError> {
        self.apply(
            "Column width",
            &[SheetOp::SetColWidth { sheet, col, width }],
        )
    }

    /// Changes the style of the cells in `r`, as one undo step. Whole rows
    /// and columns get a format of their own, which new cells take, so only
    /// cells that differ from it exist.
    pub fn format_range(
        &mut self,
        sheet: usize,
        r: Rect,
        label: &str,
        change: impl Fn(&mut Style),
    ) -> Result<(), BookError> {
        self.format_ranges(sheet, &[r], label, change)
    }

    pub fn format_ranges(
        &mut self,
        sheet: usize,
        ranges: &[Rect],
        label: &str,
        change: impl Fn(&mut Style),
    ) -> Result<(), BookError> {
        let parts: Vec<Restyle<'_>> = ranges
            .iter()
            .map(|r| (*r, &change as &dyn Fn(&mut Style)))
            .collect();
        self.format_parts(sheet, label, &parts)
    }

    fn format_parts(
        &mut self,
        sheet: usize,
        label: &str,
        parts: &[Restyle<'_>],
    ) -> Result<(), BookError> {
        self.transact(label, |tx| {
            for (r, change) in parts {
                restyle(tx, sheet, *r, change)?;
            }
            Ok(())
        })
    }

    /// Draws `line` on the given edges of `r`; `None` removes it there, also
    /// from the cells next to `r` that share the edge.
    pub fn set_borders(
        &mut self,
        sheet: usize,
        r: Rect,
        edges: BorderEdges,
        line: Option<Border>,
    ) -> Result<(), BookError> {
        self.set_borders_on(sheet, &[r], edges, line)
    }

    pub fn set_borders_on(
        &mut self,
        sheet: usize,
        ranges: &[Rect],
        edges: BorderEdges,
        line: Option<Border>,
    ) -> Result<(), BookError> {
        let all = move |s: &mut Style| {
            s.borders = Borders {
                left: line,
                right: line,
                top: line,
                bottom: line,
                // Only the lines around go or change, but for no lines at all.
                diagonal: s.borders.diagonal.filter(|_| line.is_some()),
            }
        };
        let left = move |s: &mut Style| s.borders.left = line;
        let right = move |s: &mut Style| s.borders.right = line;
        let top = move |s: &mut Style| s.borders.top = line;
        let bottom = move |s: &mut Style| s.borders.bottom = line;
        let on = |e| edges == e || edges == BorderEdges::Outside;
        let mut parts: Vec<Restyle<'_>> = Vec::new();
        for &r in ranges {
            if edges == BorderEdges::All {
                parts.push((r, &all));
            }
            if on(BorderEdges::Top) {
                parts.push((Rect { bottom: r.top, ..r }, &top));
            }
            if on(BorderEdges::Bottom) {
                parts.push((Rect { top: r.bottom, ..r }, &bottom));
            }
            if on(BorderEdges::Left) {
                parts.push((Rect { right: r.left, ..r }, &left));
            }
            if on(BorderEdges::Right) {
                parts.push((Rect { left: r.right, ..r }, &right));
            }
            if line.is_none() {
                let on = |e| on(e) || edges == BorderEdges::All;
                if on(BorderEdges::Top) && r.top > 0 {
                    let row = r.top - 1;
                    parts.push((
                        Rect {
                            top: row,
                            bottom: row,
                            ..r
                        },
                        &bottom,
                    ));
                }
                if on(BorderEdges::Bottom) && r.bottom + 1 < MAX_ROWS {
                    let row = r.bottom + 1;
                    parts.push((
                        Rect {
                            top: row,
                            bottom: row,
                            ..r
                        },
                        &top,
                    ));
                }
                if on(BorderEdges::Left) && r.left > 0 {
                    let col = r.left - 1;
                    parts.push((
                        Rect {
                            left: col,
                            right: col,
                            ..r
                        },
                        &right,
                    ));
                }
                if on(BorderEdges::Right) && r.right + 1 < MAX_COLS {
                    let col = r.right + 1;
                    parts.push((
                        Rect {
                            left: col,
                            right: col,
                            ..r
                        },
                        &left,
                    ));
                }
            }
        }
        self.format_parts(sheet, "Borders", &parts)
    }

    /// Count, sum and average of a rectangle, for the status bar.
    /// Asked for again without a change in between, it is not counted again.
    pub fn stats(&self, sheet: usize, r: Rect) -> Stats {
        self.stats_of(sheet, &[r])
    }

    /// The same for ranges that share no cells.
    pub fn stats_of(&self, sheet: usize, ranges: &[Rect]) -> Stats {
        if let Some((version, of, counted, stats)) = &*self.stats.borrow()
            && (*version, *of, &counted[..]) == (self.version, sheet, ranges)
        {
            return stats.clone();
        }
        let stats = self.count_stats(sheet, ranges);
        let counted = ranges.to_vec();
        *self.stats.borrow_mut() = Some((self.version, sheet, counted, stats.clone()));
        stats
    }

    fn count_stats(&self, sheet: usize, ranges: &[Rect]) -> Stats {
        let mut s = Stats::default();
        for r in ranges {
            for (_, c) in self.cells_in(sheet, *r) {
                if has_content(c) {
                    s.add(&c.value);
                }
            }
            for at in self.filled_in(sheet, *r) {
                s.add(&self.value_at(sheet, at));
            }
        }
        s.average = (s.numbers > 0).then(|| s.sum / s.numbers as f64);
        s
    }

    /// The formula AutoSum proposes for `at`: a SUM of the numbers right
    /// above it, or else right to its left.
    pub fn autosum_formula(&self, sheet: usize, at: CellRef) -> String {
        let number = |p| matches!(*self.value_at(sheet, p), CellValue::Number(_));
        let run = |up: bool| {
            let mut first = None;
            let mut p = at;
            loop {
                let next = if up {
                    p.row.checked_sub(1).map(|row| CellRef { row, ..p })
                } else {
                    p.col.checked_sub(1).map(|col| CellRef { col, ..p })
                };
                match next {
                    Some(n) if number(n) => {
                        first = Some(n);
                        p = n;
                    }
                    _ => break,
                }
            }
            first.map(|f| {
                let last = if up {
                    CellRef {
                        row: at.row - 1,
                        ..at
                    }
                } else {
                    CellRef {
                        col: at.col - 1,
                        ..at
                    }
                };
                Rect::spanning(f, last).name()
            })
        };
        match run(true).or_else(|| run(false)) {
            Some(range) => format!("=SUM({range})"),
            None => "=SUM()".to_owned(),
        }
    }

    /// AutoSum on a selection of several cells: one row gets the sum of the
    /// numbers above each cell; taller selections get column totals in the
    /// row below. Returns the cells written.
    pub fn autosum_rect(&mut self, sheet: usize, r: Rect) -> Result<Rect, BookError> {
        let (entries, written) = if r.rows() == 1 {
            let entries = (r.left..=r.right)
                .map(|col| {
                    let at = CellRef { row: r.top, col };
                    (at, self.autosum_formula(sheet, at))
                })
                .collect::<Vec<_>>();
            (entries, r)
        } else {
            let row = (r.bottom + 1).min(ed_model::sheet_ops::MAX_ROWS - 1);
            let entries = (r.left..=r.right)
                .map(|col| {
                    let range = Rect {
                        left: col,
                        right: col,
                        ..r
                    };
                    (CellRef { row, col }, format!("=SUM({})", range.name()))
                })
                .collect();
            (
                entries,
                Rect {
                    top: row,
                    bottom: row,
                    ..r
                },
            )
        };
        self.enter_many(sheet, "AutoSum", &entries)?;
        Ok(written)
    }

    fn set_node(&mut self, sheet: usize, at: CellRef) {
        let addr = CellAddr::new(sheet as u32, at.row, at.col);
        let source = self.doc.source();
        let sheet = source.wb.sheets.get(sheet);
        match sheet.and_then(|s| s.cells.get(&at)) {
            Some(cell) if link(&mut self.graph, addr, cell, &source) => {}
            _ => {
                self.graph.remove_formula(addr);
            }
        }
    }

    fn rebuild_graph(&mut self) {
        let mut graph = DependencyGraph::new();
        let source = self.doc.source();
        for (i, s) in source.wb.sheets.iter().enumerate() {
            for (p, cell) in &s.cells {
                link(
                    &mut graph,
                    CellAddr::new(i as u32, p.row, p.col),
                    cell,
                    &source,
                );
            }
        }
        self.graph = graph;
    }

    /// Counts the used columns of every sheet.
    fn measure(&mut self) {
        let used = |s: &Sheet| s.cells.keys().map(|p| p.col + 1).max().unwrap_or(0);
        self.cols_used = self.doc.wb.sheets.iter().map(used).collect();
    }

    fn index_merges(&mut self) {
        let reach = |s: &Sheet| {
            let mut last = 0;
            let bottoms = s.merges.iter().map(|m| {
                last = m.bottom.max(last);
                last
            });
            bottoms.collect()
        };
        self.merge_reach = self.doc.wb.sheets.iter().map(reach).collect();
    }

    /// The merged ranges that touch `r`.
    pub fn merges_in(&self, sheet: usize, r: Rect) -> impl Iterator<Item = Rect> {
        let merges = self.sheet(sheet).map_or(&[][..], |s| &s.merges);
        let reach = self.merge_reach.get(sheet).map_or(&[][..], |v| v);
        touching(merges, reach, r)
    }

    /// The merged range `at` belongs to.
    pub fn merge_at(&self, sheet: usize, at: CellRef) -> Option<Rect> {
        self.merges_in(sheet, Rect::cell(at)).next()
    }

    /// Counts changes to the workbook, undo and redo included.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Brings the dependency graph and formula results up to date with the
    /// operations applied since the last call.
    fn sync(&mut self) {
        let mut log = std::mem::take(&mut self.doc.log);
        if log.is_empty() {
            return;
        }
        self.version += 1;
        let structural = log
            .iter()
            .any(|t| matches!(t, Touch::Band { .. } | Touch::Sheets));
        if structural {
            self.structure += 1;
            self.measure();
        }
        // Names follow moved cells and sheets.
        if structural || log.iter().any(|t| matches!(t, Touch::Names)) {
            self.doc.names = parse_names(&self.doc.wb);
        }
        let tables = log.iter().any(|t| matches!(t, Touch::Tables { .. }));
        let old_tables = (structural || tables).then(|| {
            let new = TableIndex::new(&self.doc.wb);
            std::mem::replace(&mut self.doc.tables, new)
        });
        if structural || log.iter().any(|t| matches!(t, Touch::Merges)) {
            self.index_merges();
        }
        if structural || log.iter().any(|t| matches!(t, Touch::Drawn)) {
            self.charts.get_mut().reset();
            self.spark_cache.get_mut().reset();
        }
        log.retain(|t| !matches!(t, Touch::Other | Touch::Drawn));
        if structural {
            self.rules.get_mut().reset();
            let old = std::mem::take(&mut self.graph);
            self.rebuild_graph();
            log.retain(|t| !matches!(t, Touch::Merges));
            match log.as_slice() {
                [Touch::Band { sheet, axis, at }] => {
                    let dirty = self.band_dirty(&old, *sheet, *axis, *at);
                    // Cells that wait for a calculation are elsewhere now.
                    self.stale.all |= !self.stale.cells.is_empty();
                    self.recalc(Some(&dirty));
                }
                _ => self.recalc(None),
            }
            return;
        }
        let mut changed = Vec::new();
        let mut all = false;
        let rules = log
            .iter()
            .any(|t| matches!(t, Touch::Rules | Touch::Names | Touch::Tables { .. }));
        if let Some(old) = old_tables {
            let rewritten = log
                .iter()
                .any(|t| matches!(t, Touch::Tables { rewritten: true }));
            changed.extend(self.follow_tables(&old, rewritten));
        }
        for t in &log {
            match *t {
                Touch::Cell(sheet, at) => {
                    if let Some(used) = self.cols_used.get_mut(sheet) {
                        *used = (*used).max(at.col + 1);
                    }
                    self.set_node(sheet, at);
                    changed.push(CellAddr::new(sheet as u32, at.row, at.col));
                }
                Touch::Order(sheet, range) => {
                    self.reorder_nodes(sheet, range);
                    all = true;
                }
                Touch::Names => {
                    let source = self.doc.source();
                    changed.extend(self.graph.names_changed(&source));
                }
                Touch::HiddenRows => changed.extend(self.graph.hidden_rows_changed()),
                // Merging can end an array and splitting bring it back. The
                // graph looks again when a cell the array fills has changed.
                Touch::Merges => changed.extend(self.graph.formula_cells().filter_map(|c| {
                    let filled = self.graph.spill_area(c);
                    let area = filled.or_else(|| self.graph.blocked_spill(c))?;
                    Some(area.at(area.rows() - 1, area.cols() - 1))
                })),
                _ => {}
            }
        }
        changed.sort();
        changed.dedup();
        // Looking up what depends on each of many cells costs more than
        // calculating everything.
        if all || changed.len() > 1000 && changed.len() > self.graph.formula_cells().count() {
            self.recalc(None);
        } else if !changed.is_empty() && self.doc.wb.manual_calc {
            self.recalc_by_hand(&changed);
        } else if !changed.is_empty() {
            self.recalc(Some(&changed));
        }
        let mut cache = self.rules.borrow_mut();
        if all || rules {
            cache.reset();
        } else if !changed.is_empty() {
            cache.changed(changed.iter().chain(&self.evaluated));
        }
        let mut charts = self.charts.borrow_mut();
        let seen = |t: &Touch| matches!(t, Touch::HiddenRows | Touch::Names);
        let mut sparks = self.spark_cache.borrow_mut();
        if all || log.iter().any(seen) {
            charts.reset();
            sparks.reset();
        } else if !changed.is_empty() {
            charts.changed(changed.iter().chain(&self.evaluated));
            sparks.changed(changed.iter().chain(&self.evaluated));
        }
    }

    /// Brings formulas up to date with the tables. Returns those to work out
    /// again.
    fn follow_tables(&mut self, old: &TableIndex, rewritten: bool) -> Vec<CellAddr> {
        let changes = self.doc.tables.changes(old);
        if changes.is_empty() {
            return Vec::new();
        }
        let mut dirty = Vec::new();
        let grew = |(a, b): &(Option<TableInfo>, Option<TableInfo>)| match (a, b) {
            (Some(a), Some(b)) => a.name == b.name && b.columns.starts_with(&a.columns),
            _ => false,
        };
        // Names and columns that went are written differently in formulas,
        // and in the definitions of names.
        if rewritten && !changes.iter().all(grew) {
            self.doc.names = parse_names(&self.doc.wb);
            let before = std::mem::take(&mut self.graph);
            self.rebuild_graph();
            let cells = self.graph.formula_cells();
            dirty.extend(cells.filter(|&a| before.formula(a) != self.graph.formula(a)));
            if !self.doc.names.is_empty() {
                let source = self.doc.source();
                dirty.extend(self.graph.names_changed(&source));
            }
        }
        let source = self.doc.source();
        for (a, b) in &changes {
            let cells = self.graph.table_changed(a.as_ref(), b.as_ref(), &source);
            dirty.extend(cells);
        }
        dirty
    }

    /// Follows formulas in a range whose rows changed places.
    fn reorder_nodes(&mut self, sheet: usize, range: CellRange) {
        let inside = |a: &CellAddr| {
            let at = CellRef {
                row: a.row,
                col: a.col,
            };
            a.sheet as usize == sheet && range.contains(at)
        };
        let mut cells: Vec<CellRef> = self
            .graph
            .formula_cells()
            .filter(inside)
            .map(|a| CellRef {
                row: a.row,
                col: a.col,
            })
            .collect();
        let new = self.cells_in(sheet, range.into());
        cells.extend(new.filter(|(_, c)| c.formula.is_some()).map(|(p, _)| *p));
        cells.sort();
        cells.dedup();
        for at in cells {
            self.set_node(sheet, at);
        }
    }

    /// Formulas to recompute after rows or columns moved: those that moved,
    /// whose text changed, or that read cells at or past the change.
    fn band_dirty(
        &self,
        old: &DependencyGraph,
        sheet: usize,
        axis: Axis,
        at: u32,
    ) -> Vec<CellAddr> {
        let s = sheet as u32;
        let mut dirty: Vec<CellAddr> = self
            .graph
            .formula_cells()
            .filter(|&a| {
                let along = match axis {
                    Axis::Rows => a.row,
                    Axis::Cols => a.col,
                };
                let moved = a.sheet == s && along >= at;
                let rewritten = old.formula(a) != self.graph.formula(a);
                let reads_moved = self.graph.precedents(a).iter().any(|p| {
                    p.sheet == s
                        && match axis {
                            Axis::Rows => p.last_row >= at,
                            Axis::Cols => p.last_col >= at,
                        }
                });
                moved || rewritten || reads_moved
            })
            .collect();
        dirty.sort();
        dirty
    }

    fn recalc(&mut self, changed: Option<&[CellAddr]>) {
        if changed.is_none() {
            self.stale = Stale::default();
        }
        self.run_graph(|graph, store, options| match changed {
            Some(c) => graph.recalculate(store, c, options),
            None => graph.recalculate_all(store, options),
        });
    }

    /// Calculates what was typed, and leaves what reads it for later.
    fn recalc_by_hand(&mut self, changed: &[CellAddr]) {
        let gone =
            self.run_graph(|graph, store, options| graph.recalculate_only(store, changed, options));
        self.stale.cells.extend(changed);
        // Arrays that fill other cells than before, for those that read them.
        let cells: u64 = gone.iter().map(Area::count).sum();
        self.stale.all |= cells + self.stale.cells.len() as u64 > 10_000;
        if !self.stale.all {
            let cells = |a: &Area| {
                let a = *a;
                (0..a.rows()).flat_map(move |r| (0..a.cols()).map(move |c| a.at(r, c)))
            };
            self.stale.cells.extend(gone.iter().flat_map(cells));
        }
    }

    /// Whether results wait for [`Book::calculate`]. Automatic again, they
    /// are brought up to date. Kept with the file, but no step to undo.
    pub fn set_by_hand(&mut self, by_hand: bool) {
        self.doc.wb.manual_calc = by_hand;
        if !by_hand && self.is_stale() {
            self.calculate();
        }
    }

    /// Calculates what changed since the last time, and what changes by
    /// itself, such as NOW.
    pub fn calculate(&mut self) {
        let Stale { mut cells, all } = std::mem::take(&mut self.stale);
        cells.sort();
        cells.dedup();
        self.recalc((!all).then_some(&cells));
        self.all_seen_anew();
    }

    /// Calculates every formula.
    pub fn calculate_all(&mut self) {
        self.recalc(None);
        self.all_seen_anew();
    }

    /// Calculates the formulas of one sheet, and leaves the others for later.
    pub fn calculate_sheet(&mut self, sheet: usize) {
        let cells = self.graph.formula_cells();
        let mut cells: Vec<_> = cells.filter(|c| c.sheet as usize == sheet).collect();
        cells.sort();
        self.run_graph(|graph, store, options| graph.recalculate_only(store, &cells, options));
        self.all_seen_anew();
    }

    /// Any value may have changed.
    fn all_seen_anew(&mut self) {
        self.version += 1;
        self.rules.get_mut().reset();
        self.charts.get_mut().reset();
        self.spark_cache.get_mut().reset();
    }

    /// Runs a calculation and keeps what it did. Returns the areas whose
    /// arrays are new or gone.
    fn run_graph(
        &mut self,
        f: impl FnOnce(&mut DependencyGraph, &mut dyn CellStore, &RecalcOptions) -> RecalcReport,
    ) -> Vec<Area> {
        let options = RecalcOptions {
            now: (self.clock)(),
            date1904: self.doc.wb.date1904,
        };
        let mut store = Store {
            wb: &mut self.doc.wb,
            names: &self.doc.names,
            tables: &self.doc.tables,
            cols_used: &self.cols_used,
            merge_reach: &self.merge_reach,
            arrays: Vec::new(),
        };
        let report = f(&mut self.graph, &mut store, &options);
        for a in std::mem::take(&mut store.arrays) {
            let values = self.graph.spill_area(a).map_or_else(one_cell, |area| {
                let cells = (0..area.rows()).flat_map(|r| (0..area.cols()).map(move |c| (r, c)));
                let value = |(r, c)| self.graph.spilled_value(area.at(r, c)).cloned();
                Arc::new(Spill {
                    rows: area.rows(),
                    cols: area.cols(),
                    values: cells
                        .map(|p| from_value(value(p).unwrap_or_default()))
                        .collect(),
                })
            });
            let sheet = store.wb.sheets.get_mut(a.sheet as usize);
            let at = CellRef {
                row: a.row,
                col: a.col,
            };
            if let Some(cell) = sheet.and_then(|s| s.cells.get_mut(&at)) {
                cell.spill = Some(values);
            }
        }
        if !report.spilled.is_empty() {
            self.rules.get_mut().reset();
        }
        self.evaluated = report.evaluated;
        self.cycles = report.cycles;
        report.spilled
    }
}

/// The id of a style equal to `style`, adding it if there is none.
pub(crate) fn style_id(
    tx: &mut Transaction<'_, Tracked>,
    style: &Style,
) -> Result<StyleId, SheetError> {
    let styles = &tx.doc().wb.styles;
    if let Some(i) = styles.iter().position(|s| s == style) {
        return Ok(StyleId(i as u32));
    }
    let id = styles.len() as u32;
    tx.apply(&SheetOp::AddStyle(style.clone()))?;
    Ok(StyleId(id))
}

/// What stays of a cell without its content: nothing, unless its format is
/// not the one of its row or column.
pub(crate) fn empty_cell(wb: &Workbook, sheet: usize, at: CellRef, style: StyleId) -> Option<Cell> {
    let band = wb.sheets.get(sheet).map(|s| s.band_style(at));
    (style != band.unwrap_or_default()).then_some(Cell {
        style,
        ..Cell::default()
    })
}

/// The merged ranges that touch `r`; `reach` is one sheet's
/// [`Book::merge_reach`].
fn touching<'a>(
    merges: &'a [CellRange],
    reach: &'a [u32],
    r: Rect,
) -> impl Iterator<Item = Rect> + use<'a> {
    let end = merges.partition_point(|m| m.top <= r.bottom);
    (0..end)
        .rev()
        .take_while(move |&i| reach.get(i).is_some_and(|b| *b >= r.top))
        .map(|i| Rect::from(merges[i]))
        .filter(move |m| m.intersects(&r))
}

/// True for a row that the sheet's filter hides.
pub(crate) fn filtered_out(s: &Sheet, row: u32) -> bool {
    s.hidden_rows.contains(row)
        && crate::filter::active(s).any(|(_, f)| row > f.range.top && row <= f.range.bottom)
}

/// Applies `change` to every style in `r`, but for rows the filter hides.
fn restyle(
    tx: &mut Transaction<'_, Tracked>,
    sheet: usize,
    r: Rect,
    change: &dyn Fn(&mut Style),
) -> Result<(), BookError> {
    let wb = &tx.doc().wb;
    let s = wb.sheets.get(sheet).ok_or(SheetError::NoSheet(sheet))?;
    let mut cells: Vec<(CellRef, StyleId)> = Vec::new();
    let mut bands: Vec<(Axis, u32, StyleId)> = Vec::new();
    let small = u64::from(r.rows()) * u64::from(r.cols()) <= MAX_FORMAT_CELLS;
    if r.full_cols() || r.full_rows() || !small {
        let existing = s.cells.range(
            CellRef { row: r.top, col: 0 }..=CellRef {
                row: r.bottom,
                col: MAX_COLS,
            },
        );
        cells.extend(
            existing
                .filter(|(p, _)| r.contains(**p))
                .map(|(p, c)| (*p, c.style)),
        );
    } else {
        for row in r.top..=r.bottom {
            for col in r.left..=r.right {
                let at = CellRef { row, col };
                cells.push((at, s.style_at(at)));
            }
        }
    }
    if r.full_cols() {
        for col in r.left..=r.right {
            let old = s.col_styles.get(&col).copied().unwrap_or_default();
            bands.push((Axis::Cols, col, old));
        }
        for (&row, &old) in &s.row_styles {
            if r.full_rows() {
                bands.push((Axis::Rows, row, old));
                continue;
            }
            // Where a formatted row crosses, the row's format shows.
            cells.extend(
                (r.left..=r.right)
                    .map(|col| CellRef { row, col })
                    .filter(|at| !s.cells.contains_key(at))
                    .map(|at| (at, old)),
            );
        }
    } else if r.full_rows() {
        // The row takes the format most of its columns have; cells hold the
        // ones that differ.
        let every_column = s.col_styles.len() == MAX_COLS as usize;
        let base = s
            .col_styles
            .last_key_value()
            .filter(|_| every_column)
            .map_or(StyleId(0), |(_, id)| *id);
        for row in r.top..=r.bottom {
            if let Some(old) = s.row_styles.get(&row) {
                bands.push((Axis::Rows, row, *old));
                continue;
            }
            bands.push((Axis::Rows, row, base));
            cells.extend(
                s.col_styles
                    .iter()
                    .filter(|(_, id)| **id != base)
                    .map(|(&col, &id)| (CellRef { row, col }, id))
                    .filter(|(at, _)| !s.cells.contains_key(at)),
            );
        }
    }

    let list = list_in(wb, sheet);
    if r.top < r.bottom && (list.is_some() || crate::filter::active(s).next().is_some()) {
        let listed = |row| list.is_some_and(|l| row > l.top && row <= l.bottom);
        let out = |row| filtered_out(s, row) || listed(row) && s.hidden_rows.contains(row);
        cells.retain(|(at, _)| !out(at.row));
        bands.retain(|(axis, i, _)| *axis == Axis::Cols || !out(*i));
    }

    let mut made: BTreeMap<u32, StyleId> = BTreeMap::new();
    let mut changed = |tx: &mut Transaction<'_, Tracked>, old: StyleId| {
        if let Some(id) = made.get(&old.0) {
            return Ok::<_, SheetError>(*id);
        }
        let current = tx.doc().wb.styles.get(old.0 as usize).cloned();
        let current = current.unwrap_or_default();
        let mut style = current.clone();
        change(&mut style);
        let id = if style == current {
            old
        } else {
            style_id(tx, &style)?
        };
        made.insert(old.0, id);
        Ok(id)
    };
    for (at, old) in cells {
        let style = changed(tx, old)?;
        if style != old {
            tx.apply(&SheetOp::SetStyle { sheet, at, style })?;
        }
    }
    for (axis, index, old) in bands {
        let id = changed(tx, old)?;
        if id != old || (axis == Axis::Rows && id != StyleId(0)) {
            tx.apply(&SheetOp::SetBandStyle {
                sheet,
                axis,
                index,
                style: Some(id),
            })?;
        }
    }
    Ok(())
}

/// Puts the formula of a cell in the graph; false if it has none that parses.
fn link(
    graph: &mut DependencyGraph,
    addr: CellAddr,
    cell: &Cell,
    source: &Store<'_, &Workbook>,
) -> bool {
    let Some(expr) = cell.formula.as_deref().and_then(|f| parse(f).ok()) else {
        return false;
    };
    match cell.spill {
        Some(_) => graph.set_dynamic_formula(addr, expr, source),
        None => graph.set_formula_with_names(addr, expr, source),
    }
    true
}

/// An array that fills no other cells.
fn one_cell() -> Arc<Spill> {
    Arc::new(Spill {
        rows: 1,
        cols: 1,
        values: Vec::new(),
    })
}

/// The cell with an entry in it, which keeps its style and gets the number
/// format the entry implies when it has none.
fn entered(
    tx: &mut Transaction<'_, Tracked>,
    sheet: usize,
    at: CellRef,
    entry: Entry,
) -> Result<Option<Cell>, BookError> {
    let wb = &tx.doc().wb;
    let style_ref = wb
        .sheets
        .get(sheet)
        .ok_or(SheetError::NoSheet(sheet))?
        .style_at(at);
    let current = wb
        .styles
        .get(style_ref.0 as usize)
        .cloned()
        .unwrap_or_default();
    Ok(match entry {
        Entry::Clear => empty_cell(wb, sheet, at, style_ref),
        Entry::Formula(f) => Some(Cell {
            value: CellValue::Empty,
            spill: tx.doc().gives_array(sheet, at, &f).then(one_cell),
            formula: Some(f),
            style: style_ref,
        }),
        Entry::Value { value, format } => {
            let style = match format {
                Some(code) if is_general(&current.number_format) => style_id(
                    tx,
                    &Style {
                        number_format: code.to_owned(),
                        ..current
                    },
                )?,
                _ => style_ref,
            };
            Some(Cell {
                value,
                formula: None,
                style,
                ..Cell::default()
            })
        }
    })
}
