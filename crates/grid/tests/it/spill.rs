//! Array formulas that fill the cells next to them. Expected values are what
//! Excel shows.

use ed_grid::clip::copy;
use ed_grid::{Book, Merge, Query, Rect, SortKey};
use ed_model::sheet::{Cell, CellRef, CellValue, Criteria, Sheet, Workbook};
use ed_model::sheet_ops::Axis;

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

/// 3, 1, 2 in A1:A3.
fn book() -> Book {
    let mut b = Book::new();
    for (row, text) in ["3", "1", "2"].iter().enumerate() {
        b.enter(0, at(row as u32, 0), text).unwrap();
    }
    b
}

/// The values of a column's first rows; errors as their text.
fn column(b: &Book, col: u32, rows: u32) -> Vec<String> {
    let text = |v: &CellValue| match v {
        CellValue::Empty => String::new(),
        CellValue::Number(n) => n.to_string(),
        CellValue::Text(t) | CellValue::Error(t) => t.clone(),
        CellValue::Bool(b) => b.to_string(),
    };
    (0..rows)
        .map(|r| text(&b.value_at(0, at(r, col))))
        .collect()
}

#[test]
fn a_typed_array_fills_the_cells_below() {
    let mut b = book();
    b.enter(0, at(0, 2), "=SORT(A1:A3)").unwrap();
    b.enter(0, at(0, 3), "=SUM(C1:C3)").unwrap();
    b.enter(0, at(1, 3), "=SUM(C1#)").unwrap();
    b.enter(0, at(0, 4), "=SUM(A1:A3*2)").unwrap();
    assert_eq!(column(&b, 2, 4), ["1", "2", "3", ""]);
    assert_eq!(column(&b, 3, 2), ["6", "6"]);
    assert_eq!(column(&b, 4, 2), ["12", ""]);
    // The file gets the values from the formula's cell.
    let spill = b.cell(0, at(0, 2)).unwrap().spill.clone().unwrap();
    assert_eq!((spill.rows, spill.cols), (3, 1));
    assert_eq!(spill.get(2, 0), Some(&CellValue::Number(3.0)));
    assert!(b.cell(0, at(1, 2)).is_none());

    b.enter(0, at(0, 0), "7").unwrap();
    assert_eq!(column(&b, 2, 3), ["1", "2", "7"]);
    assert_eq!(column(&b, 3, 1), ["10"]);
}

#[test]
fn a_value_in_the_way_blocks_and_undo_brings_the_array_back() {
    let mut b = book();
    b.enter(0, at(0, 2), "=SORT(A1:A3)").unwrap();
    b.enter(0, at(1, 2), "x").unwrap();
    assert_eq!(column(&b, 2, 3), ["#SPILL!", "x", ""]);
    let spill = b.cell(0, at(0, 2)).unwrap().spill.clone().unwrap();
    assert!(!spill.is_wide());
    b.undo();
    assert_eq!(column(&b, 2, 3), ["1", "2", "3"]);
    b.undo();
    assert_eq!(column(&b, 2, 3), ["", "", ""]);
}

#[test]
fn merged_cells_block_an_array_until_they_are_split() {
    let mut b = book();
    b.enter(0, at(0, 2), "=SORT(A1:A3)").unwrap();
    let r = Rect {
        top: 2,
        left: 2,
        bottom: 2,
        right: 3,
    };
    b.merge(0, r, Merge::One).unwrap();
    assert_eq!(column(&b, 2, 1), ["#SPILL!"]);
    b.unmerge(0, r).unwrap();
    assert_eq!(column(&b, 2, 3), ["1", "2", "3"]);
    b.undo();
    assert_eq!(column(&b, 2, 1), ["#SPILL!"]);
}

#[test]
fn an_array_moves_with_inserted_rows() {
    let mut b = book();
    b.enter(0, at(0, 2), "=SORT(A1:A3)").unwrap();
    b.enter(0, at(0, 3), "=SUM(C1:C3)").unwrap();
    b.insert(0, Axis::Rows, 0, 1).unwrap();
    assert_eq!(column(&b, 2, 4), ["", "1", "2", "3"]);
    assert_eq!(column(&b, 3, 2), ["", "6"]);
}

#[test]
fn a_plain_formula_of_a_file_keeps_showing_one_value() {
    let mut sheet = Sheet {
        name: "Data".into(),
        ..Sheet::default()
    };
    for row in 0..3 {
        let cell = Cell {
            value: CellValue::Number(f64::from(row + 1)),
            ..Cell::default()
        };
        sheet.cells.insert(at(row, 0), cell);
    }
    let formula = Cell {
        formula: Some("A1:A3".into()),
        ..Cell::default()
    };
    // Its own row counts, as before Excel had arrays that fill cells.
    sheet.cells.insert(at(1, 2), formula);
    let b = Book::from_workbook(Workbook {
        sheets: vec![sheet],
        ..Workbook::default()
    });
    assert_eq!(column(&b, 2, 4), ["", "2", "", ""]);
}

