//! Dependency graph and recalculation.
//!
//! A formula is filed under each single cell it reads and under each larger
//! area; formulas that read the same area share one entry, so `A:A` costs
//! one entry, not a million. Recalculation finds the dirty cells
//! breadth-first and orders them with an iterative Tarjan pass over what
//! they read, so long chains cannot overflow the stack.
//!
//! Two things are known only after a formula is calculated: the cells OFFSET
//! and INDIRECT read, and the cells an array spills into. Both are kept from
//! one calculation to the next, which makes the order right in most cases.
//! Where they turn out different, the formulas that were calculated too early
//! are calculated again in another round.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::area_index::{AreaIndex, Once, Set};
use crate::array::{Array, MAX_ARRAY};
use crate::ast::{Expr, Reference};
use crate::cache::Cache;
use crate::date::DateTime;
use crate::eval::{
    CellSource, EvalContext, Formulas, State, evaluate_cell, evaluate_spilling, find_name,
    relative_to,
};
use crate::functions::{
    asks_formula, finds_ranges, is_supported, is_volatile, may_be_many, resized, sees_hidden_rows,
    sums_resized, uses_position,
};
use crate::order::{Step, calculation_order};
use crate::tables::{TableInfo, TableRef, TableRows, find_table};
use crate::value::{Area, CellAddr, ErrorKind, MAX_COLS, MAX_ROWS, Value};
use crate::what_if::{self, DataTable, is_data_table};

/// Most names one formula reaches through each other.
const MAX_NAMES: usize = 200;
/// Most rounds of one recalculation.
const MAX_ROUNDS: usize = 100;
/// A cell found on a circle this often in one recalculation stays at 0. An
/// array can move off the cells that made the circle and back onto them.
const MAX_CIRCLES: u8 = 3;

/// Read and write access to cell values, implemented by the caller.
pub trait CellStore: CellSource {
    fn set_value(&mut self, addr: CellAddr, value: Value);
}

/// Settings for one recalculation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecalcOptions {
    pub now: DateTime,
    pub date1904: bool,
}

/// What a recalculation did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecalcReport {
    /// Cells evaluated, each once, in evaluation order.
    pub evaluated: Vec<CellAddr>,
    /// Cells on a circular reference, sorted. They are set to 0, as Excel
    /// shows them, and not evaluated.
    pub cycles: Vec<CellAddr>,
    /// Areas whose spilled values are new or gone, sorted. Their cells need
    /// painting again although no value was set in them.
    pub spilled: Vec<Area>,
}

#[derive(Clone, Debug)]
struct Node {
    expr: Expr,
    /// What the formula depends on: first cells whose formula it asks about
    /// but not their value, then the areas its text names, then those it
    /// found when it was last calculated.
    precedents: Vec<Area>,
    asked: usize,
    named: usize,
    flags: Flags,
    /// Tables it names, and whether only the row it is in.
    tables: Box<[TableUse]>,
}

/// A table by number, and whether a formula uses only its own row of it.
type TableUse = (u32, bool);

/// What the functions a formula calls mean for recalculation.
#[derive(Clone, Copy, Debug, Default)]
struct Flags {
    volatile: bool,
    /// Calls SUBTOTAL or AGGREGATE: other subtotals leave the cell out, and
    /// the result changes when rows are hidden.
    subtotal: bool,
    /// Uses defined names, or variables that may be names.
    names: bool,
    /// Reads areas known only once it is calculated.
    finds: bool,
    /// May return an array that spills.
    dynamic: bool,
    /// Is dynamic, and its text does not rule out more than one value.
    spills: bool,
}

/// The cells an array formula wants to fill.
#[derive(Clone, Debug)]
struct Claim {
    area: Area,
    state: ClaimState,
}

#[derive(Clone, Debug)]
enum ClaimState {
    Filled(Array),
    /// Something is in the way.
    Blocked,
    /// The array fills cells the formula reads.
    Circular,
}

impl Claim {
    fn array(&self) -> Option<&Array> {
        match &self.state {
            ClaimState::Filled(a) => Some(a),
            _ => None,
        }
    }

    fn is_filled(&self) -> bool {
        self.array().is_some()
    }
}

#[derive(Clone, Debug, Default)]
struct Spills {
    claims: HashMap<CellAddr, Claim>,
    index: AreaIndex,
    /// Rows and columns of each sheet that spilled values reach.
    extents: HashMap<u32, (u32, u32)>,
    /// Whether `extents` may be larger than needed.
    shrunk: bool,
}

impl Spills {
    fn filled(&self, anchor: CellAddr) -> Option<Area> {
        let claim = self.claims.get(&anchor)?;
        claim.is_filled().then_some(claim.area)
    }

    fn insert(&mut self, anchor: CellAddr, claim: Claim) {
        self.index.insert(claim.area);
        if claim.is_filled() {
            self.reach(claim.area);
        }
        self.claims.insert(anchor, claim);
    }

    fn remove(&mut self, anchor: CellAddr) -> Option<Claim> {
        let claim = self.claims.remove(&anchor)?;
        self.index.remove(claim.area);
        self.shrunk |= claim.is_filled();
        Some(claim)
    }

    fn reach(&mut self, a: Area) {
        let e = self.extents.entry(a.sheet).or_default();
        *e = (e.0.max(a.last_row + 1), e.1.max(a.last_col + 1));
    }

    fn tighten(&mut self) {
        if std::mem::take(&mut self.shrunk) {
            self.extents.clear();
            let filled = self.claims.values().filter(|c| c.is_filled());
            let areas: Vec<Area> = filled.map(|c| c.area).collect();
            for a in areas {
                self.reach(a);
            }
        }
    }

