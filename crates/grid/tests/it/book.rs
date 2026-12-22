//! Book: entries, recalculation of affected cells only, undo and redo,
//! structural changes and formatting.

use ed_formula::{CellAddr, DateTime};
use ed_grid::nav::Rect;
use ed_grid::{Book, BookError, BorderEdges};
use ed_model::sheet::{Border, CellRef, CellValue};
use ed_model::sheet_ops::{Axis, MAX_COLS, MAX_ROWS};

fn at(name: &str) -> CellRef {
    let letters: String = name.chars().take_while(char::is_ascii_alphabetic).collect();
    let row: u32 = name[letters.len()..].parse().unwrap();
    CellRef {
        row: row - 1,
        col: ed_formula::parse_column(&letters).unwrap(),
    }
}

fn addr(name: &str) -> CellAddr {
    let p = at(name);
    CellAddr::new(0, p.row, p.col)
}

fn fixed_clock() -> DateTime {
    DateTime {
        year: 2026,
        month: 12,
        day: 16,
        hour: 9,
        minute: 0,
        second: 0,
    }
}

fn book() -> Book {
    let mut b = Book::new();
    b.set_clock(fixed_clock);
    b
}

fn put(b: &mut Book, name: &str, text: &str) {
    b.enter(0, at(name), text).unwrap();
}

fn val(b: &Book, name: &str) -> CellValue {
    b.cell(0, at(name))
        .map(|c| c.value.clone())
        .unwrap_or_default()
}

fn formula(b: &Book, name: &str) -> Option<String> {
    b.cell(0, at(name)).and_then(|c| c.formula.clone())
}

fn n(x: f64) -> CellValue {
    CellValue::Number(x)
}

#[test]
fn edits_recalculate_only_affected_cells() {
    let mut b = book();
    put(&mut b, "A1", "2");
    put(&mut b, "A2", "3");
    put(&mut b, "A3", "=A1+A2");
    put(&mut b, "A4", "=A3*10");
    put(&mut b, "C1", "=1+1");
    assert_eq!(val(&b, "A4"), n(50.0));
    put(&mut b, "A1", "10");
    assert_eq!(val(&b, "A3"), n(13.0));
    assert_eq!(val(&b, "A4"), n(130.0));
    assert_eq!(b.last_evaluated(), [addr("A3"), addr("A4")]);

    assert!(b.undo());
    assert_eq!(val(&b, "A4"), n(50.0));
    assert_eq!(b.last_evaluated(), [addr("A3"), addr("A4")]);
    assert!(b.redo());
    assert_eq!(val(&b, "A4"), n(130.0));

    // Clearing an input recalculates its dependents too.
    b.clear(0, Rect::cell(at("A2"))).unwrap();
    assert_eq!(val(&b, "A3"), n(10.0));
    assert_eq!(val(&b, "C1"), n(2.0));
}

#[test]
fn formulas_follow_row_insert_and_delete() {
    let mut b = book();
    for (cell, v) in [("A1", "1"), ("A2", "2"), ("A3", "3")] {
        put(&mut b, cell, v);
    }
    put(&mut b, "A4", "=SUM(A1:A3)");
    put(&mut b, "B1", "=A3*2");
    put(&mut b, "C1", "=1+1");

    b.insert(0, Axis::Rows, 1, 1).unwrap();
    assert_eq!(formula(&b, "A5").as_deref(), Some("SUM(A1:A4)"));
    assert_eq!(formula(&b, "B1").as_deref(), Some("A4*2"));
    assert_eq!(val(&b, "A5"), n(6.0));
    // Above the insert and reading nothing that moved: not recalculated.
    assert!(!b.last_evaluated().contains(&addr("C1")));
    assert!(b.last_evaluated().contains(&addr("A5")));
    put(&mut b, "A2", "10");
    assert_eq!(val(&b, "A5"), n(16.0));

    assert!(b.undo());
    assert!(b.undo());
    assert_eq!(formula(&b, "A4").as_deref(), Some("SUM(A1:A3)"));
    assert_eq!(val(&b, "A4"), n(6.0));
    assert!(b.redo());
    assert_eq!(formula(&b, "A5").as_deref(), Some("SUM(A1:A4)"));

    b.delete(0, Axis::Rows, 0, 1).unwrap();
    assert_eq!(formula(&b, "A4").as_deref(), Some("SUM(A1:A3)"));
    assert_eq!(val(&b, "A4"), n(5.0));
    assert_eq!(formula(&b, "B1"), None);
}

