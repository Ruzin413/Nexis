//! Sorts the records into rows and columns and sums them up.

use std::collections::HashMap;

use super::items::{HIDDEN, Items};
use crate::sheet::{CellValue, Pivot, PivotAxis, ShowAs, Summary};

/// The groups of an axis: every group within a group is a node. Node 0 is
/// everything together.
pub(super) struct Tree {
    pub parent: Vec<u32>,
    /// The item of the field at this depth.
    pub rank: Vec<u32>,
    pub children: Vec<Vec<u32>>,
    /// The fields, the outermost first.
    pub fields: Vec<usize>,
}

/// What is known about the records of a cell for one value.
#[derive(Clone, Copy)]
struct State {
    /// Cells with any content.
    any: u64,
    numbers: u64,
    sum: f64,
    min: f64,
    max: f64,
    product: f64,
    /// Mean and sum of squared differences from it.
    mean: f64,
    squares: f64,
    /// The first error among them, in the items of the column.
    error: u32,
}

const START: State = State {
    any: 0,
    numbers: 0,
    sum: 0.0,
    min: f64::INFINITY,
    max: f64::NEG_INFINITY,
    product: 1.0,
    mean: 0.0,
    squares: 0.0,
    error: HIDDEN,
};

impl State {
    fn add(&mut self, n: f64) {
        self.any += 1;
        self.numbers += 1;
        self.sum += n;
        self.min = self.min.min(n);
        self.max = self.max.max(n);
        self.product *= n;
        let delta = n - self.mean;
        self.mean += delta / self.numbers as f64;
        self.squares += delta * (n - self.mean);
    }

    fn merge(&mut self, o: &State) {
        self.any += o.any;
        self.error = self.error.min(o.error);
        if o.numbers == 0 {
            return;
        }
        let (a, b) = (self.numbers as f64, o.numbers as f64);
        let delta = o.mean - self.mean;
        self.numbers += o.numbers;
        self.sum += o.sum;
        self.min = self.min.min(o.min);
        self.max = self.max.max(o.max);
        self.product *= o.product;
        self.mean += delta * b / (a + b);
        self.squares += o.squares + delta * delta * a * b / (a + b);
    }

    /// `None` where there is nothing to sum up.
    fn result(&self, summary: Summary, items: &[CellValue]) -> Option<CellValue> {
        if self.any == 0 {
            return None;
        }
        let count = match summary {
            Summary::Count => Some(self.any),
            Summary::CountNumbers => Some(self.numbers),
            _ => None,
        };
        if let Some(count) = count {
            return Some(CellValue::Number(count as f64));
        }
        if let Some(error) = items.get(self.error as usize) {
            return Some(error.clone());
        }
        let n = self.numbers as f64;
        let any = |x: f64| if self.numbers == 0 { 0.0 } else { x };
        let over = |x: f64, by: f64| if by > 0.0 { x / by } else { f64::NAN };
        let value = match summary {
            Summary::Sum => self.sum,
            Summary::Min => any(self.min),
            Summary::Max => any(self.max),
            Summary::Product => any(self.product),
            Summary::Average => over(self.sum, n),
            Summary::Var => over(self.squares, n - 1.0),
            Summary::VarP => over(self.squares, n),
            Summary::StdDev => over(self.squares, n - 1.0).sqrt(),
            Summary::StdDevP => over(self.squares, n).sqrt(),
            Summary::Count | Summary::CountNumbers => n,
        };
        Some(match value {
            v if v.is_finite() => CellValue::Number(v),
            v if v.is_nan() => CellValue::Error("#DIV/0!".to_owned()),
            _ => CellValue::Error("#NUM!".to_owned()),
        })
    }
}

/// A value in the cache as a sum sees it.
#[derive(Clone, Copy)]
enum Input {
    Blank,
    Number(f64),
    Text,
    Error,
}

impl Tree {
    fn new(axis: &[PivotAxis]) -> Tree {
        let fields = axis.iter().filter_map(|a| match a {
            PivotAxis::Field(f) => Some(*f),
            PivotAxis::Values => None,
        });
        Tree {
            parent: vec![0],
            rank: vec![0],
            children: vec![Vec::new()],
            fields: fields.collect(),
        }
    }