    /// The array that fills a cell, and the cell with its formula.
    fn at(&self, c: CellAddr) -> Option<(CellAddr, &Claim)> {
        let (rows, cols) = *self.extents.get(&c.sheet)?;
        if c.row >= rows || c.col >= cols {
            return None;
        }
        self.index.holding(c).find_map(|a| {
            let anchor = a.at(0, 0);
            let claim = self.claims.get(&anchor)?;
            claim.is_filled().then_some((anchor, claim))
        })
    }

    fn value(&self, c: CellAddr) -> Option<&Value> {
        let (anchor, claim) = self.at(c)?;
        claim.array()?.get(c.row - anchor.row, c.col - anchor.col)
    }
}

/// The caller's cells with the spilled values in the blank ones.
struct Filled<'a> {
    store: &'a dyn CellStore,
    spills: &'a Spills,
}

impl CellSource for Filled<'_> {
    fn value(&self, addr: CellAddr) -> Value {
        match self.store.value(addr) {
            Value::Blank if !self.spills.extents.is_empty() => {
                self.spills.value(addr).cloned().unwrap_or_default()
            }
            v => v,
        }
    }

    fn sheet_index(&self, name: &str) -> Option<u32> {
        self.store.sheet_index(name)
    }

    fn sheet_count(&self) -> Option<u32> {
        self.store.sheet_count()
    }

    fn used_extent(&self, sheet: u32) -> (u32, u32) {
        let (rows, cols) = self.store.used_extent(sheet);
        let spilled = self.spills.extents.get(&sheet);
        let (r, c) = spilled.copied().unwrap_or_default();
        (rows.max(r), cols.max(c))
    }

    fn row_hidden(&self, sheet: u32, row: u32) -> bool {
        self.store.row_hidden(sheet, row)
    }

    fn row_filtered(&self, sheet: u32, row: u32) -> bool {
        self.store.row_filtered(sheet, row)
    }

    fn formula_text(&self, addr: CellAddr) -> Option<String> {
        self.store.formula_text(addr)
    }

    fn defined_name(&self, sheet: Option<u32>, name: &str) -> Option<&Expr> {
        self.store.defined_name(sheet, name)
    }

    fn table(&self, name: &str) -> Option<&TableInfo> {
        self.store.table(name)
    }

    fn table_at(&self, cell: CellAddr) -> Option<&TableInfo> {
        self.store.table_at(cell)
    }
}

#[derive(Clone, Debug, Default)]
pub struct DependencyGraph {
    nodes: HashMap<CellAddr, Node>,
    /// Formulas by the single cells they read.
    by_cell: HashMap<CellAddr, Set<CellAddr>>,
    /// Formulas by the larger areas they read.
    by_area: HashMap<Area, Set<CellAddr>>,
    areas: AreaIndex,
    volatile: BTreeSet<CellAddr>,
    /// How many formulas may spill.
    spilling: usize,
    spills: Spills,
    /// Areas whose array went away with its formula since the last
    /// recalculation.
    freed: Vec<Area>,
    /// Formulas never calculated whose effects are not known until then.
    pending: BTreeSet<CellAddr>,
    /// Numbers for the names of tables, in lower case, and for names that
    /// may become tables. Number 0 is a table left unnamed.
    table_ids: HashMap<String, u32>,
    by_table: HashMap<TableUse, BTreeSet<CellAddr>>,
}

impl Formulas for DependencyGraph {
    fn is_subtotal(&self, cell: CellAddr) -> bool {
        self.nodes.get(&cell).is_some_and(|n| n.flags.subtotal)
    }

    fn spill(&self, cell: CellAddr) -> Option<Area> {
        if let Some(claim) = self.spills.claims.get(&cell) {
            return claim.is_filled().then_some(claim.area);
        }
        // A formula that happens to return one value.
        let node = self.nodes.get(&cell)?;
        node.flags.dynamic.then(|| Area::cell(cell))
    }

    fn text(&self, cell: CellAddr) -> Option<String> {
        self.nodes.get(&cell).map(|n| format!("={}", n.expr))
    }
}

/// Finds the areas a formula reads.
struct Collector<'a> {
    cell: CellAddr,
    sheet_index: &'a dyn Fn(&str) -> Option<u32>,
    names: Option<&'a dyn CellSource>,
    /// Definitions gone through already, so names in a circle end.
    seen: Vec<&'a Expr>,
    in_name: bool,
    areas: Vec<Area>,
    /// Cells of which only the formula matters.
    asked: Vec<Area>,
    flags: Flags,
    tables: Vec<(String, bool)>,
}

impl<'a> Collector<'a> {
    fn use_table(&mut self, r: &TableRef) {
        let own_row = r.rows == TableRows::ThisRow;
        let table = self.names.and_then(|s| find_table(s, r, self.cell));
        let name = table.map(|t| &t.name).or(r.table.as_ref());
        let name = name.map(|n| n.to_lowercase()).unwrap_or_default();
        self.tables.push((name, own_row));
    }

    fn area(&self, e: &Expr) -> Option<Area> {
        match e {
            Expr::Ref(r) if self.in_name => {
                let moved = Reference {
                    sheet: r.sheet.clone(),
                    target: relative_to(r.target, self.cell),
                };
                moved.area(self.cell.sheet, self.sheet_index)
            }
            Expr::Ref(r) => r.area(self.cell.sheet, self.sheet_index),
            Expr::Table(r) => {
                let table = find_table(self.names?, r, self.cell)?;
                table.resolve(r, self.cell).ok()
            }
            Expr::Paren(inner) => self.area(inner),
            _ => None,
        }
    }

