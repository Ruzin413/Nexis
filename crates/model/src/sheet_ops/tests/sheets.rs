use super::*;
use crate::sheet::{DefinedName, SheetState, SheetTab, Table, TableColumn};

/// The formula crate rewrites formulas for real; here text is enough.
fn rewrite(formula: &str, _: &str, change: &StructureChange<'_>) -> Option<String> {
    let text = match change {
        StructureChange::SheetRenamed { old, new } => {
            formula.replace(&format!("{old}!"), &format!("'{new}'!"))
        }
        StructureChange::Tables(changes) => {
            changes.iter().fold(formula.to_owned(), |text, c| match c {
                TableChange::Renamed { old, new } => {
                    text.replace(&format!("{old}["), &format!("{new}["))
                }
                _ => text,
            })
        }
        _ => return None,
    };
    (text != formula).then_some(text)
}

fn hidden(state: SheetState) -> SheetPart {
    SheetPart::Tab(SheetTab { state, color: None })
}

#[test]
fn one_sheet_always_shows() {
    let mut wb = workbook();
    while wb.sheets.len() > 1 {
        wb.apply(&SheetOp::remove_sheet(1)).unwrap();
    }
    wb.apply(&SheetOp::add_sheet(1, "दूसरा")).unwrap();
    let hide = |sheet| SheetOp::SetPart {
        sheet,
        part: hidden(SheetState::Hidden),
    };
    let undo = wb.apply(&hide(0)).unwrap();
    let before = wb.clone();
    assert_eq!(wb.apply(&hide(1)).unwrap_err(), SheetError::LastSheet);
    assert_eq!(wb, before);
    // A color alone hides nothing.
    let part = SheetPart::Tab(SheetTab {
        color: Some(0xFF0000),
        ..SheetTab::default()
    });
    wb.apply(&SheetOp::SetPart { sheet: 1, part }).unwrap();
    wb.apply(&undo).unwrap();
    wb.apply(&hide(1)).unwrap();
}

#[test]
fn copies_count_on_and_fit() {
    let mut wb = workbook();
    let mut copy = |name: &str| {
        wb.sheets[0].name = name.into();
        free_copy_name(&wb, name)
    };
    assert_eq!(copy("Sales"), "Sales (2)");
    assert_eq!(copy("Sales (2)"), "Sales (3)");
    assert_eq!(copy("(2)"), "(2) (2)");
    // 31 letters is the most a name has.
    let long = "बिक्री".repeat(5);
    let new = copy(&long);
    assert!(new.ends_with(" (2)") && new.encode_utf16().count() <= MAX_SHEET_NAME);
    check_sheet_name(&new).unwrap();
}

#[test]
fn a_copy_speaks_of_itself() {
    let mut wb = Workbook::default();
    for name in ["Data", "Other"] {
        let op = SheetOp::add_sheet(wb.sheets.len(), name);
        wb.apply(&op).unwrap();
    }
    let formula = |text: &str| Cell {
        formula: Some(text.into()),
        ..Cell::default()
    };
    let at = |row| CellRef { row, col: 5 };
    let s = &mut wb.sheets[0];
    s.cells.insert(at(0), formula("Data!A1+Other!A1"));
    s.cells.insert(at(1), formula("SUM(Sales[Amount])"));
    s.tables.push(Table {
        id: 7,
        name: "Sales".into(),
        range: range(0, 0, 3, 0),
        header: true,
        columns: vec![TableColumn {
            id: 1,
            name: "Amount".into(),
            ..TableColumn::default()
        }],
        ..Table::default()
    });
    let name = |name: &str, formula: &str, sheet| DefinedName {
        name: name.into(),
        formula: formula.into(),
        sheet,
        ..DefinedName::default()
    };
    wb.names = vec![
        name("Rate", "Data!B1", None),
        name("Far", "Other!B1", None),
        name("Own", "Data!C1", Some(0)),
        name("Theirs", "Other!C1", Some(1)),
    ];
    let before = wb.clone();
    let ops = copy_sheet(&wb, 0, 1, rewrite).unwrap();
    let undo = wb.apply(&SheetOp::Batch(ops)).unwrap();

    let all: Vec<&str> = wb.sheets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(all, ["Data", "Data (2)", "Other"]);
    assert_eq!(wb.sheets[0], before.sheets[0]);
    let text = |row| wb.sheets[1].cells[&at(row)].formula.clone().unwrap();
    assert_eq!(text(0), "'Data (2)'!A1+Other!A1");
    let table = &wb.sheets[1].tables[0];
    assert!(table.name != "Sales" && table.id != 7);
    assert_eq!(text(1), format!("SUM({}[Amount])", table.name));
    let names: Vec<(&str, &str, Option<usize>)> = wb
        .names
        .iter()
        .map(|n| (n.name.as_str(), n.formula.as_str(), n.sheet))
        .collect();
    let expected = [
        ("Rate", "Data!B1", None),
        ("Far", "Other!B1", None),
        ("Own", "Data!C1", Some(0)),
        ("Theirs", "Other!C1", Some(2)),
        ("Rate", "'Data (2)'!B1", Some(1)),
        ("Own", "'Data (2)'!C1", Some(1)),
    ];
    assert_eq!(names, expected);
    wb.apply(&undo).unwrap();
    assert_eq!(wb, before);
}
