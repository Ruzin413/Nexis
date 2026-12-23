//! The open sheet, what is selected and how far each sheet is scrolled.

use ed_model::history::Document;
use ed_model::sheet::{Frozen, Spot};

use super::*;

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn range(top: u32, left: u32, bottom: u32, right: u32) -> CellRange {
    CellRange {
        top,
        left,
        bottom,
        right,
    }
}

fn three() -> Workbook {
    let mut wb = Workbook::default();
    for (i, name) in ["One", "दुई", "Three"].into_iter().enumerate() {
        wb.apply(&SheetOp::add_sheet(i, name)).unwrap();
    }
    wb
}

fn view(bytes: &[u8], sheet: usize) -> String {
    let xml = part_text(bytes, &format!("/xl/worksheets/sheet{sheet}.xml"));
    let (from, to) = (xml.find("<sheetViews").unwrap(), xml.find("</sheetViews>"));
    xml[from..to.unwrap()].to_owned()
}

#[test]
fn a_saved_workbook_opens_where_it_was() {
    let mut wb = three();
    wb.sheets[1].spot = Spot {
        active: at(9, 3),
        areas: vec![range(5, 1, 9, 3), range(20, 0, 20, 0)],
        corner: at(3, 1),
        open: true,
        selected: true,
    };
    wb.sheets[2].frozen = Frozen { rows: 1, cols: 0 };
    wb.sheets[2].spot = Spot {
        active: at(100, 2),
        corner: at(90, 1),
        ..Spot::default()
    };
    let bytes = save_new(&wb).unwrap();
    let book = part_text(&bytes, "/xl/workbook.xml");
    assert!(book.contains("activeTab=\"1\""), "{book}");
    let second = view(&bytes, 2);
    assert!(second.contains("topLeftCell=\"B4\""), "{second}");
    assert!(second.contains("tabSelected=\"1\""), "{second}");
    let selection = "<selection activeCell=\"D10\" sqref=\"B6:D10 A21\"/>";
    assert!(second.contains(selection), "{second}");
    let third = view(&bytes, 3);
    assert!(third.contains(" topLeftCell=\"B1\""), "{third}");
    let pane = "<pane ySplit=\"1\" topLeftCell=\"B91\" activePane=\"bottomLeft\" state=\"frozen\"/>\
                <selection pane=\"bottomLeft\" activeCell=\"C101\" sqref=\"C101\"/>";
    assert!(third.contains(pane), "{third}");
    let (back, file) = open(&bytes).unwrap();
    assert_eq!(back.sheets, wb.sheets);
    // The open sheet stays the same one when it moves.
    let mut moved = back.clone();
    moved.apply(&SheetOp::MoveSheet { from: 1, to: 2 }).unwrap();
    let saved = file.save(&moved).unwrap();
    assert!(part_text(&saved, "/xl/workbook.xml").contains("activeTab=\"2\""));
    assert_eq!(open(&saved).unwrap().0.sheets, moved.sheets);
}

#[test]
fn looking_at_another_sheet_changes_nothing_else() {
    let bytes = data_file("excel-page.xlsx");
    let (wb, file) = open(&bytes).unwrap();
    let mut new = wb.clone();
    new.sheets[0].spot.active = at(6, 2);
    let saved = file.save(&new).unwrap();
    assert_eq!(changed_parts(&bytes, &saved).len(), 1);
    assert_eq!(open(&saved).unwrap().0.sheets, new.sheets);
}

#[test]
fn the_selection_of_the_active_part_counts() {
    let read = |view: &str| {
        let bytes = split::with_view(view);
        open(&bytes).unwrap().0.sheets[0].spot.clone()
    };
    let spot = read(
        "<sheetView topLeftCell=\"A3\" workbookViewId=\"0\">\
         <pane xSplit=\"1\" ySplit=\"2\" topLeftCell=\"F9\" activePane=\"bottomRight\" state=\"frozen\"/>\
         <selection activeCell=\"A1\" sqref=\"A1\"/>\
         <selection pane=\"topRight\" activeCell=\"H1\" sqref=\"H1\"/>\
         <selection pane=\"bottomRight\" activeCell=\"G12\" activeCellId=\"1\" sqref=\"B2 G10:H12\"/>\
         </sheetView>",
    );
    assert_eq!((spot.active, spot.corner), (at(11, 6), at(8, 5)));
    assert_eq!(spot.areas, [range(9, 6, 11, 7), range(1, 1, 1, 1)]);
    // What makes no sense is left out.
    for view in [
        "<sheetView topLeftCell=\"x\" workbookViewId=\"0\"><selection activeCell=\"ZZZZ9\" sqref=\"?\"/></sheetView>",
        "<sheetView workbookViewId=\"0\"><selection sqref=\"A0:B99999999\"/></sheetView>",
        "<sheetView workbookViewId=\"0\"><selection/></sheetView>",
    ] {
        assert_eq!(read(view), Spot::default(), "{view}");
    }
}