#[test]
fn deleting_a_referenced_cell_gives_ref_error_and_undo_restores() {
    let mut b = book();
    put(&mut b, "A1", "4");
    put(&mut b, "A2", "5");
    put(&mut b, "B3", "=A1+A2");
    b.delete(0, Axis::Rows, 0, 1).unwrap();
    assert_eq!(formula(&b, "B2").as_deref(), Some("#REF!+A1"));
    assert_eq!(val(&b, "B2"), CellValue::Error("#REF!".into()));
    assert!(b.undo());
    assert_eq!(formula(&b, "B3").as_deref(), Some("A1+A2"));
    assert_eq!(val(&b, "B3"), n(9.0));
}

#[test]
fn column_insert_moves_references() {
    let mut b = book();
    put(&mut b, "A1", "3");
    put(&mut b, "B1", "=A1*2");
    b.insert(0, Axis::Cols, 0, 2).unwrap();
    assert_eq!(formula(&b, "D1").as_deref(), Some("C1*2"));
    assert_eq!(val(&b, "D1"), n(6.0));
}

#[test]
fn sheet_rename_rewrites_references() {
    let mut b = book();
    let second = b.add_sheet().unwrap();
    assert_eq!(b.sheet(second).unwrap().name, "Sheet2");
    b.enter(second, at("A1"), "21").unwrap();
    put(&mut b, "A1", "=Sheet2!A1*2");
    assert_eq!(val(&b, "A1"), n(42.0));
    b.rename_sheet(second, "Data 1").unwrap();
    assert_eq!(formula(&b, "A1").as_deref(), Some("'Data 1'!A1*2"));
    b.enter(second, at("A1"), "1").unwrap();
    assert_eq!(val(&b, "A1"), n(2.0));
    assert!(b.rename_sheet(second, "bad/name").is_err());
}

#[test]
fn circular_references_show_zero() {
    let mut b = book();
    put(&mut b, "A1", "=B1+1");
    put(&mut b, "B1", "=A1+1");
    assert_eq!(val(&b, "A1"), n(0.0));
    assert_eq!(b.cycles().len(), 2);
}

#[test]
fn broken_formula_is_rejected_and_nothing_changes() {
    let mut b = book();
    put(&mut b, "A1", "1");
    let r = b.enter(0, at("A1"), "=1+");
    assert!(matches!(r, Err(BookError::Entry(_))));
    assert_eq!(val(&b, "A1"), n(1.0));
    assert_eq!(b.undo_label(), Some("Typing"));
}

#[test]
fn typed_formats_and_style_changes_undo() {
    let mut b = book();
    put(&mut b, "A1", "12.5%");
    assert_eq!(b.cell_style(0, at("A1")).number_format, "0.00%");
    assert_eq!(b.shown(0, at("A1")).text.as_deref(), Some("12.50%"));
    // A cell that already has a format keeps it.
    put(&mut b, "A1", "1,000");
    assert_eq!(b.shown(0, at("A1")).text.as_deref(), Some("100000.00%"));

    let styles = b.workbook().styles.len();
    b.format_range(0, Rect::spanning(at("A1"), at("B2")), "Bold", |s| {
        s.bold = true
    })
    .unwrap();
    assert!(b.cell_style(0, at("B2")).bold);
    assert!(b.cell_style(0, at("A1")).bold);
    assert_eq!(b.cell_style(0, at("A1")).number_format, "0.00%");
    assert!(b.undo());
    assert!(!b.cell_style(0, at("B2")).bold);
    assert_eq!(b.workbook().styles.len(), styles);
    assert!(b.cell(0, at("B2")).is_none());
}

