//! Data tables: what some formulas would give for each of a list of values,
//! or for each pair out of two lists, in place of one or two cells.
//!
//! A sheet holds one as an array formula in its first result:
//! `TABLE(row input, column input, top line, left line)`. The two lines meet
//! in the corner above and to the left of the results. With one input, the
//! line of the other holds the formulas; with two, the corner does.

use std::collections::{HashMap, HashSet};

use crate::array::{Array, MAX_ARRAY};
use crate::ast::{Expr, RefTarget};
use crate::eval::{CellSource, EvalContext, State, evaluate_cell, evaluate_spilling};
use crate::graph::DependencyGraph;
use crate::tables::TableInfo;
use crate::value::{Area, CellAddr, ErrorKind, Value, column_name};

const NAME: &str = "TABLE";
/// Most formulas that follow from the inputs.
const MAX_BETWEEN: usize = 100_000;

/// The cells of a data table, all on one sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DataTable {
    /// The cells with the results.
    pub area: Area,
    /// The cell the values above the results go into.
    pub row_input: Option<CellAddr>,
    /// The cell the values to the left of the results go into.
    pub col_input: Option<CellAddr>,
}

pub(crate) fn is_data_table(name: &str) -> bool {
    name == NAME
}

impl DataTable {
    /// The formula for the first cell of the results, without `=`. `None` if
    /// there is no room for the values, or no input.
    pub fn formula(&self) -> Option<String> {
        let a = self.area;
        let (row, col) = (a.first_row.checked_sub(1)?, a.first_col.checked_sub(1)?);
        self.row_input.or(self.col_input)?;
        let name = |row: u32, col: u32| format!("{}{}", column_name(col), row + 1);
        let input = |at: Option<CellAddr>| at.map_or(String::new(), |c| name(c.row, c.col));
        let corner = name(row, col);
        Some(format!(
            "{NAME}({},{},{corner}:{},{corner}:{})",
            input(self.row_input),
            input(self.col_input),
            name(row, a.last_col),
            name(a.last_row, col),
        ))
    }

    /// Reads the formula of `cell`. The error is for one whose parts are no
    /// longer where they belong.
    pub fn of(expr: &Expr, cell: CellAddr) -> Option<Result<DataTable, ErrorKind>> {
        match expr {
            Expr::Call { name, args } if is_data_table(name) => {
                Some(Self::read(args, cell).ok_or(ErrorKind::Ref))
            }
            _ => None,
        }
    }

    fn read(args: &[Expr], cell: CellAddr) -> Option<DataTable> {
        let [row_input, col_input, top, left] = args else {
            return None;
        };
        let area = |e: &Expr| match e {
            Expr::Ref(r) if r.sheet.is_none() && r.target != RefTarget::Invalid => {
                r.area(cell.sheet, &|_| None)
            }
            _ => None,
        };
        let input = |e: &Expr| match e {
            Expr::Missing => Some(None),
            e => Some(Some(area(e).filter(|a| a.count() == 1)?.at(0, 0))),
        };
        let (row_input, col_input) = (input(row_input)?, input(col_input)?);
        row_input.or(col_input)?;
        let (top, left) = (area(top)?, area(left)?);
        let corner = CellAddr::new(
            cell.sheet,
            cell.row.checked_sub(1)?,
            cell.col.checked_sub(1)?,
        );
        let fits = top.at(0, 0) == corner
            && left.at(0, 0) == corner
            && top.rows() == 1
            && left.cols() == 1
            && top.cols() > 1
            && left.rows() > 1;
        fits.then_some(DataTable {
            area: Area {
                sheet: cell.sheet,
                first_row: cell.row,
                first_col: cell.col,
                last_row: left.last_row,
                last_col: top.last_col,
            },
            row_input,
            col_input,
        })
    }
}

/// The cells as they would be with other values in some.
struct Other<'a> {
    source: &'a dyn CellSource,
    values: HashMap<CellAddr, Value>,
    arrays: Vec<(Area, Array)>,
    /// What those arrays fill now, with the values of the inputs themselves.
    gone: Vec<Area>,
}

impl CellSource for Other<'_> {
    fn value(&self, at: CellAddr) -> Value {
        if let Some(v) = self.values.get(&at) {
            return v.clone();
        }
        let array = self.arrays.iter().find(|(area, _)| area.contains(at));
        let filled =
            array.and_then(|(area, a)| a.get(at.row - area.first_row, at.col - area.first_col));
        if let Some(v) = filled {
            return v.clone();
        }
        match self.gone.iter().any(|a| a.contains(at)) {
            true => Value::Blank,
            false => self.source.value(at),
        }
    }

    fn sheet_index(&self, name: &str) -> Option<u32> {
        self.source.sheet_index(name)
    }

    fn sheet_count(&self) -> Option<u32> {
        self.source.sheet_count()
    }

    fn used_extent(&self, sheet: u32) -> (u32, u32) {
        // An input may be past the last cell with content.
        let known = self.values.keys().filter(|a| a.sheet == sheet);
        let filled = self.arrays.iter().map(|(area, _)| area);
        let filled = filled.filter(|a| a.sheet == sheet);
        let ends = known.map(|a| (a.row, a.col));
        let ends = ends.chain(filled.map(|a| (a.last_row, a.last_col)));
        ends.fold(
            self.source.used_extent(sheet),
            |(rows, cols), (row, col)| (rows.max(row + 1), cols.max(col + 1)),
        )
    }

    fn row_hidden(&self, sheet: u32, row: u32) -> bool {
        self.source.row_hidden(sheet, row)
    }

    fn row_filtered(&self, sheet: u32, row: u32) -> bool {
        self.source.row_filtered(sheet, row)
    }

    fn formula_text(&self, at: CellAddr) -> Option<String> {
        self.source.formula_text(at)
    }

    fn defined_name(&self, sheet: Option<u32>, name: &str) -> Option<&Expr> {
        self.source.defined_name(sheet, name)
    }

    fn table(&self, name: &str) -> Option<&TableInfo> {
        self.source.table(name)
    }

    fn table_at(&self, cell: CellAddr) -> Option<&TableInfo> {
        self.source.table_at(cell)
    }
}