    fn name(&mut self, name: &str) {
        self.flags.names = true;
        let Some(source) = self.names else { return };
        let Some(definition) = find_name(source, self.cell.sheet, name) else {
            self.areas.extend(source.table(name).map(|t| t.data()));
            self.tables.push((name.to_lowercase(), false));
            return;
        };
        if self.seen.iter().any(|e| std::ptr::eq(*e, definition)) {
            return;
        }
        self.seen.push(definition);
        let outer = std::mem::replace(&mut self.in_name, true);
        // Names defined by other names nest as deep as there are names.
        if self.seen.len() <= MAX_NAMES {
            self.collect(definition);
        }
        self.in_name = outer;
    }

    fn collect(&mut self, e: &Expr) {
        match e {
            Expr::Ref(_) => {
                let area = self.area(e);
                self.areas.extend(area);
            }
            Expr::Name(n) => self.name(n),
            Expr::Table(r) => {
                let area = self.area(e);
                self.areas.extend(area);
                self.use_table(r);
            }
            Expr::Paren(x) | Expr::Unary(_, x) | Expr::Percent(x) => self.collect(x),
            Expr::Binary { first, rest } => {
                self.collect(first);
                for (_, x) in rest {
                    self.collect(x);
                }
            }
            Expr::Range(a, b) => {
                // The range between them is reported when it is calculated.
                self.flags.finds = true;
                self.collect(a);
                self.collect(b);
            }
            Expr::Call { name, args } => {
                self.flags.volatile |= is_volatile(name);
                self.flags.subtotal |= sees_hidden_rows(name);
                if finds_ranges(name) {
                    self.flags.finds = true;
                    // The text given to INDIRECT can be a name.
                    self.flags.names = true;
                }
                if is_data_table(name) {
                    // One out of place reads nothing, not even itself.
                    if let Some(Err(_)) = DataTable::of(e, self.cell) {
                        return;
                    }
                    // Its inputs get other values: only the two lines count.
                    args.iter().skip(2).for_each(|a| self.collect(a));
                    return;
                }
                if !is_supported(name) {
                    self.name(name);
                }
                for (i, a) in args.iter().enumerate() {
                    if let Expr::Table(r) = a {
                        self.use_table(r);
                    }
                    match self.area(a) {
                        Some(area) if asks_formula(name) => self.asked.push(area),
                        Some(_) if uses_position(name, i, args) => {}
                        _ => self.collect(a),
                    }
                }
                // SUMIF sums as many cells as it tests, whatever the size given.
                if sums_resized(name)
                    && let [tested, _, summed] = args.as_slice()
                    && let (Some(tested), Some(summed)) = (self.area(tested), self.area(summed))
                {
                    self.areas
                        .push(resized(summed, tested.rows(), tested.cols()));
                }
            }
            _ => {}
        }
    }
}

impl DependencyGraph {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets or replaces the formula of a cell, which shows one value: a range
    /// where one value is expected is reduced to the formula's row or column.
    /// `sheet_index` finds sheets named in the formula; references to unknown
    /// sheets add no edges.
    pub fn set_formula(
        &mut self,
        cell: CellAddr,
        expr: Expr,
        sheet_index: &dyn Fn(&str) -> Option<u32>,
    ) {
        self.link_formula(cell, expr, sheet_index, None, false);
    }

    /// Like [`DependencyGraph::set_formula`], and follows the defined names
    /// of `source` to the cells they stand for. Call
    /// [`DependencyGraph::names_changed`] when a definition changes.
    pub fn set_formula_with_names(&mut self, cell: CellAddr, expr: Expr, source: &dyn CellSource) {
        let sheets = |name: &str| source.sheet_index(name);
        self.link_formula(cell, expr, &sheets, Some(source), false);
    }

    /// Sets a formula that works on whole arrays and fills the cells below
    /// and to the right with its result, as formulas typed into Excel do. It
    /// is calculated in the next recalculation whatever changed.
    pub fn set_dynamic_formula(&mut self, cell: CellAddr, expr: Expr, source: &dyn CellSource) {
        let sheets = |name: &str| source.sheet_index(name);
        self.link_formula(cell, expr, &sheets, Some(source), true);
    }

    /// Follows all defined names anew after one is added, changed or removed.
    /// Returns the formulas that use names, to be passed to
    /// [`DependencyGraph::recalculate`] as changed.
    pub fn names_changed(&mut self, source: &dyn CellSource) -> Vec<CellAddr> {
        let cells = self.with(|f| f.names);
        self.relink(&cells, source);
        cells
    }

