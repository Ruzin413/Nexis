//! Scenarios of a sheet.

use ed_model::history::Document;
use ed_model::sheet::{Scenario, Scenarios};

use super::*;

#[test]
fn scenarios_are_written_and_read_back() {
    let mut wb = Workbook::default();
    wb.apply(&SheetOp::add_sheet(0, "Sheet1")).unwrap();
    let at = |row, col| CellRef { row, col };
    let one = |name: &str, rate: &str| Scenario {
        name: name.into(),
        note: "दर & \"rate\"".into(),
        cells: vec![(at(0, 1), rate.into()), (at(1, 1), "राम".into())],
        locked: true,
        ..Scenario::default()
    };
    let all = Scenarios {
        list: vec![one("Good", "0.05"), one("खराब", "0.12")],
        shown: Some(1),
        results: vec![at(4, 1).into()],
    };
    wb.sheets[0].scenarios = all.clone();
    let bytes = save_new(&wb).unwrap();
    let xml = part_text(&bytes, "/xl/worksheets/sheet1.xml");
    for wanted in [
        "current=\"1\" show=\"1\" sqref=\"B5\"",
        "<scenario name=\"Good\" locked=\"1\" count=\"2\"",
        "<inputCells r=\"B1\" val=\"0.05\"/>",
    ] {
        assert!(xml.contains(wanted), "{wanted} in {xml}");
    }
    let (mut back, file) = open(&bytes).unwrap();
    assert_eq!(back.sheets[0].scenarios, all);
    assert_eq!(parts(&file.save(&back).unwrap()), parts(&bytes));

    // Taken away, the element goes as well.
    back.sheets[0].scenarios = Scenarios::default();
    let saved = file.save(&back).unwrap();
    assert!(!part_text(&saved, "/xl/worksheets/sheet1.xml").contains("cenario"));
}