#[test]
fn subtotal_leaves_out_filtered_rows_with_every_number() {
    let mut b = Book::new();
    for (row, text) in ["Head", "1", "2", "4"].iter().enumerate() {
        b.enter(0, at(row as u32, 0), text).unwrap();
    }
    b.enter(0, at(0, 2), "=SUBTOTAL(9,A2:A4)").unwrap();
    b.enter(0, at(0, 3), "=SUBTOTAL(109,A2:A4)").unwrap();
    let whole = Rect {
        top: 0,
        left: 0,
        bottom: 3,
        right: 0,
    };
    b.set_filter(0, Some(whole)).unwrap();
    let keep = Criteria::Values {
        shown: vec!["2".into(), "4".into()],
        blanks: false,
        dates: Vec::new(),
    };
    b.filter_column(0, 0, Some(keep)).unwrap();
    assert_eq!(column(&b, 2, 1), ["6"]);
    assert_eq!(column(&b, 3, 1), ["6"]);
    b.undo();
    assert_eq!(column(&b, 2, 1), ["7"]);
}

fn rect(top: u32, left: u32, bottom: u32, right: u32) -> Rect {
    Rect {
        top,
        left,
        bottom,
        right,
    }
}

/// [`book`] with =A1:A3*10 in C1, next to a column of names in D.
fn table() -> Book {
    let mut b = book();
    b.enter(0, at(0, 2), "=A1:A3*10").unwrap();
    b
}

#[test]
fn totals_and_find_see_what_an_array_fills() {
    let b = table();
    let s = b.stats(0, rect(0, 2, 2, 2));
    assert_eq!((s.count, s.numbers, s.sum), (3, 3, 60.0));
    let q = Query {
        text: "20".into(),
        ..Query::default()
    };
    assert_eq!(b.find(0, &q, at(0, 0), false), Some(at(2, 2)));
    assert_eq!(b.find(0, &q, at(0, 0), true), Some(at(2, 2)));
    assert_eq!(b.count_matches(0, &q, None), 1);
}

#[test]
fn an_array_is_copied_as_its_formula_and_a_part_of_it_as_values() {
    let mut b = table();
    let whole = copy(&b, 0, rect(0, 2, 2, 2), false);
    assert_eq!(whole.text, "30\r\n10\r\n20\r\n");
    b.paste_clip(0, &whole, rect(0, 5, 0, 5)).unwrap();
    assert_eq!(b.edit_text(0, at(0, 5)), "=D1:D3*10");
    assert_eq!(b.edit_text(0, at(1, 5)), "");

    let part = copy(&b, 0, rect(1, 2, 2, 2), false);
    assert_eq!(part.text, "10\r\n20\r\n");
    b.paste_clip(0, &part, rect(0, 7, 0, 7)).unwrap();
    assert_eq!(b.edit_text(0, at(0, 7)), "10");
    assert_eq!(b.edit_text(0, at(1, 7)), "20");
}

#[test]
fn sorting_by_an_array_keeps_it_in_place() {
    let mut b = table();
    for (row, name) in ["c", "a", "b"].iter().enumerate() {
        b.enter(0, at(row as u32, 1), name).unwrap();
    }
    let key = SortKey {
        col: 2,
        descending: false,
    };
    b.sort(0, rect(0, 0, 2, 2), &[key], false).unwrap();
    assert_eq!(column(&b, 0, 3), ["1", "2", "3"]);
    assert_eq!(column(&b, 1, 3), ["a", "b", "c"]);
    assert_eq!(column(&b, 2, 3), ["10", "20", "30"]);
    assert_eq!(b.edit_text(0, at(0, 2)), "=A1:A3*10");
    b.undo();
    assert_eq!(column(&b, 1, 3), ["c", "a", "b"]);
    assert_eq!(column(&b, 2, 3), ["30", "10", "20"]);
}

#[test]
fn a_table_reaches_as_far_as_its_arrays() {
    let mut b = table();
    b.enter(0, at(0, 1), "x").unwrap();
    let (r, _) = b.table_at(0, Rect::cell(at(0, 0)));
    assert_eq!(r, rect(0, 0, 2, 2));
    assert_eq!(b.array_at(0, at(2, 2)), Some((at(0, 2), rect(0, 2, 2, 2))));
    assert_eq!(b.array_at(0, at(3, 2)), None);
}
