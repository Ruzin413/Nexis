//! Data tables. The file marks the first result with the area and the cells
//! that get other values; the model has the formula `TABLE(…)` there.

use ed_formula::{Area, CellAddr, DataTable, parse};
use ed_model::sheet::{Cell, CellRange, CellRef};
use quick_xml::events::BytesStart;

use crate::parts::is_true;
use crate::sheet::attr;
use crate::{Error, refs};

/// The formula of the `<f t="dataTable">` that covers `range`.
pub(crate) fn read(
    e: &BytesStart<'_>,
    range: Option<CellRange>,
    part: &str,
) -> Result<Option<String>, Error> {
    let input = |name: &str| -> Result<Option<CellAddr>, Error> {
        let cell = attr(e, name, part)?.and_then(|v| refs::parse_cell(&v));
        Ok(cell.map(|c| CellAddr::new(0, c.row, c.col)))
    };
    let flag = |name: &str| Ok::<bool, Error>(is_true(attr(e, name, part)?.as_deref()));
    let (first, second) = (input("r1")?, input("r2")?);
    let inputs = match (flag("dt2D")?, flag("dtr")?) {
        (true, _) => first.zip(second).map(|(r, c)| (Some(r), Some(c))),
        (false, true) => first.map(|r| (Some(r), None)),
        (false, false) => first.map(|c| (None, Some(c))),
    };
    let (Some(range), Some((row_input, col_input))) = (range, inputs) else {
        return Ok(None);
    };
    let table = DataTable {
        area: Area {
            sheet: 0,
            first_row: range.top,
            first_col: range.left,
            last_row: range.bottom,
            last_col: range.right,
        },
        row_input,
        col_input,
    };
    Ok(table.formula())
}

/// The attributes of `<f>` for a cell with the formula of a data table:
/// `Some(None)` for one that shows no results, which files cannot say.
pub(crate) fn written(formula: &str, cell: &Cell, at: CellRef) -> Option<Option<String>> {
    let starts = |f: &str| {
        f.trim_start()
            .get(..5)
            .is_some_and(|s| s.eq_ignore_ascii_case("TABLE"))
    };
    if !starts(formula) {
        return None;
    }
    let table = DataTable::of(&parse(formula).ok()?, CellAddr::new(0, at.row, at.col))?;
    let fits = |t: &DataTable| {
        let size = cell.spill.as_ref().map_or((1, 1), |s| (s.rows, s.cols));
        size == (t.area.rows(), t.area.cols())
    };
    let Some(t) = table.ok().filter(fits) else {
        return Some(None);
    };
    let name = |c: CellAddr| {
        refs::cell_name(CellRef {
            row: c.row,
            col: c.col,
        })
    };
    let (first, last) = (
        name(t.area.at(0, 0)),
        name(t.area.at(t.area.rows() - 1, t.area.cols() - 1)),
    );
    let inputs = match (t.row_input, t.col_input) {
        (Some(r), Some(c)) => format!("dt2D=\"1\" dtr=\"1\" r1=\"{}\" r2=\"{}\"", name(r), name(c)),
        (Some(r), None) => format!("dt2D=\"0\" dtr=\"1\" r1=\"{}\"", name(r)),
        (None, Some(c)) => format!("dt2D=\"0\" dtr=\"0\" r1=\"{}\"", name(c)),
        (None, None) => return Some(None),
    };
    Some(Some(format!(
        "t=\"dataTable\" ref=\"{first}:{last}\" {inputs}"
    )))
}
