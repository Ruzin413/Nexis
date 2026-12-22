//! Dependency graph and recalculation.
//!
//! Small ranges are stored as one edge per cell. Larger ranges are stored
//! once per column they span (or once per sheet when very wide), so `A:A`
//! costs one entry, not a million. Recalculation finds the dirty cells
//! breadth-first and orders them with an iterative Tarjan pass, so long
//! chains cannot overflow the stack.

use std::collections::HashMap;

use crate::ast::{Expr, Reference};
use crate::date::DateTime;
use crate::eval::{CellSource, EvalContext, State, evaluate_cell, find_name, relative_to};
use crate::functions::{is_supported, is_volatile, resized, sums_resized, uses_position};
use crate::value::{Area, CellAddr, Value};

/// Ranges with at most this many cells get one edge per cell.
const EXPAND_CELLS: u64 = 16;
/// Ranges at most this wide are indexed per column.
const COLUMN_SPLIT: u32 = 16;

/// Most names one formula reaches through each other.
const MAX_NAMES: usize = 200;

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
    /// Cells evaluated, in evaluation order.
    pub evaluated: Vec<CellAddr>,
    /// Cells on a circular reference, sorted. They are set to 0, as Excel
    /// shows them, and not evaluated.
    pub cycles: Vec<CellAddr>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Span {
    first_row: u32,
    last_row: u32,
    dependent: CellAddr,
}

#[derive(Clone, Debug)]
struct Node {
    expr: Expr,
    precedents: Vec<Area>,
    flags: Flags,
}

/// What the functions a formula calls mean for recalculation.
#[derive(Clone, Copy, Debug, Default)]
struct Flags {
    volatile: bool,
    /// Calls SUBTOTAL, so other subtotals leave the cell out.
    subtotal: bool,
    /// Uses defined names, or variables that may be names.
    names: bool,
}

#[derive(Clone, Debug, Default)]
pub struct DependencyGraph {
    nodes: HashMap<CellAddr, Node>,
    by_cell: HashMap<CellAddr, Vec<CellAddr>>,
    by_column: HashMap<(u32, u32), Vec<Span>>,
    wide: HashMap<u32, Vec<(Area, CellAddr)>>,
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
    flags: Flags,
}

