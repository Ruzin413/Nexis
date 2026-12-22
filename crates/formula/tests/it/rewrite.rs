//! Reference rewriting, checked against what Excel does to formulas when
//! rows and columns are inserted or deleted, sheets renamed, or cells copied.

use ed_formula::{
    StructuralChange, apply_structural_change, delete_sheet, parse, rename_sheet, shift_relative,
};

fn change(formula: &str, change: StructuralChange) -> String {
    let mut e = parse(formula).unwrap();
    apply_structural_change(&mut e, "Sheet1", "Sheet1", change);
    e.to_string()
}

// Zero-based: row 3 in Excel is `at: 2`.
const INSERT_ROW_3: StructuralChange = StructuralChange::InsertRows { at: 2, count: 1 };
const DELETE_ROW_3: StructuralChange = StructuralChange::DeleteRows { at: 2, count: 1 };

#[test]
fn inserting_rows() {
    assert_eq!(
        change("SUM(A2:A5)", INSERT_ROW_3),
        "SUM(A2:A6)",
        "range grows"
    );
    assert_eq!(
        change("SUM(A3:A5)", INSERT_ROW_3),
        "SUM(A4:A6)",
        "insert at the top moves it"
    );
    assert_eq!(
        change("SUM(A1:A2)", INSERT_ROW_3),
        "SUM(A1:A2)",
        "insert below leaves it"
    );
    assert_eq!(
        change("$A$3+A2", INSERT_ROW_3),
        "$A$4+A2",
        "absolute references move too"
    );
    assert_eq!(change("SUM(A:A)", INSERT_ROW_3), "SUM(A:A)");
    assert_eq!(change("SUM(2:5)", INSERT_ROW_3), "SUM(2:6)");
    assert_eq!(
        change("A1048576", StructuralChange::InsertRows { at: 0, count: 1 }),
        "#REF!",
        "pushed off the sheet"
    );
    assert_eq!(
        change(
            "SUM(A1:A1048576)",
            StructuralChange::InsertRows { at: 5, count: 1 }
        ),
        "SUM(A1:A1048576)"
    );
}

#[test]
fn deleting_rows() {
    assert_eq!(
        change("SUM(A2:A5)", DELETE_ROW_3),
        "SUM(A2:A4)",
        "range shrinks"
    );
    assert_eq!(change("A3", DELETE_ROW_3), "#REF!");
    assert_eq!(change("A4*2", DELETE_ROW_3), "A3*2");
    assert_eq!(change("A2", DELETE_ROW_3), "A2");
    assert_eq!(
        change(
            "SUM(A2:A5)",
            StructuralChange::DeleteRows { at: 1, count: 4 }
        ),
        "SUM(#REF!)"
    );
    assert_eq!(
        change(
            "SUM(A2:A5)",
            StructuralChange::DeleteRows { at: 0, count: 2 }
        ),
        "SUM(A1:A3)"
    );
    assert_eq!(
        change(
            "SUM(A2:A5)",
            StructuralChange::DeleteRows { at: 3, count: 10 }
        ),
        "SUM(A2:A3)"
    );
}

#[test]
fn columns() {
    let insert_b = StructuralChange::InsertColumns { at: 1, count: 1 };
    let delete_b = StructuralChange::DeleteColumns { at: 1, count: 1 };
    assert_eq!(change("B1+A1", insert_b), "C1+A1");
    assert_eq!(change("SUM(A1:C1)", insert_b), "SUM(A1:D1)");
    assert_eq!(change("SUM(B:C)", insert_b), "SUM(C:D)");
    assert_eq!(change("SUM(1:1)", insert_b), "SUM(1:1)");
    assert_eq!(change("B1", delete_b), "#REF!");
    assert_eq!(change("SUM(A1:C1)", delete_b), "SUM(A1:B1)");
}

#[test]
fn only_the_changed_sheet_is_affected() {
    let mut e = parse("A3+Data!A3+'data'!B3").unwrap();
    apply_structural_change(&mut e, "Sheet1", "Data", INSERT_ROW_3);
    assert_eq!(e.to_string(), "A3+Data!A4+data!B4");

    let mut e = parse("A3+Sheet1!A3").unwrap();
    apply_structural_change(&mut e, "Other", "Sheet1", INSERT_ROW_3);
    assert_eq!(e.to_string(), "A3+Sheet1!A4");

    let mut e = parse("Sheet2!A3").unwrap();
    apply_structural_change(&mut e, "Sheet1", "Sheet2", DELETE_ROW_3);
    assert_eq!(e.to_string(), "Sheet2!#REF!");
}

#[test]
fn renaming_and_deleting_sheets() {
    let mut e = parse("SUM(Old!A1:B2)+old!C1+A1").unwrap();
    rename_sheet(&mut e, "OLD", "New Name");
    assert_eq!(e.to_string(), "SUM('New Name'!A1:B2)+'New Name'!C1+A1");

    let mut e = parse("'New Name'!A1+B1").unwrap();
    delete_sheet(&mut e, "new name");
    assert_eq!(e.to_string(), "#REF!+B1");
}

#[test]
fn copying_shifts_relative_parts() {
    // Copy from C5 to D7: two rows down, one column right.
    let mut e = parse("A1+$B$1+B$2+$C3+SUM(A1:B2)").unwrap();
    shift_relative(&mut e, 2, 1);
    assert_eq!(e.to_string(), "B3+$B$1+C$2+$C5+SUM(B3:C4)");

    let mut e = parse("A1+SUM(A:A)+SUM(1:1)").unwrap();
    shift_relative(&mut e, -1, 0);
    assert_eq!(e.to_string(), "#REF!+SUM(A:A)+SUM(#REF!)");

    let mut e = parse("SUM(A$5:A6)").unwrap();
    shift_relative(&mut e, -3, 0);
    assert_eq!(e.to_string(), "SUM(A3:A$5)", "corners are reordered");
}
