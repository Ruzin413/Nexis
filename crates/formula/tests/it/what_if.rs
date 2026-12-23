//! Data tables: results for other values of one or two cells.

use crate::common::*;
use ed_formula::{Area, CellAddr, DataTable, ErrorKind, Value, parse};

fn shown(b: &Book, a1: &str) -> Value {
    b.shown(b.addr(a1))
}

/// Price B1, count B2, total B3 through B4.
fn sale() -> Book {
    let mut b = Book::new();
    b.set("B1", 100.0).set("B2", 3.0);
    b.typed("B4", "=B1*B2").typed("B3", "=B4*1.13");
    b
}

#[test]
fn one_input_down_the_side() {
    let mut b = sale();
    b.typed("E1", "=B3").typed("F1", "=B4+1").typed("G1", "=B1");
    b.set("D2", 10.0).set("D3", 200.0);
    b.typed("E2", "=TABLE(,B1,D1:G1,D1:D3)");
    b.recalc_all();
    for (at, value) in [
        ("E2", 33.9),
        ("F2", 31.0),
        ("G2", 10.0),
        ("E3", 678.0),
        ("F3", 601.0),
        ("G3", 200.0),
    ] {
        let Value::Number(n) = shown(&b, at) else {
            panic!("{at}: {:?}", shown(&b, at));
        };
        assert!((n - value).abs() < 1e-9, "{at}: {n}");
    }
    // The cell itself stays as it is.
    assert_eq!(b.get("B1"), n(100.0));
    // Another value of the other cell, of the list, and another formula.
    b.set("B2", 1.0);
    b.recalc(&["B2"]);
    assert_eq!(shown(&b, "F3"), n(201.0));
    b.set("D3", 7.0);
    b.recalc(&["D3"]);
    assert_eq!(shown(&b, "F3"), n(8.0));
    b.typed("F1", "=B4*2");
    b.recalc(&["F1"]);
    assert_eq!(shown(&b, "F3"), n(14.0));
}

#[test]
fn one_input_along_the_top_and_two_inputs() {
    let mut b = sale();
    b.typed("D2", "=B4").set("E1", 5.0).set("F1", 6.0);
    b.typed("E2", "=TABLE(B2,,D1:F1,D1:D2)");
    b.typed("D10", "=B4").set("E10", 5.0).set("F10", 6.0);
    b.set("D11", 1.0).set("D12", 2.0).set("D13", 3.0);
    b.typed("E11", "=TABLE(B2,B1,D10:F10,D10:D13)");
    b.typed("A20", "=SUM(E11:F13)");
    b.recalc_all();
    assert_eq!([shown(&b, "E2"), shown(&b, "F2")], [n(500.0), n(600.0)]);
    let expected = [[5.0, 6.0], [10.0, 12.0], [15.0, 18.0]];
    for (r, row) in expected.iter().enumerate() {
        for (c, v) in row.iter().enumerate() {
            let at = CellAddr::new(0, 10 + r as u32, 4 + c as u32);
            assert_eq!(b.shown(at), n(*v), "{at:?}");
        }
    }
    assert_eq!(b.get("A20"), n(66.0));
}

/// Formulas that fill cells on the way, and data tables on the way.
#[test]
fn arrays_between() {
    let mut b = Book::new();
    b.set("A1", 3.0);
    b.typed("B1", "=SEQUENCE(A1)").typed("C1", "=SUM(B1:B9)");
    b.set("D2", 2.0).set("D3", 4.0);
    b.typed("E1", "=C1");
    b.typed("E2", "=TABLE(,A1,D1:E1,D1:D3)");
    b.recalc_all();
    assert_eq!([shown(&b, "E2"), shown(&b, "E3")], [n(3.0), n(10.0)]);
}

#[test]
fn a_table_out_of_place_says_so() {
    for text in [
        "=TABLE(,,D1:E1,D1:D3)",
        "=TABLE(,A1,D2:E2,D1:D3)",
        "=TABLE(,A1:A2,D1:E1,D1:D3)",
        "=TABLE(,A1,D1,D1:D3)",
        "=TABLE(,A1)",
        "=TABLE(1,A1,D1:E1,D1:D3)",
    ] {
        let mut b = Book::new();
        b.typed("E2", text);
        b.recalc_all();
        assert_eq!(b.get("E2"), err(ErrorKind::Ref), "{text}");
    }
    // What would read its own result is a circle.
    let mut b = Book::new();
    b.set("D2", 1.0).typed("E1", "=A1+E2");
    b.typed("E2", "=TABLE(,A1,D1:E1,D1:D2)");
    let report = b.recalc_all();
    assert_eq!(report.cycles, [b.addr("E1"), b.addr("E2")]);
}

#[test]
fn formula_and_back() {
    let table = DataTable {
        area: Area {
            sheet: 0,
            first_row: 1,
            first_col: 4,
            last_row: 5,
            last_col: 6,
        },
        row_input: None,
        col_input: Some(CellAddr::new(0, 0, 1)),
    };
    let text = table.formula().unwrap();
    assert_eq!(text, "TABLE(,B1,D1:G1,D1:D6)");
    let read = DataTable::of(&parse(&text).unwrap(), CellAddr::new(0, 1, 4));
    assert_eq!(read, Some(Ok(table)));
    let at_edge = DataTable {
        area: Area::cell(CellAddr::new(0, 0, 4)),
        ..table
    };
    assert_eq!(at_edge.formula(), None);
}
