//! Pivot tables in the book: made, changed, refreshed and gone, each as one
//! step that comes back with undo.

use ed_formula::parse_column;
use ed_grid::{Book, PivotDone, PivotPlace, Rect};
use ed_model::sheet::{CellRef, CellValue, Pivot};
use ed_model::sheet_ops::PivotArea;

fn at(name: &str) -> CellRef {
    let letters: String = name.chars().take_while(char::is_ascii_alphabetic).collect();
    let row: u32 = name[letters.len()..].parse().unwrap();
    CellRef {
        row: row - 1,
        col: parse_column(&letters).unwrap(),
    }
}

fn val(b: &Book, sheet: usize, name: &str) -> String {
    match b.cell(sheet, at(name)).map(|c| &c.value) {
        None | Some(CellValue::Empty) => String::new(),
        Some(CellValue::Number(n)) => n.to_string(),
        Some(CellValue::Text(t)) => t.clone(),
        Some(other) => format!("{other:?}"),
    }
}

/// Fruit, place and amount in A1:C5.
fn list() -> Book {
    let mut b = Book::new();
    let rows = [
        ["Fruit", "Place", "Amount"],
        ["Apple", "Pokhara", "10"],
        ["आँप", "Kathmandu", "20"],
        ["Apple", "Kathmandu", "5"],
        ["आँप", "Pokhara", "7"],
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
    b
}

fn change(b: &mut Book, sheet: usize, id: u32, f: impl FnOnce(&mut Pivot)) -> PivotDone {
    let mut p = b.pivot(sheet, id).unwrap().clone();
    f(&mut p);
    b.change_pivot("Fields", sheet, p, false).unwrap()
}

/// Fruits down, places across, sums inside.
fn sums(p: &mut Pivot) {
    p.put_field(0, PivotArea::Rows, 0, false);
    p.put_field(1, PivotArea::Columns, 0, false);
    p.put_field(2, PivotArea::Values, 0, false);
}

fn shown(b: &Book, sheet: usize, cells: &str) -> Vec<String> {
    cells.split(' ').map(|c| val(b, sheet, c)).collect()
}

#[test]
fn a_list_is_summed_up_on_a_new_sheet() {
    let mut b = list();
    let source = b.pivot_source(0, Rect::cell(at("B3")));
    assert_eq!(source, "Sheet1!$A$1:$C$5");
    let (sheet, id) = b.create_pivot(&source, PivotPlace::NewSheet(0)).unwrap();
    assert_eq!((sheet, b.workbook().sheets.len()), (0, 2));
    assert_eq!(change(&mut b, sheet, id, sums), PivotDone::Done);
    // As Excel lays it out from A3 on.
    assert_eq!(shown(&b, 0, "A3 B3"), ["Sum of Amount", "Column Labels"]);
    let heads = shown(&b, 0, "A4 B4 C4 D4");
    assert_eq!(heads, ["Row Labels", "Kathmandu", "Pokhara", "Grand Total"]);
    assert_eq!(shown(&b, 0, "A5 B5 C5 D5"), ["Apple", "5", "10", "15"]);
    assert_eq!(shown(&b, 0, "A6 B6 C6 D6"), ["आँप", "20", "7", "27"]);
    let totals = shown(&b, 0, "A7 B7 C7 D7");
    assert_eq!(totals, ["Grand Total", "25", "17", "42"]);

    b.undo();
    assert_eq!(val(&b, 0, "D7"), "");
    b.undo();
    assert_eq!(b.workbook().sheets.len(), 1);
    b.redo();
    b.redo();
    assert_eq!(val(&b, 0, "D7"), "42");
}

#[test]
fn it_changes_when_it_is_refreshed() {
    let mut b = list();
    let place = PivotPlace::At(0, at("F3"));
    let (_, id) = b.create_pivot("Sheet1!$A$1:$C$5", place).unwrap();
    let _ = change(&mut b, 0, id, sums);
    assert_eq!(val(&b, 0, "I7"), "42");
    b.enter(0, at("C2"), "110").unwrap();
    assert_eq!(val(&b, 0, "I7"), "42");
    let _ = b.refresh_pivot(0, id, false).unwrap();
    assert_eq!(val(&b, 0, "I7"), "142");
    b.undo();
    assert_eq!(
        (val(&b, 0, "I7"), val(&b, 0, "C2")),
        ("42".into(), "110".into())
    );
    b.redo();
    b.enter(0, at("C2"), "10").unwrap();
    assert!(b.refresh_pivots().unwrap().is_empty());
    assert_eq!(val(&b, 0, "I7"), "42");
}

#[test]
fn it_asks_before_it_covers_cells() {
    let mut b = list();
    let place = PivotPlace::At(0, at("F3"));
    let (_, id) = b.create_pivot("Sheet1!$A$1:$C$5", place).unwrap();
    b.enter(0, at("G6"), "mine").unwrap();
    assert_eq!(change(&mut b, 0, id, sums), PivotDone::Covers);
    assert_eq!(val(&b, 0, "G6"), "mine");
    let mut p = b.pivot(0, id).unwrap().clone();
    sums(&mut p);
    let _ = b.change_pivot("Fields", 0, p, true).unwrap();
    assert_eq!(val(&b, 0, "G6"), "20");
    b.undo();
    assert_eq!(val(&b, 0, "G6"), "mine");
}

#[test]
fn a_result_shows_its_records_and_the_table_goes_away() {
    let mut b = list();
    let place = PivotPlace::At(0, at("F3"));
    let (_, id) = b.create_pivot("Sheet1!$A$1:$C$5", place).unwrap();
    let _ = change(&mut b, 0, id, sums);
    // Apple in Pokhara.
    let sheet = b.pivot_details(0, id, 0, 1).unwrap();
    let found = shown(&b, sheet, "A1 A2 B2 C2 A3");
    assert_eq!(found, ["Fruit", "Apple", "Pokhara", "10", ""]);
    b.undo();
    b.remove_pivot(0, id).unwrap();
    assert_eq!(shown(&b, 0, "F3 G4 I7 A1"), ["", "", "", "Fruit"]);
    assert!(b.sheet(0).unwrap().pivots.is_empty());
    b.undo();
    assert_eq!(val(&b, 0, "I7"), "42");
}

#[test]
fn a_free_place_is_found_beside_the_list() {
    let mut b = list();
    let data = Rect {
        top: 0,
        left: 0,
        bottom: 4,
        right: 2,
    };
    assert_eq!(b.place_beside(0, data), at("E1"));
    b.enter(0, at("F3"), "x").unwrap();
    assert_eq!(b.place_beside(0, data), at("H1"));
}