    /// Follows one table anew after it was added (`old` is `None`), changed
    /// or removed (`new` is `None`). Returns formulas to be passed to
    /// [`DependencyGraph::recalculate`] as changed. A table that only grows
    /// or shrinks by some rows leaves those alone that use their own row of
    /// it, which can be one in every row.
    pub fn table_changed(
        &mut self,
        old: Option<&TableInfo>,
        new: Option<&TableInfo>,
        source: &dyn CellSource,
    ) -> Vec<CellAddr> {
        let mut names: Vec<String> = [old, new]
            .into_iter()
            .flatten()
            .map(|t| t.name.to_lowercase())
            .collect();
        names.push(String::new());
        names.dedup();
        // The rows that belong to only one of the two.
        let rows = match (old, new) {
            (Some(a), Some(b)) => {
                let (x, y) = (a.data(), b.data());
                let same = names.len() == 2
                    && a.columns == b.columns
                    && Area { last_row: 0, ..x } == Area { last_row: 0, ..y };
                same.then(|| (x.last_row.min(y.last_row) + 1, x.last_row.max(y.last_row)))
            }
            _ => None,
        };
        let mut cells = BTreeSet::new();
        for name in names {
            let Some(&id) = self.table_ids.get(&name) else {
                continue;
            };
            cells.extend(self.by_table.get(&(id, false)).into_iter().flatten());
            let own_row = self.by_table.get(&(id, true)).into_iter().flatten();
            let changed =
                |c: &&CellAddr| rows.is_none_or(|(first, last)| (first..=last).contains(&c.row));
            cells.extend(own_row.filter(changed));
        }
        let cells: Vec<CellAddr> = cells.into_iter().collect();
        self.relink(&cells, source);
        cells
    }

    fn table_id(&mut self, name: String) -> u32 {
        if name.is_empty() {
            self.table_ids.insert(name, 0);
            return 0;
        }
        let next = self.table_ids.len() as u32 + 1;
        *self.table_ids.entry(name).or_insert(next)
    }

    fn relink(&mut self, cells: &[CellAddr], source: &dyn CellSource) {
        for &cell in cells {
            let Some(node) = self.nodes.get(&cell) else {
                continue;
            };
            let dynamic = node.flags.dynamic;
            if let Some(expr) = self.remove_formula(cell) {
                let sheets = |name: &str| source.sheet_index(name);
                self.link_formula(cell, expr, &sheets, Some(source), dynamic);
            }
        }
    }

    /// Formulas to pass to [`DependencyGraph::recalculate`] as changed after
    /// rows were hidden or shown: those with SUBTOTAL or AGGREGATE.
    pub fn hidden_rows_changed(&self) -> Vec<CellAddr> {
        self.with(|f| f.subtotal)
    }

    fn with(&self, wanted: impl Fn(&Flags) -> bool) -> Vec<CellAddr> {
        let nodes = self.nodes.iter();
        let mut cells: Vec<CellAddr> = nodes
            .filter(|(_, n)| wanted(&n.flags))
            .map(|(c, _)| *c)
            .collect();
        cells.sort();
        cells
    }

    fn link_formula(
        &mut self,
        cell: CellAddr,
        expr: Expr,
        sheet_index: &dyn Fn(&str) -> Option<u32>,
        names: Option<&dyn CellSource>,
        dynamic: bool,
    ) {
        self.remove_formula(cell);
        let mut collector = Collector {
            cell,
            sheet_index,
            names,
            seen: Vec::new(),
            in_name: false,
            areas: Vec::new(),
            asked: Vec::new(),
            flags: Flags::default(),
            tables: Vec::new(),
        };
        collector.collect(&expr);
        let Collector {
            mut areas,
            asked: mut precedents,
            mut flags,
            mut tables,
            ..
        } = collector;
        tables.sort();
        tables.dedup();
        let tables = tables.into_iter().map(|(name, own_row)| {
            let id = self.table_id(name);
            self.by_table.entry((id, own_row)).or_default().insert(cell);
            (id, own_row)
        });
        let tables = tables.collect();
        flags.dynamic = dynamic;
        flags.spills = dynamic && may_be_many(&expr);
        areas.sort();
        areas.dedup();
        precedents.sort();
        precedents.dedup();
        precedents.retain(|a| areas.binary_search(a).is_err());
        let asked = precedents.len();
        precedents.append(&mut areas);
        for a in &precedents {
            self.link(*a, cell);
        }
        if flags.volatile {
            self.volatile.insert(cell);
        }
        self.spilling += usize::from(flags.spills);
        if flags.spills || flags.finds {
            self.pending.insert(cell);
        }
        let node = Node {
            expr,
            asked,
            named: precedents.len(),
            precedents,
            flags,
            tables,
        };
        self.nodes.insert(cell, node);
    }

    /// Removes a cell's formula and returns it.
    pub fn remove_formula(&mut self, cell: CellAddr) -> Option<Expr> {
        let node = self.nodes.remove(&cell)?;
        for a in &node.precedents {
            self.unlink(*a, cell);
        }
        for t in &node.tables {
            if let Some(users) = self.by_table.get_mut(t) {
                users.remove(&cell);
            }
        }
        self.volatile.remove(&cell);
        self.spilling -= usize::from(node.flags.spills);
        self.pending.remove(&cell);
        if let Some(claim) = self.spills.remove(cell)
            && !matches!(claim.state, ClaimState::Blocked)
        {
            self.freed.push(claim.area);
        }
        Some(node.expr)
    }

    pub fn formula(&self, cell: CellAddr) -> Option<&Expr> {
        self.nodes.get(&cell).map(|n| &n.expr)
    }

