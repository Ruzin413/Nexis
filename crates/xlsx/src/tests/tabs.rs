//! Colors of tabs and hidden sheets.

use ed_model::history::Document;
use ed_model::sheet::{SheetPart, SheetState, SheetTab};

use super::*;

fn set(wb: &mut Workbook, sheet: usize, state: SheetState, color: Option<u32>) {
    let part = SheetPart::Tab(SheetTab { state, color });
    wb.apply(&SheetOp::SetPart { sheet, part }).unwrap();
}

#[test]
fn colors_and_hidden_sheets_come_back() {
    let mut wb = Workbook::default();
    for (i, name) in ["बिक्री", "Hidden", "Deep"].into_iter().enumerate() {
        wb.apply(&SheetOp::add_sheet(i, name)).unwrap();
    }
    set(&mut wb, 0, SheetState::Hidden, None);
    set(&mut wb, 1, SheetState::Shown, Some(0x00B050));
    set(&mut wb, 2, SheetState::VeryHidden, Some(0xC00000));
    let bytes = save_new(&wb).unwrap();
    let (back, file) = open(&bytes).unwrap();
    let tabs = |wb: &Workbook| wb.sheets.iter().map(|s| s.tab).collect::<Vec<_>>();
    assert_eq!(tabs(&back), tabs(&wb));
    // Excel shows the first sheet unless told otherwise, and that is hidden.
    let book = part_text(&bytes, "/xl/workbook.xml");
    assert!(book.contains("activeTab=\"1\""), "{book}");

    // The other way round, in a file that is there already.
    let mut new = back.clone();
    set(&mut new, 0, SheetState::Shown, Some(0xFFC000));
    set(&mut new, 1, SheetState::Hidden, None);
    set(&mut new, 2, SheetState::Shown, Some(0xC00000));
    let bytes = file.save(&new).unwrap();
    assert_eq!(tabs(&open(&bytes).unwrap().0), tabs(&new));
    let book = part_text(&bytes, "/xl/workbook.xml");
    assert!(book.contains("activeTab=\"0\""), "{book}");
}

#[test]
fn a_color_keeps_what_else_the_sheet_says() {
    let bytes = data_file("excel-page.xlsx");
    let (wb, file) = open(&bytes).unwrap();
    for sheet in 0..wb.sheets.len() {
        let mut new = wb.clone();
        new.sheets[sheet].tab.color = Some(0x123456);
        let saved = file.save(&new).unwrap();
        let (back, _) = open(&saved).unwrap();
        assert_eq!(back.sheets[sheet], new.sheets[sheet]);
        assert_eq!(changed_parts(&bytes, &saved).len(), 1);
    }
}

#[test]
fn a_hidden_sheet_is_not_selected() {
    let bytes = data_file("excel-page.xlsx");
    let (mut wb, file) = open(&bytes).unwrap();
    wb.apply(&SheetOp::add_sheet(wb.sheets.len(), "More"))
        .unwrap();
    for sheet in &mut wb.sheets {
        sheet.tab.state = SheetState::Hidden;
    }
    wb.sheets.last_mut().unwrap().tab.state = SheetState::Shown;
    let saved = file.save(&wb).unwrap();
    for (name, bytes) in parts(&saved) {
        if name.starts_with("/xl/worksheets/sheet") {
            let text = String::from_utf8(bytes).unwrap();
            assert!(!text.contains("tabSelected"), "{name}");
        }
    }
}

/// openpyxl declares the prefix of `r:id` on every sheet, not on the root.
#[test]
fn a_new_sheet_declares_its_prefix() {
    const NS: &str =
        " xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"";
    let bytes = with_part("/xl/workbook.xml", |text| {
        assert!(text.contains(NS));
        let text = text.replace(NS, "");
        text.replace("<sheet ", &format!("<sheet{NS} "))
    });
    let (mut wb, file) = open(&bytes).unwrap();
    wb.apply(&SheetOp::add_sheet(0, "New")).unwrap();
    let saved = file.save(&wb).unwrap();
    let book = part_text(&saved, "/xl/workbook.xml");
    let sheets: Vec<&str> = book.split("<sheet ").skip(1).collect();
    assert_eq!(sheets.len(), wb.sheets.len());
    for sheet in sheets {
        let tag = sheet.split('>').next().unwrap();
        assert!(tag.contains("xmlns:r="), "{tag}");
    }
    assert_eq!(open(&saved).unwrap().0.sheets[0].name, "New");
}
