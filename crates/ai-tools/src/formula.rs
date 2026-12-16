//! Formula checks, evaluation of proposed formulas, and reference rewriting.

use std::collections::HashMap;

use ed_formula::{
    CellAddr, CellSource, DateTime, ErrorKind, EvalContext, Expr, ParseError, StructuralChange,
    Value, apply_structural_change, delete_sheet, evaluate, is_supported, parse, rename_sheet,
};
use ed_model::sheet::{CellRef, CellValue, Workbook};
use ed_model::sheet_ops::{Axis, StructureChange};

use crate::address::{find_sheet, sheet_list};

/// Checks formula text (with or without `=`) and returns it in the form it
/// is stored: without `=`, function names in upper case.
pub fn check_formula(text: &str, workbook: &Workbook) -> Result<String, String> {
    let expr = parse(text).map_err(|ParseError { message, position }| {
        format!("The formula {text} could not be read: {message} at byte {position}.")
    })?;
    check_expr(&expr, text, workbook)?;
    Ok(expr.to_string())
}

fn check_expr(expr: &Expr, text: &str, workbook: &Workbook) -> Result<(), String> {
    match expr {
        Expr::Number(_) | Expr::Text(_) | Expr::Bool(_) | Expr::Error(_) | Expr::Missing => Ok(()),
        Expr::Ref(reference) => match &reference.sheet {
            Some(name) if find_sheet(workbook, name).is_none() => Err(format!(
                "The formula {text} refers to sheet '{name}', which does not exist. The sheets are: {}.",
                sheet_list(workbook)
            )),
            _ => Ok(()),
        },
        Expr::Name(name) => Err(format!(
            "The formula {text} uses the name {name}, which is not defined. Use cell references such as B2:B9, and put text in double quotes."
        )),
        Expr::Paren(inner) | Expr::Unary(_, inner) | Expr::Percent(inner) => {
            check_expr(inner, text, workbook)
        }
        Expr::Binary { first, rest } => {
            check_expr(first, text, workbook)?;
            rest.iter()
                .try_for_each(|(_, e)| check_expr(e, text, workbook))
        }
        Expr::Range(a, b) => {
            check_expr(a, text, workbook)?;
            check_expr(b, text, workbook)
        }
        Expr::Call { name, args } => {
            if !is_supported(name) {
                return Err(format!(
                    "The formula {text} uses the function {name}, which this spreadsheet does not support."
                ));
            }
            args.iter().try_for_each(|e| check_expr(e, text, workbook))
        }
    }
}

pub(crate) fn to_formula_value(value: &CellValue) -> Value {
    match value {
        CellValue::Empty => Value::Blank,
        CellValue::Number(n) => Value::Number(*n),
        CellValue::Text(text) => Value::Text(text.clone()),
        CellValue::Bool(b) => Value::Bool(*b),
        CellValue::Error(text) => {
            Value::Error(ErrorKind::from_literal(text).unwrap_or(ErrorKind::Value))
        }
    }
}

pub(crate) fn to_cell_value(value: Value) -> CellValue {
    match value {
        Value::Blank => CellValue::Empty,
        Value::Number(n) => CellValue::Number(n),
        Value::Text(text) => CellValue::Text(text),
        Value::Bool(b) => CellValue::Bool(b),
        Value::Error(kind) => CellValue::Error(kind.as_str().to_owned()),
    }
}

/// Cell values of a workbook, with cells about to be set laid over it.
pub(crate) struct Source<'a> {
    workbook: &'a Workbook,
    overlay: HashMap<(usize, CellRef), CellValue>,
    extents: Vec<(u32, u32)>,
}

impl<'a> Source<'a> {
    pub fn new(workbook: &'a Workbook) -> Self {
        let extents = workbook
            .sheets
            .iter()
            .map(|sheet| {
                sheet.cells.keys().fold((0, 0), |(rows, cols), at| {
                    (rows.max(at.row + 1), cols.max(at.col + 1))
                })
            })
            .collect();
        Self {
            workbook,
            overlay: HashMap::new(),
            extents,
        }
    }

    pub fn set(&mut self, sheet: usize, at: CellRef, value: CellValue) {
        if let Some(extent) = self.extents.get_mut(sheet) {
            extent.0 = extent.0.max(at.row + 1);
            extent.1 = extent.1.max(at.col + 1);
        }
        self.overlay.insert((sheet, at), value);
    }

    /// Evaluates a checked formula that sits at `at`.
    pub fn evaluate(&self, formula: &str, sheet: usize, at: CellRef, now: DateTime) -> CellValue {
        let Ok(expr) = parse(formula) else {
            return CellValue::Error(ErrorKind::Value.as_str().to_owned());
        };
        let ctx = EvalContext {
            cell: CellAddr::new(sheet as u32, at.row, at.col),
            now,
            date1904: self.workbook.date1904,
        };
        to_cell_value(evaluate(&expr, self, &ctx))
    }
}

impl CellSource for Source<'_> {
    fn value(&self, addr: CellAddr) -> Value {
        let sheet = addr.sheet as usize;
        let at = CellRef {
            row: addr.row,
            col: addr.col,
        };
        if let Some(value) = self.overlay.get(&(sheet, at)) {
            return to_formula_value(value);
        }
        self.workbook
            .sheets
            .get(sheet)
            .and_then(|s| s.cells.get(&at))
            .map_or(Value::Blank, |cell| to_formula_value(&cell.value))
    }

    fn sheet_index(&self, name: &str) -> Option<u32> {
        find_sheet(self.workbook, name).map(|i| i as u32)
    }

    fn used_extent(&self, sheet: u32) -> (u32, u32) {
        self.extents.get(sheet as usize).copied().unwrap_or((0, 0))
    }
}