    pub fn formula_cells(&self) -> impl Iterator<Item = CellAddr> + '_ {
        self.nodes.keys().copied()
    }

    /// The areas a cell's formula reads, those OFFSET and INDIRECT found when
    /// it was last calculated included.
    pub fn precedents(&self, cell: CellAddr) -> &[Area] {
        self.nodes.get(&cell).map_or(&[], |n| &n.precedents)
    }

    /// The areas whose values the formula of a cell uses.
    fn reads(&self, cell: CellAddr) -> &[Area] {
        let node = self.nodes.get(&cell);
        node.map_or(&[], |n| &n.precedents[n.asked..])
    }

    /// Formula cells that read `cell` directly, sorted.
    pub fn dependents(&self, cell: CellAddr) -> Vec<CellAddr> {
        let single = self.by_cell.get(&cell).into_iter();
        let areas = self.areas.holding(cell);
        let sets = single.chain(areas.filter_map(|a| self.by_area.get(&a)));
        let mut out: Vec<CellAddr> = sets.flat_map(Set::iter).collect();
        out.sort();
        out.dedup();
        out
    }

    /// [`Self::dependents`], and those of the cells that an array formula in
    /// `cell` fills.
    pub(crate) fn dependents_of_all(&self, cell: CellAddr) -> Vec<CellAddr> {
        let mut out = self.dependents(cell);
        if let Some(area) = self.spills.filled(cell) {
            self.readers(area, &mut |c| out.push(c));
            out.sort();
            out.dedup();
        }
        out
    }

    /// Takes the values an array formula had before, row by row, without
    /// calculating it. Does nothing unless there are `rows` times `cols`.
    pub fn restore_spill(&mut self, anchor: CellAddr, rows: u32, cols: u32, values: Vec<Value>) {
        let count = u64::from(rows) * u64::from(cols);
        let last = (anchor.row.checked_add(rows), anchor.col.checked_add(cols));
        let (true, (Some(end_row), Some(end_col))) = (count == values.len() as u64, last) else {
            return;
        };
        if count == 0 {
            return;
        }
        let area = Area {
            sheet: anchor.sheet,
            first_row: anchor.row,
            first_col: anchor.col,
            last_row: end_row - 1,
            last_col: end_col - 1,
        };
        self.spills.remove(anchor);
        let state = ClaimState::Filled(Array::from_values(rows, cols, values));
        self.spills.insert(anchor, Claim { area, state });
    }

    /// The cells the array formula in `anchor` fills, itself included.
    /// `None` for formulas with one value and arrays that show `#SPILL!`.
    pub fn spill_area(&self, anchor: CellAddr) -> Option<Area> {
        self.spills.filled(anchor)
    }

    /// The cells a formula that shows `#SPILL!` would fill. The area can
    /// reach past the end of the sheet.
    pub fn blocked_spill(&self, anchor: CellAddr) -> Option<Area> {
        let claim = self.spills.claims.get(&anchor)?;
        matches!(claim.state, ClaimState::Blocked).then_some(claim.area)
    }

    /// The cell with the formula whose array fills `cell`; the formula's own
    /// cell gives itself.
    pub fn spill_anchor(&self, cell: CellAddr) -> Option<CellAddr> {
        self.spills.at(cell).map(|(anchor, _)| anchor)
    }

    /// The value an array formula put into a cell.
    pub fn spilled_value(&self, cell: CellAddr) -> Option<&Value> {
        self.spills.value(cell)
    }

    /// The filled areas that share a cell with `area`, such as the visible
    /// part of a sheet. The formula of each is in its first cell.
    pub fn spills_in(&self, area: Area) -> Vec<Area> {
        let mut out = self.spills.index.touching(area);
        out.retain(|a| self.spills.filled(a.at(0, 0)).is_some());
        out
    }

    fn link(&mut self, a: Area, dependent: CellAddr) {
        if a.count() == 1 {
            self.by_cell
                .entry(a.at(0, 0))
                .or_default()
                .insert(dependent);
            return;
        }
        let set = self.by_area.entry(a).or_default();
        if set.is_empty() {
            self.areas.insert(a);
        }
        set.insert(dependent);
    }

    fn unlink(&mut self, a: Area, dependent: CellAddr) {
        if a.count() == 1 {
            let cell = a.at(0, 0);
            if let Some(set) = self.by_cell.get_mut(&cell) {
                set.remove(&dependent);
                if set.is_empty() {
                    self.by_cell.remove(&cell);
                }
            }
        } else if let Some(set) = self.by_area.get_mut(&a) {
            set.remove(&dependent);
            if set.is_empty() {
                self.by_area.remove(&a);
                self.areas.remove(a);
            }
        }
    }

    /// Replaces the areas a formula found with those of its last calculation.
    /// Returns the ones that are new.
    fn set_found(&mut self, cell: CellAddr, mut found: Vec<Area>) -> Vec<Area> {
        let Some(node) = self.nodes.get_mut(&cell) else {
            return Vec::new();
        };
        found.sort();
        found.dedup();
        // An area only asked about before is read from now on.
        let (known, old) = node.precedents.split_at(node.named);
        let (asked, named) = known.split_at(node.asked);
        found.retain(|a| named.binary_search(a).is_err());
        let old = old.to_vec();
        let kept = |a: &Area| asked.contains(a);
        let gone: Vec<Area> = old
            .iter()
            .filter(|a| found.binary_search(a).is_err() && !kept(a))
            .copied()
            .collect();
        node.precedents.truncate(node.named);
        node.precedents.extend_from_slice(&found);
        for a in gone {
            self.unlink(a, cell);
        }
        found.retain(|a| old.binary_search(a).is_err());
        for a in &found {
            self.link(*a, cell);
        }
        found
    }

    /// Recomputes the formulas that depend on the changed cells, directly or
    /// not, plus volatile formulas and their dependents. A changed cell that
    /// holds a formula is recomputed itself.
    ///
    /// Changed are cells with a new value or formula, or none any more, and
    /// cells that begin or stop to block spilling.
    pub fn recalculate(
        &mut self,
        store: &mut dyn CellStore,
        changed: &[CellAddr],
        options: &RecalcOptions,
    ) -> RecalcReport {
        let mut run = Run::new(options);
        let mut spread = Spread::new(self);
        for &c in changed {
            for a in self.spills.index.holding(c) {
                let anchor = a.at(0, 0);
                if anchor != c {
                    run.disturbed.insert(anchor);
                    spread.add(anchor);
                }
            }
            if self.nodes.contains_key(&c) {
                spread.add(c);
            } else {
                spread.readers_of_cell(c);
            }
        }
        for &a in &self.freed {
            spread.readers_of_area(a);
            for anchor in self.waiting_for(a) {
                run.disturbed.insert(anchor);
                spread.add(anchor);
            }
        }
        for &c in self.volatile.iter().chain(&self.pending) {
            spread.add(c);
        }
        spread.finish();
        let dirty = spread.dirty;
        self.run(store, dirty, run)
    }

    /// Recomputes these formulas but not those that read them, for a workbook
    /// that is calculated by hand.
    pub fn recalculate_only(
        &mut self,
        store: &mut dyn CellStore,
        cells: &[CellAddr],
        options: &RecalcOptions,
    ) -> RecalcReport {
        let mut dirty = Dirty::default();
        for &c in cells.iter().filter(|c| self.nodes.contains_key(c)) {
            dirty.add(c);
        }
        let mut run = Run::new(options);
        run.only = Some(cells.iter().copied().collect());
        self.run(store, dirty, run)
    }

    /// Recomputes every formula.
    pub fn recalculate_all(
        &mut self,
        store: &mut dyn CellStore,
        options: &RecalcOptions,
    ) -> RecalcReport {
        let mut cells: Vec<CellAddr> = self.nodes.keys().copied().collect();
        cells.sort();
        let mut dirty = Dirty::default();
        for c in cells {
            dirty.add(c);
        }
        let mut run = Run::new(options);
        run.disturbed.extend(self.spills.claims.keys());
        self.run(store, dirty, run)
    }

    /// Formulas that want some cell of `area` and did not get it.
    fn waiting_for(&self, area: Area) -> impl Iterator<Item = CellAddr> + '_ {
        let claims = self.spills.index.touching(area).into_iter();
        claims
            .map(|a| a.at(0, 0))
            .filter(|c| self.spills.filled(*c).is_none())
    }

    fn run(&mut self, store: &mut dyn CellStore, mut dirty: Dirty, mut run: Run) -> RecalcReport {
        run.report.spilled = std::mem::take(&mut self.freed);
        self.pending.clear();
        for round in 0.. {
            self.spills.tighten();
            run.cache.clear();
            self.round(store, &dirty, &mut run);
            let again = std::mem::take(&mut run.again);
            let stuck = |c: &CellAddr| run.circles.get(c).is_some_and(|n| *n >= MAX_CIRCLES);
            let may = |c: &CellAddr| run.only.as_ref().is_none_or(|only| only.contains(c));
            let again = again.into_iter().filter(|c| !stuck(c) && may(c));
            let again: Vec<CellAddr> = again.collect();
            if again.is_empty() {
                break;
            }
            if round == MAX_ROUNDS {
                for c in again {
                    self.set_circular(store, c, &mut run);
                }
                break;
            }
            if run.only.is_some() {
                dirty = Dirty::default();
                for c in again {
                    dirty.add(c);
                }
            } else {
                let mut spread = Spread::new(self);
                for c in again {
                    spread.add(c);
                }
                spread.finish();
                dirty = spread.dirty;
            }
            for (c, n) in &run.circles {
                if *n >= MAX_CIRCLES {
                    dirty.leave_out(*c);
                }
            }
        }
        let mut report = run.report;
        if run.repeats {
            // Only the last time counts.
            let mut seen = HashSet::new();
            report.evaluated.reverse();
            report.evaluated.retain(|c| seen.insert(*c));
            report.evaluated.reverse();
        }
        if !run.circular.is_empty() {
            report.evaluated.retain(|c| !run.circular.contains(c));
        }
        report.cycles = run.circular.into_iter().collect();
        report.spilled.sort();
        report.spilled.dedup();
        report
    }

    /// Calculates the dirty cells, each after those it reads.
    fn round(&mut self, store: &mut dyn CellStore, dirty: &Dirty, run: &mut Run) {
        let filled = |c: CellAddr| self.spills.filled(c);
        let spills = |c: CellAddr| self.nodes.get(&c).is_some_and(|n| n.flags.spills);
        // Formulas that may spill come first where nothing else decides, for
        // the readers of cells they are about to fill.
        let (mut roots, others): (Vec<usize>, Vec<usize>) = dirty
            .live()
            .partition(|&i| self.spilling > 0 && spills(dirty.cells[i]));
        roots.extend(others);
        let (order, places) = calculation_order(&dirty.cells, &roots, &|c| self.reads(c), &filled);
        let mut done = vec![false; dirty.cells.len()];
        for step in order {
            match step {
                Step::Cell(i) => {
                    let cell = dirty.cells[i];
                    self.calculate(store, cell, run, &mut |area| {
                        places.any(area, &mut |j| !done[j])
                    });
                    done[i] = true;
                    // Those not done yet come after this one anyway.
                    let ahead = |c: &CellAddr| dirty.position(*c).is_some_and(|j| !done[j]);
                    let mut early = std::mem::take(&mut run.early);
                    early.retain(|c| !ahead(c));
                    run.again.append(&mut early);
                }
                Step::Circle(members) => {
                    let cells: Vec<CellAddr> = members.iter().map(|&i| dirty.cells[i]).collect();
                    for &i in &members {
                        done[i] = true;
                    }
                    // What a formula found or filled last time may be what
                    // closes the circle: forget it and look again.
                    let mut forgot = false;
                    for &c in &cells {
                        if !run.fresh.contains(&c) {
                            forgot |= self.forget(c, run);
                        }
                    }
                    if forgot {
                        run.again.extend(cells);
                    } else {
                        for c in cells {
                            self.set_circular(store, c, run);
                        }
                    }
                }
            }
        }
        let mut early = std::mem::take(&mut run.early);
        run.again.append(&mut early);
    }

    /// Drops what is known only from the last calculation of a formula.
    fn forget(&mut self, cell: CellAddr, run: &mut Run) -> bool {
        let found = self
            .nodes
            .get(&cell)
            .is_some_and(|n| n.precedents.len() > n.named);
        if found {
            self.set_found(cell, Vec::new());
        }
        let claim = self.spills.remove(cell);
        let had = claim.is_some();
        self.vacated(claim, run);
        found || had
    }

    /// Has the readers of an array that is gone calculated again: they read
    /// its values, or were on a circle through them.
    fn vacated(&self, claim: Option<Claim>, run: &mut Run) {
        let Some(claim) = claim.filter(|c| !matches!(c.state, ClaimState::Blocked)) else {
            return;
        };
        if claim.is_filled() {
            run.report.spilled.push(claim.area);
        }
        self.readers(claim.area, &mut |c| run.early.push(c));
        for anchor in self.waiting_for(claim.area) {
            run.disturbed.insert(anchor);
            run.early.push(anchor);
        }
    }

    fn set_circular(&mut self, store: &mut dyn CellStore, cell: CellAddr, run: &mut Run) {
        if let Some(claim) = self.spills.remove(cell) {
            let area = claim.area;
            self.vacated(Some(claim), run);
            // A change in the area can end the circle.
            let state = ClaimState::Circular;
            self.spills.insert(cell, Claim { area, state });
        }
        store.set_value(cell, Value::Number(0.0));
        *run.circles.entry(cell).or_default() += 1;
        run.circular.insert(cell);
    }

    /// Calculates one formula. `waiting` tells if a cell in an area is still
    /// to be calculated in this round.
    fn calculate(
        &mut self,
        store: &mut dyn CellStore,
        cell: CellAddr,
        run: &mut Run,
        waiting: &mut dyn FnMut(&Area) -> bool,
    ) {
        let Some(node) = self.nodes.get(&cell) else {
            return;
        };
        let flags = node.flags;
        let ctx = EvalContext {
            cell,
            now: run.options.now,
            date1904: run.options.date1904,
        };
        // The cells OFFSET and INDIRECT read may not be final yet: such
        // formulas neither use nor fill the cache.
        let cache = (!flags.finds).then_some(&run.cache);
        let state = State::new(&*self, cache);
        let source = Filled {
            store: &*store,
            spills: &self.spills,
        };
        let result = if let Some(table) = DataTable::of(&node.expr, cell) {
            let filled = table.and_then(|t| what_if::fill(self, &t, &source, &ctx));
            filled.map_err(Value::Error)
        } else if flags.dynamic {
            evaluate_spilling(&node.expr, &source, &ctx, &state)
        } else {
            Err(evaluate_cell(&node.expr, &source, &ctx, &state))
        };
        if flags.finds {
            let found = self.set_found(cell, state.found.into_inner());
            if found.iter().any(waiting) {
                run.again.push(cell);
            }
        }
        let value = match result {
            Ok(array) if array.rows() > 1 || array.cols() > 1 => {
                self.spill_array(&*store, cell, array.shown(), run)
            }
            Ok(array) => {
                self.fill_none(cell, run);
                array.shown().get(0, 0).cloned().unwrap_or_default()
            }
            Err(v) => {
                self.fill_none(cell, run);
                v
            }
        };
        store.set_value(cell, value);
        run.evaluated(cell);
    }

    fn fill_none(&mut self, cell: CellAddr, run: &mut Run) {
        if !self.spills.claims.is_empty() {
            let claim = self.spills.remove(cell);
            self.vacated(claim, run);
        }
    }

    /// Fills the cells of an array if nothing is in them. Returns what the
    /// formula's own cell shows.
    fn spill_array(
        &mut self,
        store: &dyn CellStore,
        cell: CellAddr,
        array: Array,
        run: &mut Run,
    ) -> Value {
        let area = Area {
            sheet: cell.sheet,
            first_row: cell.row,
            first_col: cell.col,
            last_row: cell.row + array.rows() - 1,
            last_col: cell.col + array.cols() - 1,
        };
        let old = self.spills.remove(cell);
        let kept = old
            .as_ref()
            .is_some_and(|c| c.is_filled() && c.area == area);
        let clear = kept && !run.disturbed.contains(&cell) || !self.is_blocked(store, cell, area);
        let first = array.get(0, 0).cloned().unwrap_or_default();
        let claim = Claim {
            area,
            state: if clear {
                ClaimState::Filled(array)
            } else {
                ClaimState::Blocked
            },
        };
        self.spills.insert(cell, claim);
        if clear {
            run.report.spilled.push(area);
        }
        if !(kept && clear) {
            self.vacated(old, run);
            if clear {
                self.readers(area, &mut |c| run.early.push(c));
            }
        }
        if clear {
            first
        } else {
            Value::Error(ErrorKind::Spill)
        }
    }

    fn is_blocked(&self, store: &dyn CellStore, anchor: CellAddr, area: Area) -> bool {
        if area.last_row >= MAX_ROWS || area.last_col >= MAX_COLS || area.count() > MAX_ARRAY {
            return true;
        }
        if !self.spills_in(area).is_empty() {
            return true;
        }
        let taken = |c: CellAddr| c != anchor && area.contains(c);
        let few = area.count() <= self.nodes.len() as u64;
        if !few && self.nodes.keys().any(|c| taken(*c)) {
            return true;
        }
        let (rows, cols) = store.used_extent(area.sheet);
        for r in 0..area.rows() {
            for c in 0..area.cols() {
                let at = area.at(r, c);
                if at != anchor
                    && (store.blocks_spill(at)
                        || few && self.nodes.contains_key(&at)
                        || at.row < rows && at.col < cols && store.value(at) != Value::Blank)
                {
                    return true;
                }
            }
        }
        false
    }

    /// Visits the formulas that read any cell of `area`.
    fn readers(&self, area: Area, f: &mut dyn FnMut(CellAddr)) {
        self.single_readers(area, f);
        for a in self.areas.touching(area) {
            if let Some(set) = self.by_area.get(&a) {
                set.iter().for_each(&mut *f);
            }
        }
    }

    /// Visits the formulas that name a cell of `area` on its own.
    fn single_readers(&self, area: Area, f: &mut dyn FnMut(CellAddr)) {
        if area.count() > self.by_cell.len() as u64 {
            let mut cells: Vec<&CellAddr> =
                self.by_cell.keys().filter(|c| area.contains(**c)).collect();
            cells.sort();
            for c in cells {
                self.by_cell[c].iter().for_each(&mut *f);
            }
            return;
        }
        for r in 0..area.rows() {
            for c in 0..area.cols() {
                if let Some(set) = self.by_cell.get(&area.at(r, c)) {
                    set.iter().for_each(&mut *f);
                }
            }
        }
    }
}

