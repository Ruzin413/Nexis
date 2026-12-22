//! Dependency graph and recalculation.
//!
//! Small ranges are stored as one edge per cell. Larger ranges are stored
//! once per column they span (or once per sheet when very wide), so `A:A`
//! costs one entry, not a million. Recalculation finds the dirty cells
//! breadth-first and orders them with an iterative Tarjan pass, so long
//! chains cannot overflow the stack.

use std::collections::HashMap;

use crate::ast::Expr;
use crate::date::DateTime;
use crate::eval::{CellSource, EvalContext, evaluate_cell};
use crate::functions::is_volatile;
use crate::value::{Area, CellAddr, Value};

/// Ranges with at most this many cells get one edge per cell.
const EXPAND_CELLS: u64 = 16;
/// Ranges at most this wide are indexed per column.
const COLUMN_SPLIT: u32 = 16;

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
}

#[derive(Clone, Debug, Default)]
pub struct DependencyGraph {
    nodes: HashMap<CellAddr, Node>,
    by_cell: HashMap<CellAddr, Vec<CellAddr>>,
    by_column: HashMap<(u32, u32), Vec<Span>>,
    wide: HashMap<u32, Vec<(Area, CellAddr)>>,
}

fn static_area(e: &Expr, sheet: u32, sheet_index: &dyn Fn(&str) -> Option<u32>) -> Option<Area> {
    match e {
        Expr::Ref(r) => r.area(sheet, sheet_index),
        Expr::Paren(inner) => static_area(inner, sheet, sheet_index),
        _ => None,
    }
}

fn collect(
    e: &Expr,
    sheet: u32,
    sheet_index: &dyn Fn(&str) -> Option<u32>,
    out: &mut Vec<Area>,
    flags: &mut Flags,
) {
    match e {
        Expr::Ref(r) => out.extend(r.area(sheet, sheet_index)),
        Expr::Paren(x) | Expr::Unary(_, x) | Expr::Percent(x) => {
            collect(x, sheet, sheet_index, out, flags)
        }
        Expr::Binary { first, rest } => {
            collect(first, sheet, sheet_index, out, flags);
            for (_, x) in rest {
                collect(x, sheet, sheet_index, out, flags);
            }
        }
        Expr::Range(a, b) => {
            collect(a, sheet, sheet_index, out, flags);
            collect(b, sheet, sheet_index, out, flags);
            if let (Some(x), Some(y)) = (
                static_area(a, sheet, sheet_index),
                static_area(b, sheet, sheet_index),
            ) && x.sheet == y.sheet
            {
                out.push(Area {
                    sheet: x.sheet,
                    first_row: x.first_row.min(y.first_row),
                    first_col: x.first_col.min(y.first_col),
                    last_row: x.last_row.max(y.last_row),
                    last_col: x.last_col.max(y.last_col),
                });
            }
        }
        Expr::Call { name, args } => {
            flags.volatile |= is_volatile(name);
            flags.subtotal |= name.eq_ignore_ascii_case("SUBTOTAL");
            for a in args {
                collect(a, sheet, sheet_index, out, flags);
            }
        }
        _ => {}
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
        self.remove_formula(cell);
        let mut precedents = Vec::new();
        let mut flags = Flags::default();
        collect(&expr, cell.sheet, sheet_index, &mut precedents, &mut flags);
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
            let value = evaluate_cell(&node.expr, &*store, &ctx, &|c| {
                self.nodes.get(&c).is_some_and(|n| n.flags.subtotal)
            });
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
