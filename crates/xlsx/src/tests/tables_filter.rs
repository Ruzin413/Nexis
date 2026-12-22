//! Lists filtered by conditions in cells.

use ed_model::history::Document;
use ed_model::sheet::{DefinedName, Lines, SheetPart};

use super::*;

fn filtered() -> Workbook {
    let mut wb = Workbook::default();
    wb.apply(&SheetOp::add_sheet(0, "Sheet1")).unwrap();
    let mut hidden = Lines::default();
    hidden.push(2, 3, ());
    let part = SheetPart::HiddenRows(hidden);
    wb.apply(&SheetOp::SetPart { sheet: 0, part }).unwrap();
    let name = |name: &str, formula: &str| DefinedName {
        name: name.into(),
        sheet: Some(0),
        formula: formula.into(),
        hidden: true,
    };
    let names = vec![
        name("_xlnm._FilterDatabase", "Sheet1!$A$1:$B$5"),
        name("_xlnm.Criteria", "Sheet1!$E$1:$E$2"),
    ];
    wb.apply(&SheetOp::SetNames(names)).unwrap();
    wb
}

#[test]
fn the_list_is_marked_and_read_back() {
    let wb = filtered();
    let bytes = save_new(&wb).unwrap();
    let sheet = |bytes: &[u8]| part_text(bytes, "/xl/worksheets/sheet1.xml");
    let xml = sheet(&bytes);
    assert!(xml.contains("<sheetPr filterMode=\"1\"/>"), "{xml}");
    let (back, file) = open(&bytes).unwrap();
    let sorted = |wb: &Workbook| {
        let mut names = wb.names.clone();
        names.sort_by(|a, b| a.name.cmp(&b.name));
        names
    };
    assert_eq!(sorted(&back), sorted(&wb));
    assert_eq!(back.sheets[0].hidden_rows, wb.sheets[0].hidden_rows);
    assert_eq!(parts(&file.save(&back).unwrap()), parts(&bytes));

    // Showing all rows again takes the mark and the names away.
    let mut new = back.clone();
    new.names.clear();
    new.sheets[0].hidden_rows = Lines::default();
    let saved = file.save(&new).unwrap();
    assert!(!sheet(&saved).contains("filterMode"));
    let (again, _) = open(&saved).unwrap();
    assert_eq!(again.names, []);

    // Without the mark the name is left over from an earlier filter.
    let old = file.save(&Workbook {
        names: Vec::new(),
        ..back.clone()
    });
    assert_eq!(open(&old.unwrap()).unwrap().0.names, []);
}