/// One recalculation.
struct Run {
    options: RecalcOptions,
    report: RecalcReport,
    /// Arrays whose area has to be looked at again for something in the way.
    disturbed: HashSet<CellAddr>,
    /// The only formulas that may be calculated, if not all.
    only: Option<HashSet<CellAddr>>,
    /// Formulas calculated in this recalculation, for which what they found
    /// and filled is up to date.
    fresh: HashSet<CellAddr>,
    /// Whether some formula was calculated more than once.
    repeats: bool,
    /// Formulas that read cells whose content has just changed.
    early: Vec<CellAddr>,
    /// Formulas for the next round.
    again: Vec<CellAddr>,
    /// How often each cell was found on a circle.
    circles: HashMap<CellAddr, u8>,
    circular: BTreeSet<CellAddr>,
    /// For one round, in which a formula comes after all cells it reads.
    cache: Cache,
}

impl Run {
    fn new(options: &RecalcOptions) -> Self {
        Run {
            options: *options,
            report: RecalcReport::default(),
            disturbed: HashSet::new(),
            only: None,
            fresh: HashSet::new(),
            repeats: false,
            early: Vec::new(),
            again: Vec::new(),
            circles: HashMap::new(),
            circular: BTreeSet::new(),
            cache: Cache::default(),
        }
    }

