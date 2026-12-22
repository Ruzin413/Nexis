//! Merged cells, heights, hidden lines, frozen panes and what follows from
//! them.

use ed_grid::{Book, BookError, Dir, Merge, Rect};
use ed_model::sheet::{CellRef, CellValue, Frozen, HAlign};
use ed_model::sheet_ops::{Axis, MAX_ROWS};

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn rect(top: u32, left: u32, bottom: u32, right: u32) -> Rect {
    Rect {
        top,
        left,
        bottom,
        right,
    }
}

fn book(cells: &[(u32, u32, &str)]) -> Book {
    let mut b = Book::new();
    for (r, c, t) in cells {
        b.enter(0, at(*r, *c), t).unwrap();
    }
    b
}

fn text(b: &Book, r: u32, c: u32) -> String {
    b.edit_text(0, at(r, c))
}

fn number(b: &Book, r: u32, c: u32) -> f64 {
    match b.cell(0, at(r, c)).map(|c| &c.value) {
        Some(CellValue::Number(n)) => *n,
        v => panic!("{v:?}"),
    }
}

#[test]
fn merging_keeps_the_first_value_and_undoes_in_one_step() {
    let mut b = book(&[(0, 1, "शीर्षक"), (1, 0, "2"), (1, 1, "3")]);
    let before = b.workbook().clone();
    assert_eq!(b.merge(0, rect(0, 0, 1, 1), Merge::Center).unwrap(), 2);
    assert_eq!(text(&b, 0, 0), "शीर्षक");
    assert_eq!(
        (text(&b, 0, 1), text(&b, 1, 0)),
        (String::new(), String::new())
    );
    assert_eq!(b.cell_style(0, at(0, 0)).h_align, HAlign::Center);
    assert_eq!(b.merge_at(0, at(1, 1)), Some(rect(0, 0, 1, 1)));
    assert_eq!(b.merge_at(0, at(2, 1)), None);
    b.undo();
    assert_eq!(b.workbook().sheets, before.sheets);
    assert_eq!(b.merge_at(0, at(1, 1)), None);
    b.redo();
    b.unmerge(0, rect(1, 1, 5, 5)).unwrap();
    assert_eq!(b.merge_at(0, at(0, 0)), None);
    assert_eq!(text(&b, 0, 0), "शीर्षक");
}

#[test]
fn merge_across_makes_one_cell_for_each_row() {
    let mut b = book(&[(0, 0, "a"), (1, 1, "b"), (2, 0, "c"), (2, 2, "d")]);
    assert_eq!(b.merge(0, rect(0, 0, 2, 2), Merge::Across).unwrap(), 1);
    let merges = &b.sheet(0).unwrap().merges;
    let rows: Vec<Rect> = merges.iter().map(|m| (*m).into()).collect();
    assert_eq!(rows, [rect(0, 0, 0, 2), rect(1, 0, 1, 2), rect(2, 0, 2, 2)]);
    assert_eq!((text(&b, 1, 0), text(&b, 2, 0)), ("b".into(), "c".into()));
}

#[test]
fn merges_are_found_wherever_they_start() {
    let mut b = book(&[]);
    // A tall one, then many short ones that start below its top.
    b.merge(0, rect(0, 5, 500, 6), Merge::One).unwrap();
    for i in 0..50 {
        b.merge(0, rect(i * 3 + 1, 0, i * 3 + 2, 1), Merge::One)
            .unwrap();
    }
    let mut found: Vec<Rect> = b.merges_in(0, rect(400, 0, 410, 9)).collect();
    assert_eq!(found, [rect(0, 5, 500, 6)]);
    found = b.merges_in(0, rect(5, 0, 5, 9)).collect();
    assert_eq!(found, [rect(4, 0, 5, 1), rect(0, 5, 500, 6)]);
    assert_eq!(b.with_merges(0, rect(5, 1, 5, 5)), rect(0, 0, 500, 6));
}

#[test]
fn the_arrow_keys_pass_merged_and_hidden_cells() {
    let mut b = book(&[]);
    b.merge(0, rect(1, 1, 2, 2), Merge::One).unwrap();
    b.set_hidden(0, Axis::Cols, 3, 4, true).unwrap();
    assert_eq!(b.step(0, at(1, 0), Dir::Right, 1), at(1, 1));
    assert_eq!(b.step(0, at(1, 1), Dir::Right, 1), at(1, 5));
    assert_eq!(b.step(0, at(1, 5), Dir::Left, 1), at(1, 2));
    assert_eq!(b.step(0, at(1, 1), Dir::Down, 1), at(3, 1));
    b.set_hidden(0, Axis::Rows, 0, 0, true).unwrap();
    assert_eq!(b.step(0, at(1, 0), Dir::Up, 1), at(1, 0));
    b.set_hidden(0, Axis::Rows, 9, MAX_ROWS - 1, true).unwrap();
    assert_eq!(b.step(0, at(8, 0), Dir::Down, 1), at(8, 0));
    let all = b.set_hidden(0, Axis::Rows, 0, MAX_ROWS - 1, true);
    assert!(matches!(all, Err(BookError::Refused(_))));
}

#[test]
fn subtotal_leaves_hidden_rows_out() {
    let mut b = book(&[
        (0, 0, "1"),
        (1, 0, "2"),
        (2, 0, "4"),
        (3, 0, "=SUBTOTAL(109,A1:A3)"),
        (4, 0, "=SUM(A1:A3)"),
        (5, 0, "=A4*2"),
    ]);
    b.set_hidden(0, Axis::Rows, 1, 1, true).unwrap();
    assert_eq!(
        (number(&b, 3, 0), number(&b, 4, 0), number(&b, 5, 0)),
        (5.0, 7.0, 10.0)
    );
    b.undo();
    assert_eq!((number(&b, 3, 0), number(&b, 5, 0)), (7.0, 14.0));
}

#[test]
fn inserted_rows_take_the_height_above_and_all_comes_back() {
    let mut b = book(&[(0, 0, "1"), (4, 0, "=A1")]);
    b.set_row_height(0, 1, 1, Some(40.0)).unwrap();
    b.freeze(0, 1, 0).unwrap();
    let before = b.workbook().clone();
    b.insert(0, Axis::Rows, 2, 2).unwrap();
    let s = b.sheet(0).unwrap();
    assert_eq!(
        (s.row_heights.get(3), s.row_heights.get(4)),
        (Some(40.0), None)
    );
    assert_eq!(s.frozen, Frozen { rows: 1, cols: 0 });
    assert_eq!(text(&b, 6, 0), "=A1");
    b.undo();
    assert_eq!(*b.workbook(), before);
}
