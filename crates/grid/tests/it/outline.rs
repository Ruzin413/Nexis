//! Groups of rows and columns, and the totals that make them.

use ed_formula::parse_column;
use ed_grid::{Book, Rect, Subtotals};
use ed_model::sheet::{CellRef, CellValue, LineGroup};
use ed_model::sheet_ops::{Axis, OutlineChange};

fn at(name: &str) -> CellRef {
    let letters: String = name.chars().take_while(char::is_ascii_alphabetic).collect();
    let row: u32 = name[letters.len()..].parse().unwrap();
    CellRef {
        row: row - 1,
        col: parse_column(&letters).unwrap(),
    }
}

fn rect(top: u32, left: u32, bottom: u32, right: u32) -> Rect {
    Rect {
        top,
        left,
        bottom,
        right,
    }
}

fn rows(b: &Book, last: u32) -> Vec<String> {
    let cell = |row, col| b.shown(0, CellRef { row, col }).text.unwrap_or_default();
    let line = |row| format!("{}|{}|{}", cell(row, 0), cell(row, 1), cell(row, 2));
    (0..=last).map(line).collect()
}

fn list() -> Book {
    let mut b = Book::new();
    let text = "Place\tItem\tAmount\nPokhara\tTea\t10\nकाठमाडौं\tTea\t20\nPokhara\tCoffee\t5\nकाठमाडौं\tCoffee\t7\n";
    b.paste_text(0, text, Rect::cell(at("A1"))).unwrap();
    b
}

fn by_place() -> Subtotals {
    Subtotals {
        by: 0,
        cols: vec![2],
        function: 9,
        sort: true,
        replace: true,
        breaks: false,
        below: true,
    }
}

#[test]
fn totals_stand_below_each_group() {
    let mut b = list();
    b.enter(0, at("E9"), "=SUM(C2:C5)").unwrap();
    let before = rows(&b, 8);
    let n = b.subtotals(0, rect(1, 0, 4, 2), &by_place()).unwrap();
    assert_eq!(n, 2);
    assert_eq!(
        rows(&b, 7),
        [
            "Place|Item|Amount",
            "Pokhara|Tea|10",
            "Pokhara|Coffee|5",
            "Pokhara Total||15",
            "काठमाडौं|Tea|20",
            "काठमाडौं|Coffee|7",
            "काठमाडौं Total||27",
            "Grand Total||42",
        ]
    );
    let f = |name| b.cell(0, at(name)).unwrap().formula.clone().unwrap();
    assert_eq!(f("C4"), "SUBTOTAL(9,C2:C3)");
    assert_eq!(f("C8"), "SUBTOTAL(9,C2:C7)");
    let o = &b.outline(0).unwrap().rows;
    let levels: Vec<u8> = (0..9).map(|r| o.level(r)).collect();
    assert_eq!(levels, [0, 2, 2, 1, 2, 2, 1, 0, 0]);
    // What stood below moved down, and its formula with it.
    assert!(b.cell(0, at("E12")).is_some());
    assert!(b.undo());
    assert_eq!(rows(&b, 8), before);
    assert!(b.outline(0).unwrap().rows.is_empty());
    assert!(b.redo());
    assert_eq!(rows(&b, 7)[7], "Grand Total||42");
}

#[test]
fn totals_are_replaced_and_removed() {
    let mut b = list();
    b.subtotals(0, rect(1, 0, 4, 2), &by_place()).unwrap();
    let average = Subtotals {
        function: 1,
        below: false,
        ..by_place()
    };
    b.subtotals(0, rect(1, 0, 7, 2), &average).unwrap();
    assert_eq!(
        rows(&b, 7),
        [
            "Place|Item|Amount",
            "Grand Average||10.5",
            "Pokhara Average||7.5",
            "Pokhara|Tea|10",
            "Pokhara|Coffee|5",
            "काठमाडौं Average||13.5",
            "काठमाडौं|Tea|20",
            "काठमाडौं|Coffee|7",
        ]
    );
    assert!(!b.outline(0).unwrap().rows.after);
    b.change_outline(0, Axis::Rows, OutlineChange::Level(2))
        .unwrap();
    b.remove_subtotals(0, rect(1, 0, 7, 2)).unwrap();
    assert_eq!(rows(&b, 4)[4], "काठमाडौं|Coffee|7");
    assert_eq!(rows(&b, 5)[5], "||");
    let s = b.sheet(0).unwrap();
    assert!(s.outline.rows.is_empty() && s.hidden_rows.is_empty());
    assert!(b.remove_subtotals(0, rect(1, 0, 4, 2)).is_err());
}

#[test]
fn totals_inside_totals_do_not_count_twice() {
    let mut b = list();
    b.subtotals(0, rect(1, 0, 4, 2), &by_place()).unwrap();
    let inner = Subtotals {
        by: 1,
        replace: false,
        ..by_place()
    };
    b.subtotals(0, rect(1, 0, 7, 2), &inner).unwrap();
    let shown = rows(&b, 11);
    assert_eq!(shown[2], "|Tea Total|10");
    assert_eq!(shown[5], "Pokhara Total||15");
    assert_eq!(shown[11], "Grand Total||42");
    let o = &b.outline(0).unwrap().rows;
    let levels: Vec<u8> = (0..12).map(|r| o.level(r)).collect();
    assert_eq!(levels, [0, 3, 2, 3, 2, 1, 3, 2, 3, 2, 1, 0]);
}

#[test]
fn folded_rows_come_back_with_undo() {
    let mut b = list();
    let group = OutlineChange::Group { first: 1, last: 3 };
    b.change_outline(0, Axis::Rows, group).unwrap();
    let g = LineGroup {
        level: 1,
        first: 1,
        last: 3,
    };
    b.change_outline(0, Axis::Rows, OutlineChange::Fold(g, true))
        .unwrap();
    let hidden = |b: &Book| b.sheet(0).unwrap().hidden_rows.contains(2);
    assert!(hidden(&b));
    b.undo();
    assert!(!hidden(&b));
    b.redo();
    b.clear_outline(0).unwrap();
    assert!(!hidden(&b));
    assert!(b.clear_outline(0).is_err());
}

#[test]
fn a_long_list_gets_its_totals_in_time() {
    let mut b = Book::new();
    let text: String = (0..20_000)
        .map(|i| format!("Shop {}\tx\t{}\n", i % 200, i % 7))
        .collect();
    let data = b.paste_text(0, &text, Rect::cell(at("A1"))).unwrap();
    let start = std::time::Instant::now();
    assert_eq!(b.subtotals(0, data, &by_place()).unwrap(), 200);
    println!("200 subtotals in 20,000 rows: {:?}", start.elapsed());
    let last = CellRef {
        row: 20_200,
        col: 2,
    };
    let sum: u32 = (0..20_000).map(|i| i % 7).sum();
    let value = b.cell(0, last).map(|c| c.value.clone());
    assert_eq!(value, Some(CellValue::Number(f64::from(sum))));
}
