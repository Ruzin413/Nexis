//! Accepting suggestions into a book: one undo step, recalculation,
//! conflicts, and the structure counter.

use ed_grid::{AcceptError, Book};
use ed_model::sheet::{Cell, CellRef, CellValue, Workbook};
use ed_model::sheet_ops::{Axis, SheetOp, SheetTarget};
use ed_model::suggest::{Proposed, SuggestionId, Suggestions};

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn value(v: CellValue) -> Cell {
    Cell {
        value: v,
        ..Cell::default()
    }
}

fn formula(f: &str) -> Cell {
    Cell {
        formula: Some(f.into()),
        ..Cell::default()
    }
}

fn propose(book: &Book, ops: Vec<SheetOp>) -> (Suggestions<Workbook>, SuggestionId) {
    let mut copy = book.workbook().clone();
    let mut list = Suggestions::new();
    let id = list.propose(&mut copy, "Set cells", "AI", ops).unwrap();
    (list, id)
}

fn ops(list: &Suggestions<Workbook>, id: SuggestionId) -> Vec<&Proposed<Workbook>> {
    list.get(id).unwrap().ops().iter().collect()
}

fn table() -> Vec<SheetOp> {
    vec![
        SheetOp::set_cell(0, at(0, 0), value(CellValue::Text("Item".into()))),
        SheetOp::set_cell(0, at(1, 1), value(CellValue::Number(10.0))),
        SheetOp::set_cell(0, at(2, 1), value(CellValue::Number(20.0))),
        SheetOp::set_cell(0, at(3, 1), formula("SUM(B2:B3)")),
    ]
}

#[test]
fn accepting_is_one_undo_step_and_recalculates() {
    let mut book = Book::new();
    let (list, id) = propose(&book, table());
    book.accept_proposed("Set cells", &ops(&list, id)).unwrap();
    assert_eq!(
        book.cell(0, at(3, 1)).unwrap().value,
        CellValue::Number(30.0)
    );
    assert_eq!(book.undo_label(), Some("Set cells"));
    assert!(book.undo());
    assert!(book.workbook().sheets[0].cells.is_empty());
    assert!(!book.can_undo());
}

#[test]
fn a_changed_cell_is_a_conflict_and_nothing_lands() {
    let mut book = Book::new();
    let (list, id) = propose(&book, table());
    book.enter(0, at(2, 1), "7").unwrap();
    let before = book.workbook().clone();
    let error = book
        .accept_proposed("Set cells", &ops(&list, id))
        .unwrap_err();
    match error {
        AcceptError::Conflict(changed) => {
            assert_eq!(
                changed.target,
                SheetTarget::Cell {
                    sheet: 0,
                    at: at(2, 1)
                }
            )
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(book.workbook(), &before);
    assert_eq!(book.undo_label(), Some("Typing"));
}

#[test]
fn a_recalculated_formula_is_not_a_conflict() {
    let mut book = Book::new();
    book.enter(0, at(0, 0), "1").unwrap();
    book.enter(0, at(0, 1), "=A1*2").unwrap();
    let (list, id) = propose(&book, vec![SheetOp::set_cell(0, at(0, 1), formula("A1*3"))]);
    book.enter(0, at(0, 0), "5").unwrap();
    book.accept_proposed("Set B1", &ops(&list, id)).unwrap();
    assert_eq!(
        book.cell(0, at(0, 1)).unwrap().value,
        CellValue::Number(15.0)
    );
}

#[test]
fn the_structure_version_counts_moves_only() {
    let mut book = Book::new();
    assert_eq!(book.structure_version(), 0);
    book.enter(0, at(0, 0), "1").unwrap();
    book.format_range(0, ed_grid::Rect::cell(at(0, 0)), "Bold", |s| s.bold = true)
        .unwrap();
    assert_eq!(book.structure_version(), 0);
    book.insert(0, Axis::Rows, 0, 1).unwrap();
    assert_eq!(book.structure_version(), 1);
    book.undo();
    assert_eq!(book.structure_version(), 2);
    book.redo();
    book.rename_sheet(0, "Data").unwrap();
    book.add_sheet().unwrap();
    assert_eq!(book.structure_version(), 5);
    // Undoing a cell edit moves nothing.
    book.undo();
    book.undo();
    book.undo();
    assert_eq!(book.structure_version(), 8);
    book.undo();
    assert_eq!(book.structure_version(), 8);
}