#[test]
fn autosum_and_stats() {
    let mut b = book();
    for (cell, v) in [("B2", "1"), ("B3", "2"), ("B4", "3"), ("C2", "x")] {
        put(&mut b, cell, v);
    }
    assert_eq!(b.autosum_formula(0, at("B5")), "=SUM(B2:B4)");
    put(&mut b, "D4", "5");
    assert_eq!(b.autosum_formula(0, at("E4")), "=SUM(D4)");
    assert_eq!(b.autosum_formula(0, at("H9")), "=SUM()");
    let written = b
        .autosum_rect(0, Rect::spanning(at("B2"), at("B4")))
        .unwrap();
    assert_eq!(written, Rect::cell(at("B5")));
    assert_eq!(val(&b, "B5"), n(6.0));

    let s = b.stats(0, Rect::spanning(at("B2"), at("C4")));
    assert_eq!(
        (s.count, s.numbers, s.sum, s.average),
        (4, 3, 6.0, Some(2.0))
    );
}

#[test]
fn volatile_formulas_use_the_clock() {
    let mut b = book();
    put(&mut b, "A1", "=TODAY()");
    // 2026-12-16
    assert_eq!(val(&b, "A1"), n(46_372.0));
}

#[test]
fn a_typed_date_widens_a_default_column_in_the_same_step() {
    let mut b = book();
    put(&mut b, "B2", "12/16/2026");
    assert_eq!(b.shown(0, at("B2")).text.as_deref(), Some("12/16/2026"));
    let width = b.sheet(0).unwrap().col_widths.get(&1).copied();
    assert!(width.is_some_and(|w| w > 10.0), "{width:?}");
    // Plain numbers do not widen; General shortens them instead.
    put(&mut b, "C2", "123456789012345");
    assert!(!b.sheet(0).unwrap().col_widths.contains_key(&2));
    b.undo();
    b.undo();
    assert!(b.sheet(0).unwrap().col_widths.is_empty());
    assert!(b.cell(0, at("B2")).is_none());
}

#[test]
fn sheet_moves_follow_edits_undo_redo_and_failed_steps() {
    use ed_grid::SheetMove;
    use ed_model::sheet_ops::SheetOp;
    let mut b = book();
    assert!(b.sheet_moves().is_empty());
    assert_eq!(b.add_sheet().unwrap(), 1);
    b.remove_sheet(0).unwrap();
    b.apply("move", &[SheetOp::MoveSheet { from: 0, to: 0 }])
        .unwrap();
    assert!(b.undo()); // the move
    assert!(b.undo()); // the removal comes back as an added sheet
    assert!(b.redo());
    // A failed step is rolled back: both halves are listed.
    let bad = [SheetOp::remove_sheet(0), SheetOp::remove_sheet(5)];
    assert!(b.apply("bad", &bad).is_err());
    assert_eq!(
        b.sheet_moves(),
        &[
            SheetMove::Added(1),
            SheetMove::Removed(0),
            SheetMove::Moved { from: 0, to: 0 },
            SheetMove::Moved { from: 0, to: 0 },
            SheetMove::Added(0),
            SheetMove::Removed(0),
            SheetMove::Removed(0),
            SheetMove::Added(0),
        ]
    );
    // Renames and cell edits are not moves.
    b.rename_sheet(0, "Data").unwrap();
    put(&mut b, "A1", "1");
    assert_eq!(b.sheet_moves().len(), 8);
}

#[test]
fn a_book_marked_unsaved_stays_modified_until_saved() {
    let mut b = book();
    assert!(!b.is_modified());
    b.mark_unsaved();
    assert!(b.is_modified());
    put(&mut b, "A1", "1");
    assert!(b.undo());
    assert!(b.is_modified());
    b.mark_saved();
    assert!(!b.is_modified());
}

