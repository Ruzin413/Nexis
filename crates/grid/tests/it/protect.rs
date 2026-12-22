//! What protected sheets and workbooks refuse.

use ed_grid::{Book, Rect};
use ed_model::sheet::{
    CellRef, CellValue, EditRange, Password, Permission, SheetPart, SheetProtection, SheetState,
    SheetTab,
};
use ed_model::sheet_ops::{Axis, SheetOp};

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn cells(top: u32, left: u32, bottom: u32, right: u32) -> Rect {
    Rect {
        top,
        left,
        bottom,
        right,
    }
}

/// Column A holds numbers; B1:B3 are unlocked.
fn book(change: impl FnOnce(&mut SheetProtection)) -> Book {
    let mut b = Book::new();
    for i in 0..4 {
        b.enter(0, at(i, 0), &(10 - i).to_string()).unwrap();
    }
    b.enter(0, at(5, 0), "=SUM(A1:A4)").unwrap();
    b.set_locked(0, &[cells(0, 1, 2, 1)], Some(false), None)
        .unwrap();
    b.set_locked(0, &[cells(5, 0, 5, 0)], None, Some(true))
        .unwrap();
    let mut p = SheetProtection {
        on: true,
        ..SheetProtection::default()
    };
    change(&mut p);
    b.protect_sheet(0, p).unwrap();
    b
}

fn number(b: &Book, at: CellRef) -> Option<f64> {
    match b.cell(0, at)?.value {
        CellValue::Number(n) => Some(n),
        _ => None,
    }
}

#[test]
fn only_unlocked_cells_take_text() {
    let mut b = book(|_| {});
    assert!(!b.can_edit(0, at(0, 0)) && b.can_edit(0, at(0, 1)));
    let refused = b.enter(0, at(0, 0), "नमस्ते").unwrap_err().to_string();
    assert!(refused.contains("protected"), "{refused}");
    b.enter(0, at(0, 1), "नमस्ते").unwrap();
    assert_eq!(number(&b, at(0, 0)), Some(10.0));
    // One locked cell among several: none changes.
    assert!(b.clear(0, cells(0, 0, 2, 1)).is_err());
    assert_eq!(b.edit_text(0, at(0, 1)), "नमस्ते");
    assert!(b.hides_formula(0, at(5, 0)));
    // Nobody unlocks a cell while it is protected.
    assert!(
        b.set_locked(0, &[cells(0, 0, 0, 0)], Some(false), None)
            .is_err()
    );
}

#[test]
fn undo_and_redo_go_through_the_protection() {
    let mut b = book(|p| p.permit(Permission::InsertRows, true));
    b.insert(0, Axis::Rows, 1, 2).unwrap();
    assert_eq!(number(&b, at(3, 0)), Some(9.0));
    // Rows may come and not go, but taking back is always possible.
    assert!(b.delete(0, Axis::Rows, 1, 1).is_err());
    assert!(b.undo());
    assert_eq!(number(&b, at(1, 0)), Some(9.0));
    assert!(b.redo());
    assert!(b.undo());
    // Before the protection, and after it again.
    assert!(b.undo());
    assert!(!b.is_protected(0));
    b.enter(0, at(0, 0), "1").unwrap();
    assert!(b.undo() && b.can_redo());
}

#[test]
fn each_permission_opens_its_own_door() {
    let bold = |b: &mut Book| b.format_ranges(0, &[cells(0, 0, 0, 0)], "Bold", |s| s.bold = true);
    assert!(bold(&mut book(|_| {})).is_err());
    assert!(bold(&mut book(|p| p.permit(Permission::FormatCells, true))).is_ok());
    let width = |b: &mut Book| b.set_col_width(0, 0, Some(20.0));
    assert!(width(&mut book(|_| {})).is_err());
    assert!(width(&mut book(|p| p.permit(Permission::FormatColumns, true))).is_ok());
    let hide = SheetOp::SetPart {
        sheet: 0,
        part: SheetPart::Links(Vec::new()),
    };
    assert!(book(|_| {}).apply("", std::slice::from_ref(&hide)).is_err());
    let mut b = book(|p| p.permit(Permission::InsertLinks, true));
    assert!(b.apply("", &[hide]).is_ok());
}

#[test]
fn a_range_opens_with_its_password() {
    let mut b = book(|p| {
        p.edit_ranges = vec![
            EditRange {
                name: "Free".into(),
                ranges: vec![cells(0, 0, 0, 0).into()],
                password: None,
            },
            EditRange {
                name: "Secret".into(),
                ranges: vec![cells(1, 0, 1, 0).into()],
                password: Password::new("क"),
            },
        ];
    });
    b.enter(0, at(0, 0), "5").unwrap();
    assert!(b.enter(0, at(1, 0), "5").is_err());
    assert!(b.enter(0, at(2, 0), "5").is_err());
}

#[test]
fn a_protected_workbook_keeps_its_sheets() {
    let mut b = Book::new();
    b.add_sheet().unwrap();
    b.protect_book("one").unwrap();
    assert!(b.add_sheet().is_err());
    assert!(b.rename_sheet(0, "Other").is_err());
    assert!(b.remove_sheet(0).is_err());
    let hide = SheetPart::Tab(SheetTab {
        state: SheetState::Hidden,
        color: None,
    });
    let hide = SheetOp::SetPart {
        sheet: 0,
        part: hide,
    };
    assert!(b.apply("Hide", &[hide]).is_err());
    b.enter(0, at(0, 0), "1").unwrap();
    assert!(!b.unprotect_book("two").unwrap());
    assert!(b.unprotect_book("one").unwrap());
    b.add_sheet().unwrap();
    assert_eq!(b.sheet_count(), 3);
}

#[test]
fn a_sheet_opens_with_its_password_only() {
    let mut b = book(|p| p.password = Password::new("Pass"));
    assert!(!b.unprotect_sheet(0, "pass").unwrap());
    assert!(b.is_protected(0));
    assert!(b.unprotect_sheet(0, "Pass").unwrap());
    b.enter(0, at(0, 0), "1").unwrap();
}