/// The formulas between `inputs` and `results`, each after those it reads.
/// Formulas on a circle and other data tables are left out.
fn between(
    graph: &DependencyGraph,
    inputs: &[CellAddr],
    results: &[CellAddr],
) -> Result<Vec<CellAddr>, ErrorKind> {
    let mut read_by: HashMap<CellAddr, Vec<CellAddr>> = HashMap::new();
    let mut seen: HashSet<CellAddr> = inputs.iter().copied().collect();
    let mut open = inputs.to_vec();
    while let Some(at) = open.pop() {
        if seen.len() > MAX_BETWEEN {
            return Err(ErrorKind::Num);
        }
        for next in graph.dependents_of_all(at) {
            let formula = graph.formula(next);
            if inputs.contains(&next) || formula.is_none_or(|e| DataTable::of(e, next).is_some()) {
                continue;
            }
            read_by.entry(next).or_default().push(at);
            if seen.insert(next) {
                open.push(next);
            }
        }
    }
    let mut order = Vec::new();
    let mut done: HashSet<CellAddr> = HashSet::new();
    // What was opened, and how many of the cells it reads were looked at.
    let mut open: Vec<(CellAddr, usize)> = Vec::new();
    for result in results.iter().filter(|r| read_by.contains_key(r)) {
        if done.insert(*result) {
            open.push((*result, 0));
        }
        while let Some((at, n)) = open.last_mut() {
            match read_by.get(at).and_then(|reads| reads.get(*n)) {
                Some(next) => {
                    *n += 1;
                    if read_by.contains_key(next) && done.insert(*next) {
                        open.push((*next, 0));
                    }
                }
                None => {
                    order.push(*at);
                    open.pop();
                }
            }
        }
    }
    Ok(order)
}

/// Works out the results of a data table.
pub(crate) fn fill(
    graph: &DependencyGraph,
    table: &DataTable,
    source: &dyn CellSource,
    ctx: &EvalContext,
) -> Result<Array, ErrorKind> {
    let area = table.area;
    let (rows, cols) = (area.rows(), area.cols());
    if area.count() > MAX_ARRAY {
        return Err(ErrorKind::Num);
    }
    let above = |col: u32| CellAddr::new(area.sheet, area.first_row - 1, area.first_col + col);
    let beside = |row: u32| CellAddr::new(area.sheet, area.first_row + row, area.first_col - 1);
    let corner = CellAddr::new(area.sheet, area.first_row - 1, area.first_col - 1);
    let inputs: Vec<CellAddr> = table.row_input.into_iter().chain(table.col_input).collect();
    // One set of values gives one result, a row or a column of them.
    let (results, runs): (Vec<CellAddr>, u32) = match (table.row_input, table.col_input) {
        (Some(_), Some(_)) => (vec![corner], rows * cols),
        (None, _) => ((0..cols).map(above).collect(), rows),
        (_, None) => ((0..rows).map(beside).collect(), cols),
    };
    let order = between(graph, &inputs, &results)?;
    let formulas: Vec<(CellAddr, &Expr, bool)> = order
        .into_iter()
        .filter_map(|at| Some((at, graph.formula(at)?, graph.spill_area(at).is_some())))
        .collect();
    let mut data = vec![Value::Blank; area.count() as usize];
    let mut other = Other {
        source,
        values: HashMap::new(),
        arrays: Vec::new(),
        gone: formulas
            .iter()
            .filter_map(|(at, ..)| graph.spill_area(*at))
            .collect(),
    };
    for run in 0..runs {
        other.values.clear();
        other.arrays.clear();
        let (row, col) = match inputs.len() {
            2 => (run / cols, run % cols),
            _ => (run, run),
        };
        for (input, from) in [
            (table.row_input, above(col)),
            (table.col_input, beside(row)),
        ] {
            if let Some(input) = input {
                other.values.insert(input, source.value(from));
            }
        }
        for (at, expr, fills) in &formulas {
            let ctx = EvalContext { cell: *at, ..*ctx };
            let state = State::new(graph, None);
            let array = match fills {
                true => evaluate_spilling(expr, &other, &ctx, &state).ok(),
                false => None,
            };
            let value = match array {
                Some(a) => {
                    let a = a.shown();
                    let first = a.get(0, 0).cloned().unwrap_or_default();
                    let filled = Area {
                        sheet: at.sheet,
                        first_row: at.row,
                        first_col: at.col,
                        last_row: at.row.saturating_add(a.rows() - 1),
                        last_col: at.col.saturating_add(a.cols() - 1),
                    };
                    other.arrays.push((filled, a));
                    first
                }
                None => evaluate_cell(expr, &other, &ctx, &state),
            };
            other.values.insert(*at, value);
        }
        for (i, at) in results.iter().enumerate() {
            let i = i as u32;
            let (r, c) = match (table.row_input, table.col_input) {
                (Some(_), Some(_)) => (row, col),
                (None, _) => (run, i),
                (_, None) => (i, run),
            };
            data[(r * cols + c) as usize] = other.value(*at);
        }
    }
    Ok(Array::from_values(rows, cols, data))
}