#[test]
fn whole_columns_are_formatted_without_creating_cells() {
    let mut b = book();
    put(&mut b, "B2", "5");
    let col = Rect::spanning(
        at("B1"),
        CellRef {
            row: MAX_ROWS - 1,
            col: 1,
        },
    );
    b.format_range(0, col, "Bold", |s| s.bold = true).unwrap();
    b.format_range(0, col, "Size", |s| s.font_size = Some(20.0))
        .unwrap();
    assert_eq!(b.sheet(0).unwrap().cells.len(), 1);
    for cell in ["B2", "B900000"] {
        let s = b.cell_style(0, at(cell));
        assert!(s.bold && s.font_size == Some(20.0), "{cell}");
    }
    assert!(!b.cell_style(0, at("C2")).bold);
    // A new cell takes the column's format, and clearing it leaves nothing.
    put(&mut b, "B7", "x");
    assert!(b.cell_style(0, at("B7")).bold);
    b.clear(0, Rect::cell(at("B7"))).unwrap();
    assert!(b.cell(0, at("B7")).is_none());

    // A row crossing the column keeps the column's properties there.
    let row = Rect::spanning(
        at("A4"),
        CellRef {
            row: 3,
            col: MAX_COLS - 1,
        },
    );
    b.format_range(0, row, "Italic", |s| s.italic = true)
        .unwrap();
    let cross = b.cell_style(0, at("B4"));
    assert!(cross.bold && cross.italic);
    let beside = b.cell_style(0, at("ZZ4"));
    assert!(!beside.bold && beside.italic);
    // And a column crossing the row keeps the row's.
    let col_d = Rect {
        left: 3,
        right: 3,
        ..col
    };
    b.format_range(0, col_d, "Wrap", |s| s.wrap = true).unwrap();
    let cross = b.cell_style(0, at("D4"));
    assert!(cross.italic && cross.wrap);
    assert!(b.sheet(0).unwrap().cells.len() < 5);

    let before = b.workbook().clone();
    b.format_range(0, Rect::whole_sheet(), "Font", |s| {
        s.font_name = Some("Arial".into())
    })
    .unwrap();
    for cell in ["A1", "B2", "B4", "D4", "ZZ4", "XFD1048576"] {
        assert_eq!(b.font_of(b.cell_style(0, at(cell))).0, "Arial", "{cell}");
    }
    assert!(b.cell_style(0, at("B4")).bold && b.cell_style(0, at("ZZ4")).italic);
    // Still possible to insert, and each step undoes whole.
    b.insert(0, Axis::Cols, 1, 1).unwrap();
    assert!(b.cell_style(0, at("C2")).bold);
    assert!(b.undo());
    assert!(b.undo());
    assert_eq!(b.workbook(), &before);
}

#[test]
fn borders_go_on_the_edges_asked_for() {
    let mut b = book();
    let thin = Some(Border::default());
    let r = Rect::spanning(at("B2"), at("C3"));
    b.set_borders(0, r, BorderEdges::Outside, thin).unwrap();
    let edges = |b: &Book, cell: &str| {
        let e = b.cell_style(0, at(cell)).borders;
        [e.left, e.right, e.top, e.bottom].map(|e| e.is_some())
    };
    assert_eq!(edges(&b, "B2"), [true, false, true, false]);
    assert_eq!(edges(&b, "C3"), [false, true, false, true]);
    // Removing the borders of D2 also takes the line it shares with C2.
    b.set_borders(0, Rect::cell(at("D2")), BorderEdges::All, None)
        .unwrap();
    assert_eq!(edges(&b, "C2"), [false, false, true, false]);
    assert!(b.cell(0, at("D2")).is_none_or(|c| c.style.0 == 0));
    b.undo();
    b.undo();
    assert!(b.sheet(0).unwrap().cells.is_empty());
}

/// The app opens files on another thread.
#[test]
fn a_book_can_change_threads() {
    let mut b = Book::new();
    b.enter(0, CellRef { row: 0, col: 0 }, "=1+1").unwrap();
    let b = std::thread::spawn(move || b).join().unwrap();
    let value = b.value_at(0, CellRef { row: 0, col: 0 }).into_owned();
    assert_eq!(value, CellValue::Number(2.0));
}
