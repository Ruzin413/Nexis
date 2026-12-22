//! Defined names in formulas.

use ed_grid::Book;
use ed_model::sheet::{Cell, CellRef, CellValue, DefinedName, Sheet, Workbook};
use ed_model::sheet_ops::{Axis, SheetOp};

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn name(name: &str, sheet: Option<usize>, formula: &str) -> DefinedName {
    DefinedName {
        name: name.into(),
        sheet,
        formula: formula.into(),
        hidden: false,
    }
}

fn number(b: &Book, sheet: usize, row: u32, col: u32) -> f64 {
    match b.cell(sheet, at(row, col)).map(|c| &c.value) {
        Some(CellValue::Number(n)) => *n,
        other => panic!("{other:?}"),
    }
}

fn error(b: &Book, row: u32, col: u32) -> String {
    match b.cell(0, at(row, col)).map(|c| &c.value) {
        Some(CellValue::Error(e)) => e.clone(),
        other => panic!("{other:?}"),
    }
}

/// 1, 2, 3 in A1:A3 and no names.
fn book() -> Book {
    let mut b = Book::new();
    for (row, text) in ["1", "2", "3"].iter().enumerate() {
        b.enter(0, at(row as u32, 0), text).unwrap();
    }
    b
}

fn define(b: &mut Book, names: Vec<DefinedName>) {
    b.apply("Define Name", &[SheetOp::SetNames(names)]).unwrap();
}

#[test]
fn a_file_with_names_calculates_at_once() {
    let cell = |value, formula: Option<&str>| Cell {
        value,
        formula: formula.map(Into::into),
        ..Cell::default()
    };
    let mut sheet = Sheet {
        name: "Data".into(),
        ..Sheet::default()
    };
    let five = cell(CellValue::Number(5.0), None);
    sheet.cells.insert(at(0, 0), five);
    let formula = cell(CellValue::Empty, Some("RATE_OF*Price"));
    sheet.cells.insert(at(0, 1), formula);
    let b = Book::from_workbook(Workbook {
        sheets: vec![sheet],
        names: vec![
            name("Rate_of", None, "0.5"),
            name("price", None, "Data!$A$1"),
        ],
        ..Workbook::default()
    });
    assert_eq!(number(&b, 0, 0, 1), 2.5);
}

#[test]
fn formulas_follow_the_definition_and_its_cells() {
    let mut b = book();
    b.enter(0, at(0, 2), "=SUM(Sales)").unwrap();
    b.enter(0, at(1, 2), "=C1+1").unwrap();
    b.enter(0, at(2, 2), "=A1").unwrap();
    assert_eq!(error(&b, 0, 2), "#NAME?");

    define(&mut b, vec![name("Sales", None, "Sheet1!$A$1:$A$3")]);
    assert_eq!(number(&b, 0, 0, 2), 6.0);
    assert_eq!(number(&b, 0, 1, 2), 7.0);
    // Only what uses names is calculated again.
    assert!(b.last_evaluated().iter().all(|c| c.row != 2));

    b.enter(0, at(1, 0), "20").unwrap();
    assert_eq!(number(&b, 0, 1, 2), 25.0);

    define(&mut b, vec![name("Sales", None, "Sheet1!$A$1:$A$2")]);
    assert_eq!(number(&b, 0, 0, 2), 21.0);
    b.undo();
    assert_eq!(number(&b, 0, 0, 2), 24.0);
    b.undo();
    b.undo();
    assert_eq!(error(&b, 0, 2), "#NAME?");
    b.redo();
    assert_eq!(number(&b, 0, 0, 2), 6.0);
}

#[test]
fn a_name_moves_with_its_cells() {
    let mut b = book();
    define(&mut b, vec![name("Sales", None, "Sheet1!$A$1:$A$3")]);
    b.enter(0, at(0, 2), "=SUM(Sales)").unwrap();
    b.insert(0, Axis::Rows, 0, 2).unwrap();
    assert_eq!(b.workbook().names[0].formula, "Sheet1!$A$3:$A$5");
    assert_eq!(number(&b, 0, 2, 2), 6.0);
    b.enter(0, at(4, 0), "30").unwrap();
    assert_eq!(number(&b, 0, 2, 2), 33.0);
    b.undo();
    b.undo();
    assert_eq!(number(&b, 0, 0, 2), 6.0);
    b.enter(0, at(2, 0), "4").unwrap();
    assert_eq!(number(&b, 0, 0, 2), 7.0);
}

#[test]
fn a_sheets_own_name_goes_before_the_workbooks() {
    let mut b = book();
    b.add_sheet().unwrap();
    let names = vec![name("Rate", None, "10"), name("Rate", Some(1), "20")];
    define(&mut b, names);
    b.enter(0, at(0, 2), "=Rate").unwrap();
    b.enter(1, at(0, 2), "=Rate").unwrap();
    assert_eq!(number(&b, 0, 0, 2), 10.0);
    assert_eq!(number(&b, 1, 0, 2), 20.0);
    // The name goes with its sheet.
    b.apply("Move", &[SheetOp::MoveSheet { from: 1, to: 0 }])
        .unwrap();
    assert_eq!(number(&b, 0, 0, 2), 20.0);
    assert_eq!(number(&b, 1, 0, 2), 10.0);
}

#[test]
fn a_named_lambda_is_a_function() {
    let mut b = book();
    define(&mut b, vec![name("Twice", None, "LAMBDA(x,x*2)")]);
    b.enter(0, at(0, 2), "=Twice(A3)").unwrap();
    assert_eq!(number(&b, 0, 0, 2), 6.0);
}

/// Excel saves these as array formulas (`spill`) or not; see
/// `crates/formula/tests/excel/saved.tsv`.
#[test]
fn typed_formulas_know_whether_they_give_an_array() {
    let mut b = book();
    define(
        &mut b,
        vec![
            name("One", None, "5"),
            name("Many", None, "Sheet1!$A$1:$A$3"),
        ],
    );
    for (text, array) in [
        ("=SUM(A1:A3)", false),
        ("=A1", false),
        ("=SORT(A1:A3)", true),
        ("=SUM(A1:A3*2)", true),
        ("=One*2", false),
        ("=Many*2", true),
    ] {
        b.enter(0, at(0, 4), text).unwrap();
        let cell = b.cell(0, at(0, 4)).unwrap();
        assert_eq!(cell.spill.is_some(), array, "{text}");
    }
}
