//! Values of new formulas, whatever order they stand in, and of the formulas
//! of the workbook that depend on what changes.

use std::collections::HashSet;

use ed_formula::{
    CellAddr, CellSource, CellStore, DateTime, DependencyGraph, RecalcOptions, Value,
    is_array_formula_with_names, parse,
};
use ed_model::sheet::{CellRef, CellValue, Workbook};

use crate::formula::{Source, check_formula, to_cell_value};

/// Most formulas of a workbook that are looked through for ones that depend
/// on a change. Beyond that only the new formulas are worked out.
const MAX_FORMULAS: usize = 20_000;

pub(crate) type Place = (usize, CellRef);

impl CellStore for Source<'_> {
    fn set_value(&mut self, addr: CellAddr, value: Value) {
        let at = CellRef {
            row: addr.row,
            col: addr.col,
        };
        self.set(addr.sheet as usize, at, to_cell_value(value));
    }
}

impl Source<'_> {
    /// What a cell shows.
    pub fn shown(&self, at: Place) -> CellValue {
        to_cell_value(self.value(address(at)))
    }
}

#[derive(Debug, Default)]
pub(crate) struct Settled {
    /// Other formulas that now show something else.
    pub others: Vec<(Place, CellValue)>,
    /// Formulas that lead back to themselves.
    pub circular: Vec<Place>,
}

fn address((sheet, at): Place) -> CellAddr {
    CellAddr::new(sheet as u32, at.row, at.col)
}

fn place(a: CellAddr) -> Place {
    let at = CellRef {
        row: a.row,
        col: a.col,
    };
    (a.sheet as usize, at)
}

fn add(graph: &mut DependencyGraph, source: &Source<'_>, at: Place, formula: &str) {
    let Ok(expr) = parse(formula) else { return };
    let cell = address(at);
    if is_array_formula_with_names(&expr, cell, source) {
        graph.set_dynamic_formula(cell, expr, source);
    } else {
        graph.set_formula_with_names(cell, expr, source);
    }
}

/// Works out `formulas`, which were checked, with the new values laid over
/// the workbook in `source`; `changed` are the places of both. The results
/// are in `source` afterwards.
pub(crate) fn settle(
    source: &mut Source<'_>,
    wb: &Workbook,
    formulas: &[(Place, String)],
    changed: &[Place],
    now: DateTime,
) -> Settled {
    let new: HashSet<Place> = changed.iter().copied().collect();
    let old = || {
        let sheets = wb.sheets.iter().enumerate();
        let cells = sheets.flat_map(|(i, s)| s.cells.iter().map(move |(at, c)| ((i, *at), c)));
        cells.filter_map(|(at, c)| Some((at, c.formula.as_deref()?, &c.value)))
    };
    let mut graph = DependencyGraph::new();
    let look = old().take(MAX_FORMULAS + 1).count() <= MAX_FORMULAS;
    if look {
        for (at, formula, _) in old().filter(|(at, ..)| !new.contains(at)) {
            // One this app cannot work out keeps the value the file has.
            if check_formula(formula, wb).is_ok() {
                add(&mut graph, source, at, formula);
            }
        }
    }
    for (at, formula) in formulas {
        add(&mut graph, source, *at, formula);
    }
    let options = RecalcOptions {
        now,
        date1904: wb.date1904,
    };
    let changed: Vec<CellAddr> = changed.iter().map(|p| address(*p)).collect();
    let report = graph.recalculate(source, &changed, &options);
    let is_new = |a: &CellAddr| new.contains(&place(*a));
    let mut others: Vec<(Place, CellValue)> = report
        .evaluated
        .iter()
        .chain(&report.cycles)
        .filter(|a| !is_new(a))
        .filter_map(|a| {
            let (sheet, at) = place(*a);
            let was = &wb.sheets.get(sheet)?.cells.get(&at)?.value;
            let now = to_cell_value(source.value(*a));
            (!alike(was, &now)).then_some(((sheet, at), now))
        })
        .collect();
    others.sort_by_key(|(at, _)| *at);
    let circular = report.cycles.iter().map(|a| place(*a)).collect();
    Settled { others, circular }
}

/// Whether a value is the same but for the last digits.
fn alike(a: &CellValue, b: &CellValue) -> bool {
    match (a, b) {
        (CellValue::Number(a), CellValue::Number(b)) => {
            (a - b).abs() <= 1e-9 * a.abs().max(b.abs())
        }
        _ => a == b,
    }
}
