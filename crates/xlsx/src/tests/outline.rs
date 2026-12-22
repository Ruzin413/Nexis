//! Groups of rows and columns.

use ed_model::history::Document;
use ed_model::sheet_ops::{Axis, OutlineChange, change_outline};

use super::*;

fn change(wb: &mut Workbook, axis: Axis, c: OutlineChange) {
    for op in change_outline(&wb.sheets[0], 0, axis, c).unwrap() {
        wb.apply(&op).unwrap();
    }
}

fn grouped() -> Workbook {
    let mut wb = Workbook::default();
    wb.apply(&SheetOp::add_sheet(0, "Sheet1")).unwrap();
    let group = |first, last| OutlineChange::Group { first, last };
    change(&mut wb, Axis::Rows, group(1, 3));
    change(&mut wb, Axis::Rows, group(1, 7));
    change(&mut wb, Axis::Cols, group(2, 4));
    let inner = wb.sheets[0].outline.rows.group_at(1, 2).unwrap();
    change(&mut wb, Axis::Rows, OutlineChange::Fold(inner, true));
    let cols = wb.sheets[0].outline.cols.group_at(2, 1).unwrap();
    change(&mut wb, Axis::Cols, OutlineChange::Fold(cols, true));
    wb
}

#[test]
fn groups_are_written_as_excel_does_and_read_back() {
    let wb = grouped();
    let bytes = save_new(&wb).unwrap();
    let xml = part_text(&bytes, "/xl/worksheets/sheet1.xml");
    for tag in ["row", "col ", "sheetFormatPr"] {
        assert!(xml.contains(&format!("<{tag}")), "{xml}");
    }
    for wanted in [
        "outlineLevelRow=\"2\"",
        "outlineLevelCol=\"1\"",
        "<row r=\"2\" outlineLevel=\"2\" hidden=\"1\"/>",
        "<row r=\"5\" outlineLevel=\"1\" collapsed=\"1\"/>",
        "<row r=\"8\" outlineLevel=\"1\"/>",
    ] {
        assert!(xml.contains(wanted), "{wanted} in {xml}");
    }
    let (back, file) = open(&bytes).unwrap();
    assert_eq!(back.sheets[0].outline, wb.sheets[0].outline);
    assert_eq!(back.sheets[0].hidden_cols, wb.sheets[0].hidden_cols);
    assert_eq!(parts(&file.save(&back).unwrap()), parts(&bytes));

    // Totals above, then no groups at all.
    let mut new = back.clone();
    change(&mut new, Axis::Rows, OutlineChange::After(false));
    let saved = file.save(&new).unwrap();
    let xml = part_text(&saved, "/xl/worksheets/sheet1.xml");
    assert!(
        xml.contains("<sheetPr><outlinePr summaryBelow=\"0\"/></sheetPr>"),
        "{xml}"
    );
    let (again, _) = open(&saved).unwrap();
    assert_eq!(again.sheets[0].outline, new.sheets[0].outline);
    for axis in [Axis::Rows, Axis::Cols] {
        change(&mut new, axis, OutlineChange::Clear);
    }
    let saved = file.save(&new).unwrap();
    let xml = part_text(&saved, "/xl/worksheets/sheet1.xml");
    assert!(!xml.contains("outlineLevel") && !xml.contains("collapsed"));
    assert_eq!(open(&saved).unwrap().0.sheets[0], new.sheets[0]);
}
