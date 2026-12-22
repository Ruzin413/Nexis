//! Tracing formulas, names from labels, and calculating by hand.

use ed_formula::parse_column;
use ed_grid::{Book, Labels, Rect};
use ed_model::sheet::{CellRef, CellValue};

fn at(name: &str) -> CellRef {
    let letters: String = name.chars().take_while(char::is_ascii_alphabetic).collect();
    let row: u32 = name[letters.len()..].parse().unwrap();
    CellRef {
        row: row - 1,
        col: parse_column(&letters).unwrap(),
    }
}

fn rect(name: &str) -> Rect {
    let (a, b) = name.split_once(':').unwrap_or((name, name));
    Rect::spanning(at(a), at(b))
}

fn put(b: &mut Book, name: &str, text: &str) {
    b.enter(0, at(name), text).unwrap();
}

fn num(b: &Book, name: &str) -> f64 {
    match b.cell(0, at(name)).map(|c| &c.value) {
        Some(CellValue::Number(n)) => *n,
        other => panic!("{name}: {other:?}"),
    }
}

/// Arrows as `A1:A3>B1`, a step after the other.
fn arrows(b: &Book, cell: &str, back: u32, on: u32) -> Vec<String> {
    let (arrows, _) = b.trace((0, at(cell)), back, on);
    let name = |s: usize, r: Rect| match s {
        0 => r.name(),
        s => format!("{s}!{}", r.name()),
    };
    let one = |a: &ed_grid::Arrow| {
        let error = if a.error { " error" } else { "" };
        let to = name(a.to.0, Rect::cell(a.to.1));
        format!("{}>{to}{error}", name(a.from.0, a.from.1))
    };
    arrows.iter().map(one).collect()
}

#[test]
fn arrows_go_step_by_step() {
    let mut b = Book::new();
    b.add_sheet().unwrap();
    b.enter(1, at("A1"), "7").unwrap();
    for (cell, text) in [
        ("A1", "1"),
        ("A2", "2"),
        ("B1", "=SUM(A1:A2)"),
        ("C1", "=B1*2+Sheet2!A1"),
        ("D1", "=C1+B1"),
    ] {
        put(&mut b, cell, text);
    }
    assert_eq!(arrows(&b, "C1", 1, 0), ["B1>C1", "1!A1>C1"]);
    assert_eq!(arrows(&b, "C1", 2, 0), ["B1>C1", "1!A1>C1", "A1:A2>B1"]);
    // There are only two steps, however many are asked for.
    let (all, steps) = b.trace((0, at("C1")), 9, 9);
    assert_eq!((all.len(), steps), (4, [2, 1]));
    assert_eq!(arrows(&b, "A1", 0, 2), ["A1>B1", "B1>C1", "B1>D1"]);
    let (from_other, _) = b.trace((1, at("A1")), 0, 1);
    assert_eq!(from_other[0].to, (0, at("C1")));
    assert!(arrows(&b, "A1", 3, 0).is_empty());
}

#[test]
fn an_error_has_a_way_of_its_own() {
    let mut b = Book::new();
    for (cell, text) in [("A1", "0"), ("B1", "=1/A1"), ("C1", "=B1+A1")] {
        put(&mut b, cell, text);
    }
    assert_eq!(arrows(&b, "C1", 1, 0), ["A1>C1", "B1>C1 error"]);
}

#[test]
fn arrows_in_a_circle_end() {
    let mut b = Book::new();
    put(&mut b, "A1", "=B1+1");
    put(&mut b, "B1", "=A1+1");
    let (all, steps) = b.trace((0, at("A1")), 50, 50);
    assert_eq!((all.len(), steps), (4, [2, 2]));
}

#[test]
fn labels_name_rows_and_columns() {
    let mut b = Book::new();
    let rows = [
        ["", "Net sales", "कर"],
        ["Pokhara", "10", "1"],
        ["Kathmandu", "20", "2"],
    ];
    for (r, row) in rows.iter().enumerate() {
        for (c, text) in row.iter().enumerate() {
            let at = CellRef {
                row: r as u32,
                col: c as u32,
            };
            b.enter(0, at, text).unwrap();
        }
    }
    let r = rect("A1:C3");
    let labels = b.labels_guess(0, r);
    assert_eq!(
        labels,
        Labels {
            top: true,
            left: true,
            ..Labels::default()
        }
    );
    assert_eq!(b.names_from_labels(0, r, labels), Ok(4));
    put(&mut b, "E1", "=SUM(Net_sales)");
    put(&mut b, "E2", "=SUM(Pokhara)");
    put(&mut b, "E3", "=SUM(कर)");
    // Where a row and a column meet.
    put(&mut b, "E4", "=Net_sales Kathmandu");
    let found: Vec<f64> = ["E1", "E2", "E3", "E4"].map(|c| num(&b, c)).to_vec();
    assert_eq!(found, [30.0, 11.0, 3.0, 20.0]);
    // One step, and the names of the same labels are not made twice.
    b.names_from_labels(0, r, labels).unwrap();
    assert_eq!(b.names().len(), 4);
    let only_labels = Labels {
        top: true,
        bottom: true,
        ..Labels::default()
    };
    assert!(b.names_from_labels(0, rect("A1:C2"), only_labels).is_err());
}

#[test]
fn by_hand_results_wait() {
    let mut b = Book::new();
    put(&mut b, "A1", "1");
    put(&mut b, "B1", "=A1*2");
    put(&mut b, "C1", "=B1+1");
    b.set_by_hand(true);
    put(&mut b, "A1", "5");
    assert_eq!((num(&b, "B1"), num(&b, "C1")), (2.0, 3.0));
    assert!(b.is_stale());
    // What is typed is worked out, as in Excel, with the cells as they are.
    put(&mut b, "D1", "=B1+A1");
    assert_eq!(num(&b, "D1"), 7.0);
    b.calculate();
    let all = |b: &Book| ["B1", "C1", "D1"].map(|c| num(b, c));
    assert_eq!(all(&b), [10.0, 11.0, 15.0]);
    assert!(!b.is_stale());
    // Undo waits too.
    b.undo();
    b.undo();
    assert_eq!(num(&b, "B1"), 10.0);
    b.calculate();
    assert_eq!(num(&b, "B1"), 2.0);
    // Rows that move keep what waits.
    put(&mut b, "A1", "8");
    b.insert(0, ed_model::sheet_ops::Axis::Rows, 0, 1).unwrap();
    assert!(b.is_stale());
    b.set_by_hand(false);
    assert_eq!(num(&b, "B2"), 16.0);
    put(&mut b, "A2", "9");
    assert_eq!(num(&b, "C2"), 19.0);
}

#[test]
fn an_array_by_hand_reaches_its_readers() {
    let mut b = Book::new();
    put(&mut b, "A1", "3");
    put(&mut b, "B1", "=SEQUENCE(A1)");
    put(&mut b, "D1", "=SUM(B1:B9)");
    assert_eq!(num(&b, "D1"), 6.0);
    b.set_by_hand(true);
    put(&mut b, "B1", "=SEQUENCE(A1+1)");
    assert_eq!(num(&b, "D1"), 6.0);
    b.calculate();
    assert_eq!(num(&b, "D1"), 10.0);
}
