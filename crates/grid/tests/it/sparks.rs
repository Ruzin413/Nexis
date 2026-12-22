//! Sparklines: made, copied, filled and following their cells.

use ed_grid::clip::copy;
use ed_grid::{Book, Rect};
use ed_model::sheet::{CellRef, SparkEnd, SparkKind};
use ed_model::sheet_ops::Axis;
use ed_render::Item;

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn r(name: &str) -> Rect {
    Book::new().cells_named(0, name).unwrap().1
}

/// Numbers in A1:D4: 1 2 3 4, 2 4 6 8, …
fn book() -> Book {
    let mut b = Book::new();
    for row in 0..4 {
        for col in 0..4 {
            let n = (row + 1) * (col + 1);
            b.enter(0, at(row, col), &n.to_string()).unwrap();
        }
    }
    b
}

fn source(b: &Book, cell: &str) -> Option<String> {
    let (g, i) = b.spark_at(0, r(cell).top_left())?;
    Some(b.sparks(0)[g].sparks[i].source.clone())
}

fn heights(b: &Book, cell: &str) -> Vec<i32> {
    let list = b.sparkline(0, r(cell).top_left(), 100.0, 30.0, 1.0);
    let items = &list.unwrap().items;
    let of = |i: &Item| match i {
        Item::Rect { rect, .. } => rect.h.round() as i32,
        other => panic!("{other:?}"),
    };
    items.iter().map(of).collect()
}

#[test]
fn one_for_each_row_or_column() {
    let mut b = book();
    let values = (0, r("A1:D4"));
    b.add_sparks(0, SparkKind::Column, values, r("F1:F4"))
        .unwrap();
    assert_eq!(source(&b, "F3").as_deref(), Some("Sheet1!A3:D3"));
    b.add_sparks(0, SparkKind::Line, values, r("A6:D6"))
        .unwrap();
    assert_eq!(source(&b, "B6").as_deref(), Some("Sheet1!B1:B4"));
    assert_eq!(b.sparks(0).len(), 2);
    assert!(
        b.add_sparks(0, SparkKind::Line, values, r("F1:F3"))
            .is_err()
    );
    assert!(
        b.add_sparks(0, SparkKind::Line, values, r("F1:G2"))
            .is_err()
    );
    assert!(b.undo());
    assert_eq!((source(&b, "B6"), b.sparks(0).len()), (None, 1));
    assert!(b.undo());
    assert_eq!(source(&b, "F3"), None);
    assert!(b.redo());
    assert_eq!(source(&b, "F3").as_deref(), Some("Sheet1!A3:D3"));
}

#[test]
fn they_follow_their_cells() {
    let mut b = book();
    b.add_sparks(0, SparkKind::Column, (0, r("A1:D2")), r("F1:F2"))
        .unwrap();
    // The room is 30 less 2.3 points above and below: 24 pixels.
    assert_eq!(heights(&b, "F1")[1..], [8, 16, 24]);
    b.enter(0, at(0, 1), "4").unwrap();
    assert_eq!(heights(&b, "F1")[1..], [24, 16, 24]);
    // A formula changes the picture through another cell.
    b.enter(0, at(0, 2), "=A9").unwrap();
    b.enter(0, at(8, 0), "4").unwrap();
    assert_eq!(heights(&b, "F1")[1..], [24, 24, 24]);
    b.insert(0, Axis::Cols, 0, 1).unwrap();
    assert_eq!(source(&b, "G1").as_deref(), Some("Sheet1!B1:E1"));
    assert_eq!(heights(&b, "G1")[1..], [24, 24, 24]);
}

#[test]
fn an_axis_for_the_whole_group_follows_all_of_it() {
    let mut b = book();
    b.add_sparks(0, SparkKind::Column, (0, r("A1:D2")), r("F1:F2"))
        .unwrap();
    b.change_sparks("Axis", 0, &[r("F1")], |g| {
        (g.min, g.max) = (SparkEnd::At(0.0), SparkEnd::Shared);
    })
    .unwrap();
    assert_eq!(heights(&b, "F1"), [3, 6, 9, 12]);
    b.enter(0, at(1, 3), "4").unwrap();
    // The largest one of the group is 6 now.
    assert_eq!(heights(&b, "F1"), [4, 8, 12, 16]);
}

#[test]
fn copies_and_fills_show_the_cells_beside_them() {
    let mut b = book();
    b.add_sparks(0, SparkKind::Line, (0, r("A1:D1")), r("F1"))
        .unwrap();
    b.fill(0, r("F1"), r("F1:F4"), true).unwrap();
    assert_eq!(source(&b, "F4").as_deref(), Some("Sheet1!A4:D4"));
    assert_eq!(b.sparks(0).len(), 1);
    assert!(b.undo());
    assert_eq!(source(&b, "F4"), None);
    let clip = copy(&b, 0, r("E1:F1"), false);
    b.paste_clip(0, &clip, r("E3:F4")).unwrap();
    assert_eq!(source(&b, "F3").as_deref(), Some("Sheet1!A3:D3"));
    assert_eq!(source(&b, "F4").as_deref(), Some("Sheet1!A4:D4"));
    let cut = copy(&b, 0, r("F1"), true);
    b.paste_clip(0, &cut, r("H8")).unwrap();
    assert_eq!(source(&b, "F1"), None);
    assert_eq!(source(&b, "H8").as_deref(), Some("Sheet1!A1:D1"));
}

#[test]
fn groups_are_parted_and_joined() {
    let mut b = book();
    b.add_sparks(0, SparkKind::Line, (0, r("A1:D4")), r("F1:F4"))
        .unwrap();
    b.ungroup_sparks(0, &[r("F1:F2")]).unwrap();
    assert_eq!(b.sparks(0).len(), 3);
    b.change_sparks("Type", 0, &[r("F1")], |g| g.kind = SparkKind::Column)
        .unwrap();
    b.group_sparks(0, &[r("F1:F4")], at(0, 5)).unwrap();
    let groups = b.sparks(0);
    assert_eq!((groups.len(), groups[0].kind), (1, SparkKind::Column));
    b.clear_sparks(0, &[r("F2")], false).unwrap();
    assert_eq!(b.sparks(0)[0].sparks.len(), 3);
    b.clear_sparks(0, &[r("F1")], true).unwrap();
    assert!(b.sparks(0).is_empty());
}