    fn add(&mut self, parent: u32, rank: u32) -> u32 {
        let node = self.parent.len() as u32;
        self.parent.push(parent);
        self.rank.push(rank);
        self.children.push(Vec::new());
        self.children[parent as usize].push(node);
        node
    }

    /// The node and all it is part of, up to node 0.
    fn upwards(&self, node: u32) -> impl Iterator<Item = u32> {
        std::iter::successors(Some(node), |n| (*n > 0).then(|| self.parent[*n as usize]))
    }

    /// The items that lead to `node`, the outermost first.
    pub fn path(&self, node: u32) -> Vec<u32> {
        let up = self.upwards(node).take_while(|n| *n > 0);
        let mut path: Vec<u32> = up.map(|n| self.rank[n as usize]).collect();
        path.reverse();
        path
    }
}

/// Finds the node for each record, field by field.
struct Finder<'a> {
    tree: Tree,
    /// For every field, the values of the records and the items for them.
    fields: Vec<(&'a [u32], &'a [u32])>,
    known: HashMap<(u32, u32), u32>,
}

impl Finder<'_> {
    /// `None` for a record with an item that is left out.
    fn node(&mut self, record: usize) -> Option<u32> {
        let item = |(index, rank): &(&[u32], &[u32])| rank[index[record] as usize];
        if self.fields.iter().any(|f| item(f) == HIDDEN) {
            return None;
        }
        let mut node = 0;
        for f in &self.fields {
            let item = item(f);
            let tree = &mut self.tree;
            let next = self.known.entry((node, item));
            node = *next.or_insert_with(|| tree.add(node, item));
        }
        Some(node)
    }
}

pub(super) struct Results<'a> {
    pivot: &'a Pivot,
    pub rows: Tree,
    pub cols: Tree,
    /// For a row and a column, where its states start.
    cells: HashMap<(u32, u32), u32>,
    states: Vec<State>,
}

/// The column of the cache that holds the values of a field.
fn column(pivot: &Pivot, field: usize) -> Option<usize> {
    let c = pivot.fields.get(field)?.base.unwrap_or(field);
    (c < pivot.cache.columns.len()).then_some(c)
}