impl<'a> Collector<'a> {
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
            Expr::Paren(inner) => self.area(inner),
            _ => None,
        }
    }

    fn name(&mut self, name: &str) {
        self.flags.names = true;
        let Some(source) = self.names else { return };
        let Some(definition) = find_name(source, self.cell.sheet, name) else {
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
            Expr::Paren(x) | Expr::Unary(_, x) | Expr::Percent(x) => self.collect(x),
            Expr::Binary { first, rest } => {
                self.collect(first);
                for (_, x) in rest {
                    self.collect(x);
                }
            }
            Expr::Range(a, b) => {
                // Either side is a cell of one of the areas it names, so the
                // whole range lies between them.
                let start = self.areas.len();
                self.collect(a);
                self.collect(b);
                let mut hulls: Vec<Area> = Vec::new();
                for a in &self.areas[start..] {
                    match hulls.iter_mut().find(|h| h.sheet == a.sheet) {
                        Some(h) => *h = h.hull(a),
                        None => hulls.push(*a),
                    }
                }
                self.areas.extend(hulls);
            }
            Expr::Call { name, args } => {
                self.flags.volatile |= is_volatile(name);
                self.flags.subtotal |= name.eq_ignore_ascii_case("SUBTOTAL");
                if !is_supported(name) {
                    self.name(name);
                }
                for a in args {
                    if !(uses_position(name) && self.area(a).is_some()) {
                        self.collect(a);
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

    /// Sets or replaces the formula of a cell. `sheet_index` finds sheets
    /// named in the formula; references to unknown sheets add no edges.
    pub fn set_formula(
        &mut self,
        cell: CellAddr,
        expr: Expr,
        sheet_index: &dyn Fn(&str) -> Option<u32>,
    ) {
        self.link_formula(cell, expr, sheet_index, None);
    }

    /// Like [`DependencyGraph::set_formula`], and follows the defined names
    /// of `source` to the cells they stand for. Call
    /// [`DependencyGraph::names_changed`] when a definition changes.
    pub fn set_formula_with_names(&mut self, cell: CellAddr, expr: Expr, source: &dyn CellSource) {
        self.link_formula(cell, expr, &|name| source.sheet_index(name), Some(source));
    }

    /// Follows all defined names anew after one is added, changed or removed.
    /// Returns the formulas that use names, to be passed to
    /// [`DependencyGraph::recalculate`] as changed.
    pub fn names_changed(&mut self, source: &dyn CellSource) -> Vec<CellAddr> {
        let mut cells: Vec<CellAddr> = self
            .nodes
            .iter()
            .filter(|(_, n)| n.flags.names)
            .map(|(c, _)| *c)
            .collect();
        cells.sort();
        for &cell in &cells {
            if let Some(expr) = self.remove_formula(cell) {
                self.set_formula_with_names(cell, expr, source);
            }
        }
        cells
    }

    fn link_formula(
        &mut self,
        cell: CellAddr,
        expr: Expr,
        sheet_index: &dyn Fn(&str) -> Option<u32>,
        names: Option<&dyn CellSource>,
    ) {
        self.remove_formula(cell);
        let mut collector = Collector {
            cell,
            sheet_index,
            names,
            seen: Vec::new(),
            in_name: false,
            areas: Vec::new(),
            flags: Flags::default(),
        };
        collector.collect(&expr);
        let Collector {
            areas: mut precedents,
            flags,
            ..
        } = collector;
        precedents.sort();
        precedents.dedup();
        for a in &precedents {
            self.link(*a, cell);
        }
        self.nodes.insert(
            cell,
            Node {
                expr,
                precedents,
                flags,
            },
        );
    }

    /// Removes a cell's formula and returns it.
    pub fn remove_formula(&mut self, cell: CellAddr) -> Option<Expr> {
        let node = self.nodes.remove(&cell)?;
        for a in &node.precedents {
            self.unlink(*a, cell);
        }
        Some(node.expr)
    }

    pub fn formula(&self, cell: CellAddr) -> Option<&Expr> {
        self.nodes.get(&cell).map(|n| &n.expr)
    }

    pub fn formula_cells(&self) -> impl Iterator<Item = CellAddr> + '_ {
        self.nodes.keys().copied()
    }

    /// The areas a cell's formula reads.
    pub fn precedents(&self, cell: CellAddr) -> &[Area] {
        self.nodes.get(&cell).map_or(&[], |n| &n.precedents)
    }

    /// Formula cells that read `cell` directly, sorted.
    pub fn dependents(&self, cell: CellAddr) -> Vec<CellAddr> {
        let mut out = Vec::new();
        self.push_dependents(cell, &mut out);
        out.sort();
        out.dedup();
        out
    }

    fn link(&mut self, a: Area, dependent: CellAddr) {
        let cells = u64::from(a.rows()) * u64::from(a.cols());
        if cells <= EXPAND_CELLS {
            for r in 0..a.rows() {
                for c in 0..a.cols() {
                    self.by_cell.entry(a.at(r, c)).or_default().push(dependent);
                }
            }
        } else if a.cols() <= COLUMN_SPLIT {
            for col in a.first_col..=a.last_col {
                self.by_column
                    .entry((a.sheet, col))
                    .or_default()
                    .push(Span {
                        first_row: a.first_row,
                        last_row: a.last_row,
                        dependent,
                    });
            }
        } else {
            self.wide.entry(a.sheet).or_default().push((a, dependent));
        }
    }

    fn unlink(&mut self, a: Area, dependent: CellAddr) {
        let cells = u64::from(a.rows()) * u64::from(a.cols());
        if cells <= EXPAND_CELLS {
            for r in 0..a.rows() {
                let key_cells = (0..a.cols()).map(|c| a.at(r, c));
                for key in key_cells {
                    if let Some(list) = self.by_cell.get_mut(&key) {
                        list.retain(|d| *d != dependent);
                        if list.is_empty() {
                            self.by_cell.remove(&key);
                        }
                    }
                }
            }
        } else if a.cols() <= COLUMN_SPLIT {
            for col in a.first_col..=a.last_col {
                let key = (a.sheet, col);
                if let Some(list) = self.by_column.get_mut(&key) {
                    list.retain(|s| s.dependent != dependent);
                    if list.is_empty() {
                        self.by_column.remove(&key);
                    }
                }
            }
        } else if let Some(list) = self.wide.get_mut(&a.sheet) {
            list.retain(|(_, d)| *d != dependent);
            if list.is_empty() {
                self.wide.remove(&a.sheet);
            }
        }
    }

    fn push_dependents(&self, cell: CellAddr, out: &mut Vec<CellAddr>) {
        if let Some(list) = self.by_cell.get(&cell) {
            out.extend_from_slice(list);
        }
        if let Some(list) = self.by_column.get(&(cell.sheet, cell.col)) {
            out.extend(
                list.iter()
                    .filter(|s| (s.first_row..=s.last_row).contains(&cell.row))
                    .map(|s| s.dependent),
            );
        }
        if let Some(list) = self.wide.get(&cell.sheet) {
            out.extend(
                list.iter()
                    .filter(|(a, _)| a.contains(cell))
                    .map(|(_, d)| *d),
            );
        }
    }

    /// Recomputes the formulas that depend on the changed cells, directly or
    /// not, plus volatile formulas and their dependents. A changed cell that
    /// holds a formula is recomputed itself.
    pub fn recalculate(
        &self,
        store: &mut dyn CellStore,
        changed: &[CellAddr],
        options: &RecalcOptions,
    ) -> RecalcReport {
        let mut dirty = Dirty::default();
        for &c in changed {
            if self.nodes.contains_key(&c) {
                dirty.add(c);
            } else {
                let mut deps = Vec::new();
                self.push_dependents(c, &mut deps);
                for d in deps {
                    dirty.add(d);
                }
            }
        }
        for (c, n) in &self.nodes {
            if n.flags.volatile {
                dirty.add(*c);
            }
        }
        self.run(store, dirty, options)
    }

    /// Recomputes every formula.
    pub fn recalculate_all(
        &self,
        store: &mut dyn CellStore,
        options: &RecalcOptions,
    ) -> RecalcReport {
        let mut dirty = Dirty::default();
        let mut cells: Vec<CellAddr> = self.nodes.keys().copied().collect();
        cells.sort();
        for c in cells {
            dirty.add(c);
        }
        self.run(store, dirty, options)
    }

    fn run(
        &self,
        store: &mut dyn CellStore,
        mut dirty: Dirty,
        options: &RecalcOptions,
    ) -> RecalcReport {
        let mut scratch = Vec::new();
        let mut next = 0;
        while next < dirty.cells.len() {
            scratch.clear();
            self.push_dependents(dirty.cells[next], &mut scratch);
            for &d in &scratch {
                let j = dirty.add(d);
                dirty.edges[next].push(j);
            }
            next += 1;
        }
        let mut report = RecalcReport::default();
        for component in strongly_connected(&dirty.edges).iter().rev() {
            let i = component[0];
            if component.len() > 1 || dirty.edges[i].contains(&i) {
                for &j in component {
                    store.set_value(dirty.cells[j], Value::Number(0.0));
                    report.cycles.push(dirty.cells[j]);
                }
                continue;
            }
            let cell = dirty.cells[i];
            let Some(node) = self.nodes.get(&cell) else {
                continue;
            };
            let ctx = EvalContext {
                cell,
                now: options.now,
                date1904: options.date1904,
            };
            let subtotal = |c| self.nodes.get(&c).is_some_and(|n| n.flags.subtotal);
            let state = State::new(&subtotal, &|_| None);
            let value = evaluate_cell(&node.expr, &*store, &ctx, &state);
            store.set_value(cell, value);
            report.evaluated.push(cell);
        }
        report.cycles.sort();
        report
    }
}

/// Dirty formula cells, numbered in discovery order, with edges from each
/// cell to the dirty cells that read it.
#[derive(Default)]
struct Dirty {
    index: HashMap<CellAddr, usize>,
    cells: Vec<CellAddr>,
    edges: Vec<Vec<usize>>,
}

impl Dirty {
    fn add(&mut self, c: CellAddr) -> usize {
        if let Some(&i) = self.index.get(&c) {
            return i;
        }
        let i = self.cells.len();
        self.index.insert(c, i);
        self.cells.push(c);
        self.edges.push(Vec::new());
        i
    }
}

/// Tarjan's algorithm without recursion. Components come out with every
/// component reachable from one listed before it.
fn strongly_connected(edges: &[Vec<usize>]) -> Vec<Vec<usize>> {
    const UNSEEN: usize = usize::MAX;
    let n = edges.len();
    let mut index = vec![UNSEEN; n];
    let mut low = vec![0; n];
    let mut on_stack = vec![false; n];
    let mut stack = Vec::new();
    let mut calls: Vec<(usize, usize)> = Vec::new();
    let mut counter = 0;
    let mut out = Vec::new();
    for root in 0..n {
        if index[root] != UNSEEN {
            continue;
        }
        index[root] = counter;
        low[root] = counter;
        counter += 1;
        stack.push(root);
        on_stack[root] = true;
        calls.push((root, 0));
        while let Some(top) = calls.last_mut() {
            let v = top.0;
            if let Some(&w) = edges[v].get(top.1) {
                top.1 += 1;
                if index[w] == UNSEEN {
                    index[w] = counter;
                    low[w] = counter;
                    counter += 1;
                    stack.push(w);
                    on_stack[w] = true;
                    calls.push((w, 0));
                } else if on_stack[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            calls.pop();
            if let Some(&(u, _)) = calls.last() {
                low[u] = low[u].min(low[v]);
            }
            if low[v] == index[v] {
                let mut component = Vec::new();
                while let Some(w) = stack.pop() {
                    on_stack[w] = false;
                    component.push(w);
                    if w == v {
                        break;
                    }
                }
                out.push(component);
            }
        }
    }
    out
}