    fn evaluated(&mut self, cell: CellAddr) {
        self.report.evaluated.push(cell);
        self.repeats |= !self.fresh.insert(cell);
        self.circular.remove(&cell);
    }
}

/// Formula cells to calculate, numbered in discovery order.
#[derive(Default)]
struct Dirty {
    index: HashMap<CellAddr, usize>,
    cells: Vec<CellAddr>,
}

impl Dirty {
    fn add(&mut self, c: CellAddr) {
        let next = self.cells.len();
        if let std::collections::hash_map::Entry::Vacant(e) = self.index.entry(c) {
            e.insert(next);
            self.cells.push(c);
        }
    }

    fn position(&self, c: CellAddr) -> Option<usize> {
        self.index.get(&c).copied()
    }

    fn leave_out(&mut self, c: CellAddr) {
        self.index.remove(&c);
    }

    fn live(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.cells.len()).filter(|i| self.index.contains_key(&self.cells[*i]))
    }
}

/// Finds everything that depends on some cells.
struct Spread<'a> {
    graph: &'a DependencyGraph,
    areas: Once<'a>,
    dirty: Dirty,
    next: usize,
}

impl<'a> Spread<'a> {
    fn new(graph: &'a DependencyGraph) -> Self {
        Spread {
            graph,
            areas: Once::new(&graph.areas),
            dirty: Dirty::default(),
            next: 0,
        }
    }

    fn add(&mut self, c: CellAddr) {
        self.dirty.add(c);
    }

    fn readers_of_cell(&mut self, c: CellAddr) {
        if let Some(set) = self.graph.by_cell.get(&c) {
            set.iter().for_each(|d| self.dirty.add(d));
        }
        let areas = self.areas.holding(c);
        self.readers_through(&areas);
    }

    fn readers_of_area(&mut self, a: Area) {
        let dirty = &mut self.dirty;
        self.graph.single_readers(a, &mut |d| dirty.add(d));
        let areas = self.areas.touching(a);
        self.readers_through(&areas);
    }

    fn readers_through(&mut self, areas: &[Area]) {
        for a in areas {
            if let Some(set) = self.graph.by_area.get(a) {
                set.iter().for_each(|d| self.dirty.add(d));
            }
        }
    }

    fn finish(&mut self) {
        while let Some(&c) = self.dirty.cells.get(self.next) {
            self.next += 1;
            match self.graph.spills.filled(c) {
                Some(a) => self.readers_of_area(a),
                None => self.readers_of_cell(c),
            }
        }
    }
}
