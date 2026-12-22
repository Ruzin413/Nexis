//! Whole sheets: copies, moves, hiding and colors.

use ed_grid::{Book, ChartKind, Rect};
use ed_model::sheet::{Anchor, CellRef, CellValue};
use ed_model::sheet_ops::SheetError;

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

/// Two sheets that read each other.
fn book() -> Book {
    let mut b = Book::new();
    b.add_sheet().unwrap();
    b.rename_sheet(0, "बिक्री").unwrap();
    b.rename_sheet(1, "Rates").unwrap();
    b.enter(1, at(0, 0), "10").unwrap();
    b.enter(0, at(0, 0), "2").unwrap();
    b.enter(0, at(1, 0), "=A1*Rates!A1+बिक्री!A1").unwrap();
    b.enter(1, at(1, 0), "=बिक्री!A1").unwrap();
    b
}

fn number(b: &Book, sheet: usize, row: u32) -> f64 {
    match b.cell(sheet, at(row, 0)).unwrap().value {
        CellValue::Number(n) => n,
        ref v => panic!("{v:?}"),
    }
}

fn names(b: &Book) -> Vec<&str> {
    let all = b.workbook().sheets.iter();
    all.map(|s| s.name.as_str()).collect()
}

#[test]
fn a_copy_calculates_on_its_own() {
    let mut b = book();
    let r = Rect::spanning(at(0, 0), at(1, 0));
    let place = Anchor::Sheet {
        x: 0,
        y: 0,
        width: 4_572_000,
        height: 2_743_200,
    };
    b.add_chart(0, r, ChartKind::Column, place).unwrap();
    b.copy_sheet(0, 1).unwrap();
    assert_eq!(names(&b), ["बिक्री", "बिक्री (2)", "Rates"]);
    b.enter(1, at(0, 0), "5").unwrap();
    // 5 × 10 + 5 there; 2 × 10 + 2 where it came from.
    assert_eq!((number(&b, 0, 1), number(&b, 1, 1)), (22.0, 55.0));
    assert_eq!(number(&b, 2, 1), 2.0);
    let drawn = |b: &Book, sheet| {
        let c = b.chart(sheet, 0).unwrap();
        let s = &c.plots[0].series[0].values;
        (s.number(0), s.number(1))
    };
    assert_eq!(drawn(&b, 0), (Some(2.0), Some(22.0)));
    assert_eq!(drawn(&b, 1), (Some(5.0), Some(55.0)));
    assert!(b.undo() && b.undo());
    assert_eq!(names(&b), ["बिक्री", "Rates"]);
}

#[test]
fn moved_sheets_keep_their_formulas() {
    let mut b = book();
    b.move_sheet(0, 1).unwrap();
    assert_eq!(names(&b), ["Rates", "बिक्री"]);
    b.enter(0, at(0, 0), "20").unwrap();
    assert_eq!((number(&b, 1, 1), number(&b, 0, 1)), (42.0, 2.0));
    assert!(b.undo() && b.undo());
    assert_eq!(names(&b), ["बिक्री", "Rates"]);
}

#[test]
fn hidden_sheets_calculate_and_one_sheet_stays() {
    let mut b = book();
    b.hide_sheet(1).unwrap();
    assert_eq!((b.hidden_sheets(), b.shown_sheet(1)), (vec![1], 0));
    b.enter(0, at(0, 0), "3").unwrap();
    assert_eq!((number(&b, 0, 1), number(&b, 1, 1)), (33.0, 3.0));
    assert_eq!(b.hide_sheet(0), Err(SheetError::LastSheet));
    assert_eq!(b.remove_sheet(0), Err(SheetError::LastSheet));
    b.set_tab_color(1, Some(0x00B050)).unwrap();
    assert_eq!(b.hidden_sheets(), [1]);
    b.show_sheets(&[1]).unwrap();
    assert!(b.hidden_sheets().is_empty());
    assert_eq!(b.tab(1).color, Some(0x00B050));
    b.add_sheet_at(1).unwrap();
    assert_eq!(names(&b), ["बिक्री", "Sheet1", "Rates"]);
}