/// Rewrites formula text after rows, columns or sheets change, for
/// [`ed_model::sheet_ops::SheetOp::rewriting`]. Formulas that do not parse,
/// or whose references are unaffected, are left as they are.
pub fn rewrite_formula(formula: &str, host: &str, change: &StructureChange<'_>) -> Option<String> {
    let before = parse(formula).ok()?;
    let mut expr = before.clone();
    match *change {
        StructureChange::Inserted {
            sheet,
            axis,
            at,
            count,
        } => {
            let change = match axis {
                Axis::Rows => StructuralChange::InsertRows { at, count },
                Axis::Cols => StructuralChange::InsertColumns { at, count },
            };
            apply_structural_change(&mut expr, host, sheet, change);
        }
        StructureChange::Deleted {
            sheet,
            axis,
            at,
            count,
        } => {
            let change = match axis {
                Axis::Rows => StructuralChange::DeleteRows { at, count },
                Axis::Cols => StructuralChange::DeleteColumns { at, count },
            };
            apply_structural_change(&mut expr, host, sheet, change);
        }
        StructureChange::SheetRenamed { old, new } => rename_sheet(&mut expr, old, new),
        StructureChange::SheetRemoved { name } => delete_sheet(&mut expr, name),
    }
    (expr != before).then(|| expr.to_string())
}

#[cfg(test)]
mod tests {
    use ed_model::sheet::{Cell, Sheet};

    use super::*;

    fn workbook() -> Workbook {
        let mut sheet = Sheet {
            name: "Data".to_owned(),
            ..Sheet::default()
        };
        for (row, n) in [(0, 2.0), (1, 3.5), (2, 4.5)] {
            sheet.cells.insert(
                CellRef { row, col: 1 },
                Cell {
                    value: CellValue::Number(n),
                    ..Cell::default()
                },
            );
        }
        Workbook {
            sheets: vec![sheet],
            ..Workbook::default()
        }
    }

    const NOW: DateTime = DateTime {
        year: 2026,
        month: 12,
        day: 16,
        hour: 9,
        minute: 0,
        second: 0,
    };

    #[test]
    fn checks_formulas() {
        let wb = workbook();
        assert_eq!(check_formula("=sum(B1:B3)", &wb).unwrap(), "SUM(B1:B3)");
        assert_eq!(check_formula("Data!B1*2", &wb).unwrap(), "Data!B1*2");
        let unknown = check_formula("=FOOBAR(B1)", &wb).unwrap_err();
        assert!(unknown.contains("FOOBAR"), "{unknown}");
        let sheet = check_formula("=Other!A1", &wb).unwrap_err();
        assert!(
            sheet.contains("'Other'") && sheet.contains("Data"),
            "{sheet}"
        );
        let name = check_formula("=Total*2", &wb).unwrap_err();
        assert!(name.contains("Total"), "{name}");
        let syntax = check_formula("=SUM(B1:B3", &wb).unwrap_err();
        assert!(syntax.contains("could not be read"), "{syntax}");
    }

    #[test]
    fn evaluates_over_pending_cells() {
        let wb = workbook();
        let mut source = Source::new(&wb);
        let at = CellRef { row: 3, col: 1 };
        assert_eq!(
            source.evaluate("SUM(B1:B4)", 0, at, NOW),
            CellValue::Number(10.0)
        );
        source.set(0, CellRef { row: 3, col: 1 }, CellValue::Number(5.0));
        assert_eq!(
            source.evaluate("SUM(B1:B4)", 0, CellRef { row: 4, col: 1 }, NOW),
            CellValue::Number(15.0)
        );
        assert_eq!(
            source.evaluate("1/0", 0, at, NOW),
            CellValue::Error("#DIV/0!".to_owned())
        );
    }

    #[test]
    fn rewrites_references() {
        let inserted = StructureChange::Inserted {
            sheet: "Data",
            axis: Axis::Rows,
            at: 1,
            count: 2,
        };
        assert_eq!(
            rewrite_formula("SUM(B1:B3)", "Data", &inserted).as_deref(),
            Some("SUM(B1:B5)")
        );
        assert_eq!(rewrite_formula("SUM(B1:B3)", "Other", &inserted), None);
        assert_eq!(
            rewrite_formula("Data!C1+1", "Other", &inserted),
            None,
            "row 1 is above the insert"
        );
        let deleted = StructureChange::Deleted {
            sheet: "Data",
            axis: Axis::Cols,
            at: 0,
            count: 1,
        };
        assert_eq!(
            rewrite_formula("B1+A1", "Data", &deleted).as_deref(),
            Some("A1+#REF!")
        );
        let renamed = StructureChange::SheetRenamed {
            old: "Data",
            new: "My Data",
        };
        assert_eq!(
            rewrite_formula("data!B2*2", "Other", &renamed).as_deref(),
            Some("'My Data'!B2*2")
        );
        assert_eq!(rewrite_formula("not a (formula", "Data", &renamed), None);
    }
}
