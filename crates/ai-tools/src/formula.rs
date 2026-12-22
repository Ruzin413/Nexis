//! Formula checks, evaluation of proposed formulas, and reference rewriting.

use std::collections::HashMap;

use ed_formula::{
    Area, CellAddr, CellSource, DateTime, ErrorKind, EvalContext, Expr, ParseError,
    StructuralChange, TableInfo, Value, apply_structural_change, delete_sheet, delete_table,
    delete_table_columns, evaluate, evaluate_array, is_array_formula_with_names, is_supported,
    parse, rename_sheet, rename_table, rename_table_column, shift_relative,
};
use ed_model::sheet::{CellRef, CellValue, Table, Workbook, same_name};
use ed_model::sheet_ops::{Axis, StructureChange, TableChange};

use crate::address::{find_sheet, sheet_list};

/// Checks formula text (with or without `=`) and returns it in the form it
/// is stored: without `=`, function names in upper case.
pub fn check_formula(text: &str, workbook: &Workbook) -> Result<String, String> {
    let expr = parse(text).map_err(|ParseError { message, position }| {
        format!("The formula {text} could not be read: {message} at byte {position}.")
    })?;
    let mut check = Check {
        text,
        workbook,
        variables: Vec::new(),
    };
    check.expr(&expr)?;
    Ok(expr.to_string())
}

