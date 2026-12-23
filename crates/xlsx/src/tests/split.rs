//! Bars that divide the window, with the values real Excel wrote for a
//! window split at 96 and 43.2 points.

use ed_model::sheet::{Frozen, Split};

use super::*;

const VIEW: &str = "<sheetView tabSelected=\"1\" topLeftCell=\"B2\" workbookViewId=\"0\">\
<pane xSplit=\"2328\" ySplit=\"1152\" topLeftCell=\"E10\"/>\
<selection pane=\"topRight\"/><selection pane=\"bottomLeft\"/>\
<selection pane=\"bottomRight\" activeCell=\"F11\" sqref=\"F11\"/></sheetView>";

pub(super) fn with_view(view: &str) -> Vec<u8> {
    with_part("/xl/worksheets/sheet1.xml", |_| {
        format!(
            "<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">\
<sheetViews>{view}</sheetViews><sheetData/></worksheet>"
        )
    })
}

#[test]
fn bars_of_excel_are_read_and_left_alone() {
    let (mut wb, file) = open(&with_view(VIEW)).unwrap();
    let split = Split {
        x: 96 * 20,
        y: 864,
        first: at("B2"),
        rest: at("E10"),
    };
    assert_eq!(wb.sheets[0].screen.split, Some(split));
    assert_eq!(wb.sheets[0].frozen, Frozen::default());
    wb.sheets[0].cells.insert(at("A1"), Default::default());
    assert!(sheet_xml(&file.save(&wb).unwrap()).contains(VIEW));
}

#[test]
fn bars_are_written_moved_and_taken_away() {
    let (mut wb, file) = open(&with_view("<sheetView workbookViewId=\"0\"/>")).unwrap();
    assert_eq!(wb.sheets[0].screen.split, None);
    let mut split = Split {
        x: 0,
        y: 864,
        first: at("A1"),
        rest: at("C30"),
    };
    wb.sheets[0].screen.split = Some(split);
    let bytes = file.save(&wb).unwrap();
    let xml = sheet_xml(&bytes);
    // Both parts show the same columns, from the first one's on.
    let pane = "<pane ySplit=\"1152\" topLeftCell=\"A30\" activePane=\"bottomLeft\"/>";
    assert!(xml.contains(pane), "{xml}");
    assert!(xml.contains("<sheetView topLeftCell=\"A1\"") || xml.contains(" topLeftCell=\"A1\">"));
    let (mut wb, file) = open(&bytes).unwrap();
    split.rest = at("A30");
    assert_eq!(wb.sheets[0].screen.split, Some(split));

    wb.sheets[0].screen.split = None;
    wb.sheets[0].frozen = Frozen { rows: 1, cols: 0 };
    let bytes = file.save(&wb).unwrap();
    assert!(!sheet_xml(&bytes).contains("1152"));
    let (back, _) = open(&bytes).unwrap();
    assert_eq!(back.sheets[0].screen.split, None);
    assert_eq!(back.sheets[0].frozen.rows, 1);
}

#[test]
fn bars_that_make_no_sense_are_none() {
    for pane in [
        "<pane/>",
        "<pane xSplit=\"-5\"/>",
        "<pane xSplit=\"300\" ySplit=\"NaN\"/>",
    ] {
        let view = format!("<sheetView workbookViewId=\"0\">{pane}</sheetView>");
        let (wb, _) = open(&with_view(&view)).unwrap();
        assert_eq!(wb.sheets[0].screen.split, None, "{pane}");
    }
}