impl<'a> Results<'a> {
    pub fn of(pivot: &'a Pivot, items: &HashMap<usize, Items>) -> Results<'a> {
        let cache = &*pivot.cache;
        let lookup = |f: &usize| {
            let index = cache.columns[column(pivot, *f)?].index.as_slice();
            Some((index, items.get(f)?.rank.as_slice()))
        };
        let finder = |axis: &[PivotAxis]| {
            let tree = Tree::new(axis);
            Finder {
                fields: tree.fields.iter().filter_map(lookup).collect(),
                tree,
                known: HashMap::new(),
            }
        };
        let (mut rows, mut cols) = (finder(&pivot.rows), finder(&pivot.cols));
        let filters: Vec<_> = pivot.filters.iter().filter_map(lookup).collect();
        let inputs: Vec<(&[u32], Vec<Input>)> = pivot
            .values
            .iter()
            .filter_map(|v| {
                let column = &cache.columns[column(pivot, v.field)?];
                let input = |v: &CellValue| match v {
                    CellValue::Empty => Input::Blank,
                    CellValue::Number(n) => Input::Number(*n),
                    CellValue::Text(_) | CellValue::Bool(_) => Input::Text,
                    CellValue::Error(_) => Input::Error,
                };
                let list = column.items.iter().map(input).collect();
                Some((column.index.as_slice(), list))
            })
            .collect();

        // The innermost cells first; what is around them adds these up.
        let mut inner: HashMap<(u32, u32), u32> = HashMap::new();
        let mut states: Vec<State> = Vec::new();
        for record in 0..cache.records {
            let kept = |(index, rank): &(&[u32], &[u32])| rank[index[record] as usize] != HIDDEN;
            if !filters.iter().all(kept) {
                continue;
            }
            let (Some(row), Some(col)) = (rows.node(record), cols.node(record)) else {
                continue;
            };
            let at = *inner.entry((row, col)).or_insert_with(|| {
                states.resize(states.len() + inputs.len(), START);
                (states.len() - inputs.len()) as u32
            });
            for (state, (index, list)) in states[at as usize..].iter_mut().zip(&inputs) {
                let item = index[record];
                match list[item as usize] {
                    Input::Blank => {}
                    Input::Number(n) => state.add(n),
                    Input::Text => state.any += 1,
                    Input::Error => {
                        state.any += 1;
                        state.error = state.error.min(item);
                    }
                }
            }
        }

        let count = inputs.len();
        let mut order: Vec<((u32, u32), u32)> = inner.into_iter().collect();
        order.sort_unstable();
        let mut cells: HashMap<(u32, u32), u32> = HashMap::with_capacity(order.len() * 2);
        let mut sums: Vec<State> = Vec::with_capacity(states.len() * 2);
        for ((row, col), from) in order {
            let from = &states[from as usize..from as usize + count];
            for r in rows.tree.upwards(row) {
                for c in cols.tree.upwards(col) {
                    let at = *cells.entry((r, c)).or_insert_with(|| {
                        sums.resize(sums.len() + count, START);
                        (sums.len() - count) as u32
                    });
                    let to = &mut sums[at as usize..at as usize + count];
                    to.iter_mut()
                        .zip(from)
                        .for_each(|(to, from)| to.merge(from));
                }
            }
        }
        let mut results = Results {
            pivot,
            rows: rows.tree,
            cols: cols.tree,
            cells,
            states: sums,
        };
        results.sort(true);
        results.sort(false);
        results
    }

    fn raw(&self, row: u32, col: u32, value: usize) -> Option<CellValue> {
        let v = self.pivot.values.get(value)?;
        let at = *self.cells.get(&(row, col))? as usize;
        let items = &self.pivot.cache.columns[column(self.pivot, v.field)?].items;
        self.states.get(at + value)?.result(v.summary, items)
    }

    /// What a cell shows for a value.
    pub fn get(&self, row: u32, col: u32, value: usize) -> Option<CellValue> {
        let whole = match self.pivot.values.get(value)?.show {
            ShowAs::Value => return self.raw(row, col, value),
            ShowAs::PercentOfTotal => self.raw(0, 0, value),
            ShowAs::PercentOfRow => self.raw(row, 0, value),
            ShowAs::PercentOfColumn => self.raw(0, col, value),
        };
        let part = self.raw(row, col, value).unwrap_or(CellValue::Number(0.0));
        Some(match (part, whole) {
            (CellValue::Error(e), _) | (_, Some(CellValue::Error(e))) => CellValue::Error(e),
            (CellValue::Number(a), Some(CellValue::Number(b))) if b != 0.0 => {
                CellValue::Number(a / b)
            }
            _ => CellValue::Error("#DIV/0!".to_owned()),
        })
    }

    fn sort(&mut self, of_rows: bool) {
        let tree = if of_rows { &self.rows } else { &self.cols };
        let mut children = tree.children.clone();
        let mut depth = vec![0usize; tree.parent.len()];
        for node in 1..depth.len() {
            depth[node] = depth[tree.parent[node] as usize] + 1;
        }
        for (node, list) in children.iter_mut().enumerate() {
            let Some(field) = tree.fields.get(depth[node]) else {
                continue;
            };
            let sort = self.pivot.fields[*field].sort;
            list.sort_by_key(|n| tree.rank[*n as usize]);
            if let Some(value) = sort.by_value {
                let total = |n: &u32| {
                    let (row, col) = if of_rows { (*n, 0) } else { (0, *n) };
                    match self.raw(row, col, value) {
                        Some(CellValue::Number(n)) => n,
                        _ => f64::NEG_INFINITY,
                    }
                };
                list.sort_by(|a, b| match sort.descending {
                    true => total(b).total_cmp(&total(a)),
                    false => total(a).total_cmp(&total(b)),
                });
            } else if sort.descending {
                list.reverse();
            }
        }
        match of_rows {
            true => self.rows.children = children,
            false => self.cols.children = children,
        }
    }
}