/// A table as the formula engine knows it.
fn table_info(sheet: usize, t: &Table) -> TableInfo {
    TableInfo {
        name: t.name.clone(),
        area: Area {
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

struct Check<'a> {
    text: &'a str,
    workbook: &'a Workbook,
    /// The variables of LET and LAMBDA known at the place that is checked.
    variables: Vec<&'a str>,
}

impl<'a> Check<'a> {
    fn expr(&mut self, expr: &'a Expr) -> Result<(), String> {
        let text = self.text;
        match expr {
            Expr::Number(_) | Expr::Text(_) | Expr::Bool(_) | Expr::Error(_) | Expr::Missing => {
                Ok(())
            }
            Expr::Ref(reference) => match &reference.sheet {
                Some(name) => self.sheet(name).map(|_| ()),
                None => Ok(()),
            },
            Expr::Name(name) if self.is_known(name)? => Ok(()),
            Expr::Name(name) => Err(format!(
                "The formula {text} uses the name {name}, which is not defined. {}Use cell references such as B2:B9, and put text in double quotes.",
                self.names()
            )),
            Expr::Table(r) => {
                let Some(name) = &r.table else {
                    return Err(format!(
                        "The formula {text} leaves out the name of the table in {expr}. Write it in front, as in Sales[@Amount]."
                    ));
                };
                let Some((_, table)) = self.workbook.table(name) else {
                    return Err(format!(
                        "The formula {text} uses the table {name}, which does not exist. {}",
                        self.names()
                    ));
                };
                let columns = r
                    .columns
                    .iter()
                    .flat_map(|c| [Some(&c.first), c.last.as_ref()]);
                for name in columns.flatten() {
                    if !table.columns.iter().any(|c| same_name(&c.name, name)) {
                        let all: Vec<&str> =
                            table.columns.iter().map(|c| c.name.as_str()).collect();
                        return Err(format!(
                            "The formula {text} uses the column {name}, which the table {} does not have. Its columns are: {}.",
                            table.name,
                            all.join(", ")
                        ));
                    }
                }
                Ok(())
            }
            Expr::Paren(inner) | Expr::Unary(_, inner) | Expr::Percent(inner) => self.expr(inner),
            Expr::Binary { first, rest } => {
                self.expr(first)?;
                rest.iter().try_for_each(|(_, e)| self.expr(e))
            }
            Expr::Range(a, b) => {
                self.expr(a)?;
                self.expr(b)
            }
            Expr::Call { name, args } => {
                if !is_supported(name) && !self.is_known(name)? {
                    return Err(format!(
                        "The formula {text} uses the function {name}, which this spreadsheet does not support."
                    ));
                }
                let outside = self.variables.len();
                match name.as_str() {
                    "LET" => {
                        let (pairs, result) = args.as_chunks::<2>();
                        for [name, value] in pairs {
                            self.expr(value)?;
                            self.declare(name)?;
                        }
                        result.iter().try_for_each(|e| self.expr(e))?;
                    }
                    "LAMBDA" => {
                        if let Some((body, names)) = args.split_last() {
                            names.iter().try_for_each(|n| self.declare(n))?;
                            self.expr(body)?;
                        }
                    }
                    _ => args.iter().try_for_each(|e| self.expr(e))?,
                }
                self.variables.truncate(outside);
                Ok(())
            }
        }
    }

    fn declare(&mut self, name: &'a Expr) -> Result<(), String> {
        match name {
            Expr::Name(name) if !name.contains('!') => {
                self.variables.push(name);
                Ok(())
            }
            _ => Err(format!(
                "In the formula {}, LET and LAMBDA need a name in place of {name}. A name cannot look like a cell address.",
                self.text
            )),
        }
    }

    fn sheet(&self, name: &str) -> Result<usize, String> {
        find_sheet(self.workbook, name).ok_or_else(|| {
            format!(
                "The formula {} refers to sheet '{name}', which does not exist. The sheets are: {}.",
                self.text,
                sheet_list(self.workbook)
            )
        })
    }

    /// Whether a name is a variable of the formula or defined in the workbook.
    fn is_known(&self, name: &str) -> Result<bool, String> {
        let same = |other: &str| other.to_lowercase() == name.to_lowercase();
        if self.variables.iter().any(|v| same(v)) {
            return Ok(true);
        }
        let (sheet, name) = match name.rsplit_once('!') {
            Some((sheet, name)) => {
                let plain = sheet.strip_prefix('\'').and_then(|s| s.strip_suffix('\''));
                let sheet = plain.map_or(sheet.to_owned(), |s| s.replace("''", "'"));
                (Some(self.sheet(&sheet)?), name)
            }
            None => (None, name),
        };
        if sheet.is_none() && self.workbook.table(name).is_some() {
            return Ok(true);
        }
        let lower = name.to_lowercase();
        Ok(self.workbook.names.iter().any(|n| {
            // A name of another sheet needs that sheet in front.
            (n.sheet.is_none() || sheet.is_none() || n.sheet == sheet)
                && n.name.to_lowercase() == lower
        }))
    }

    fn names(&self) -> String {
        let names = self.workbook.names.iter().filter(|n| !n.hidden);
        let tables = self.workbook.tables().map(|(_, t)| &t.name);
        let names = names.map(|n| &n.name).chain(tables);
        let names: Vec<&str> = names.take(30).map(String::as_str).collect();
        match names.as_slice() {
            [] => String::new(),
            names => format!("The defined names and tables are: {}. ", names.join(", ")),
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
    /// The defined names by sheet and name in lower case.
    names: HashMap<(Option<u32>, String), Expr>,
    tables: Vec<TableInfo>,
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
        let names = workbook.names.iter().filter_map(|n| {
            let key = (n.sheet.map(|s| s as u32), n.name.to_lowercase());
            Some((key, parse(&n.formula).ok()?))
        });
        Self {
            workbook,
            overlay: HashMap::new(),
            extents,
            names: names.collect(),
            tables: workbook.tables().map(|(i, t)| table_info(i, t)).collect(),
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
        let value = if is_array_formula_with_names(&expr, ctx.cell, self) {
            let array = evaluate_array(&expr, self, &ctx);
            array.get(0, 0).cloned().unwrap_or_default()
        } else {
            evaluate(&expr, self, &ctx)
        };
        to_cell_value(value)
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

    fn defined_name(&self, sheet: Option<u32>, name: &str) -> Option<&Expr> {
        self.names.get(&(sheet, name.to_lowercase()))
    }

    fn table(&self, name: &str) -> Option<&TableInfo> {
        self.tables.iter().find(|t| same_name(&t.name, name))
    }

    fn table_at(&self, cell: CellAddr) -> Option<&TableInfo> {
        self.tables.iter().find(|t| t.area.contains(cell))
    }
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

/// Rewrites formula text after rows, columns or sheets change, for
/// [`ed_model::sheet_ops::SheetOp::rewriting`]. Formulas that do not parse,
/// or whose references are unaffected, are left as they are.
pub fn rewrite_formula(formula: &str, host: &str, change: &StructureChange<'_>) -> Option<String> {
    if let StructureChange::Tables(changes) = change
        && !TableChange::any_in(changes, formula)
    {
        return None;
    }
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
        StructureChange::Tables(changes) => follow_tables(&mut expr, changes),
        StructureChange::Copied { rows, cols } => shift_relative(&mut expr, rows, cols),
    }
    (expr != before).then(|| expr.to_string())
}

#[cfg(test)]
mod tests {
    use ed_model::sheet::{Cell, DefinedName, Sheet, TableColumn};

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

    fn column(id: u32, name: &str) -> TableColumn {
        TableColumn {
            id,
            name: name.to_owned(),
            ..TableColumn::default()
        }
    }

    #[test]
    fn names_and_variables_are_allowed() {
        let mut wb = workbook();
        wb.names = vec![
            DefinedName {
                name: "Rate".to_owned(),
                formula: "Data!$B$1".to_owned(),
                ..DefinedName::default()
            },
            DefinedName {
                name: "कर".to_owned(),
                sheet: Some(0),
                formula: "LAMBDA(x,x*10)".to_owned(),
                ..DefinedName::default()
            },
        ];
        wb.sheets[0].tables = vec![Table {
            id: 1,
            name: "Sales".to_owned(),
            range: ed_model::sheet::CellRange {
                top: 0,
                left: 0,
                bottom: 2,
                right: 1,
            },
            header: true,
            columns: vec![column(1, "Region"), column(2, "Amount")],
            ..Table::default()
        }];
        for good in [
            "=RATE*2",
            "=Data!Rate+1",
            "=कर(3)",
            "=LET(x,B1,y,x+1,x*y)",
            "=MAP(B1:B3,LAMBDA(v,LET(w,v*2,w+Rate)))",
            "=LET(f,LAMBDA(a,a+1),f(B1))",
            "=SUM(FILTER(B1:B3,B1:B3>2))",
            "=XIRR(B1:B3,B1:B3)",
            "=SUM(B1#)+@B1:B3",
            "=SUM({1,2;3,4})",
            "=SUM(sales[amount])+ROWS(Sales)",
            "=Sales[@Amount]*2",
        ] {
            assert!(
                check_formula(good, &wb).is_ok(),
                "{:?}",
                check_formula(good, &wb)
            );
        }
        for (bad, why) in [
            ("=LET(x,y,x)", "y"),
            ("=LET(x,1,x)+x", "name x"),
            ("=LET(A1,2,A1)", "cell address"),
            ("=Total(3)", "TOTAL"),
            ("=Totals", "Rate, कर"),
            ("=Other!Rate", "Other"),
            ("=SUM(Sales[Nope])", "Region, Amount"),
            ("=SUM(Nope[Amount])", "the table Nope"),
            ("=[@Amount]", "Sales[@Amount]"),
        ] {
            let error = check_formula(bad, &wb).unwrap_err();
            assert!(error.contains(why), "{bad}: {error}");
        }
        let at = CellRef { row: 5, col: 5 };
        let source = Source::new(&wb);
        assert_eq!(
            source.evaluate("Rate*2", 0, at, NOW),
            CellValue::Number(4.0)
        );
        assert_eq!(
            source.evaluate("कर(3)", 0, at, NOW),
            CellValue::Number(30.0)
        );
        assert_eq!(
            source.evaluate("SUM(B1:B3*2)", 0, at, NOW),
            CellValue::Number(20.0)
        );
        assert_eq!(
            source.evaluate("SUM(Sales[Amount])", 0, at, NOW),
            source.evaluate("SUM(B2:B3)", 0, at, NOW)
        );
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

    /// The operations of the model with the real rewriting of formulas.
    #[test]
    fn formulas_follow_their_table() {
        use ed_model::history::History;
        use ed_model::sheet_ops::{SheetOp, change_table, edit_cells, rename_table};

        let mut wb = Workbook::default();
        for name in ["Data", "Report"] {
            wb.sheets.push(Sheet {
                name: name.to_owned(),
                ..Sheet::default()
            });
        }
        let put = |s: &mut Sheet, row: u32, col: u32, value: CellValue, formula: Option<&str>| {
            let cell = Cell {
                value,
                formula: formula.map(str::to_owned),
                ..Cell::default()
            };
            s.cells.insert(CellRef { row, col }, cell);
        };
        let data = &mut wb.sheets[0];
        for (col, name) in (0..).zip(["Item", "Qty", "Double"]) {
            put(data, 0, col, CellValue::Text(name.to_owned()), None);
        }
        for row in 1..3 {
            let number = CellValue::Number(f64::from(row));
            put(data, row, 1, number.clone(), None);
            put(data, row, 2, number, Some("Sales[@Qty]*2"));
        }
        let mut t = Table {
            id: 1,
            name: "Sales".to_owned(),
            range: ed_model::sheet::CellRange {
                top: 0,
                left: 0,
                bottom: 2,
                right: 2,
            },
            header: true,
            columns: vec![column(1, "Item"), column(2, "Qty"), column(3, "Double")],
            ..Table::default()
        };
        t.columns[2].formula = Some("Sales[@Qty]*2".to_owned());
        data.tables = vec![t];
        let sum = "SUM(Sales[Qty])+Data!$B$3";
        put(&mut wb.sheets[1], 0, 0, CellValue::Empty, Some(sum));

        let original = wb.clone();
        let mut history = History::new();
        let formula = |wb: &Workbook, sheet: usize, row, col| {
            let cell = wb.sheets[sheet].cells.get(&CellRef { row, col });
            cell.and_then(|c| c.formula.clone()).unwrap_or_default()
        };
        let mut steps = Vec::new();
        let mut run = |wb: &mut Workbook, ops: &[SheetOp]| {
            history.apply_ops(wb, "edit", ops).unwrap();
            steps.push(wb.clone());
        };

        let op = rename_table(&wb, 0, 1, "बिक्री", rewrite_formula).unwrap();
        run(&mut wb, &[op]);
        assert_eq!(formula(&wb, 1, 0, 0), "SUM(बिक्री[Qty])+Data!$B$3");
        assert_eq!(formula(&wb, 0, 2, 2), "बिक्री[@Qty]*2");

        // Another header typed into its cell.
        let header = Cell {
            value: CellValue::Text("No. [1]".to_owned()),
            ..Cell::default()
        };
        let at = CellRef { row: 0, col: 1 };
        let edit = edit_cells(&wb, 0, vec![(at, Some(header))], rewrite_formula);
        run(&mut wb, &edit.typed);
        assert_eq!(formula(&wb, 1, 0, 0), "SUM(बिक्री[No. '[1']])+Data!$B$3");
        assert_eq!(formula(&wb, 0, 1, 2), "बिक्री[@[No. '[1']]]*2");

        // A row typed below: the table grows and calculates its column.
        let typed = Cell {
            value: CellValue::Number(7.0),
            ..Cell::default()
        };
        let at = CellRef { row: 3, col: 1 };
        let edit = edit_cells(&wb, 0, vec![(at, Some(typed))], rewrite_formula);
        run(&mut wb, &edit.typed);
        run(&mut wb, &edit.auto);
        assert_eq!(wb.sheets[0].tables[0].range.bottom, 3);
        assert_eq!(formula(&wb, 0, 3, 2), "बिक्री[@[No. '[1']]]*2");
        assert_eq!(
            Source::new(&wb).evaluate("SUM(बिक्री[No. '[1']])", 1, at, NOW),
            CellValue::Number(10.0)
        );

        let rename = |t: &mut Table| t.columns[1].name = "Qty".to_owned();
        let op = change_table(&wb, 0, 1, rewrite_formula, rename).unwrap();
        run(&mut wb, &[op]);
        assert_eq!(formula(&wb, 1, 0, 0), "SUM(बिक्री[Qty])+Data!$B$3");

        let gone = SheetOp::delete(0, Axis::Cols, 1, 1).rewriting(rewrite_formula);
        run(&mut wb, &[gone]);
        assert_eq!(wb.sheets[0].tables[0].columns.len(), 2);
        assert_eq!(formula(&wb, 0, 1, 1), "#REF!*2");
        assert!(!formula(&wb, 1, 0, 0).contains("Qty"));

        for before in steps.iter().rev().skip(1).chain([&original]) {
            history.undo(&mut wb).unwrap();
            assert_eq!(&wb, before);
        }
    }
}
