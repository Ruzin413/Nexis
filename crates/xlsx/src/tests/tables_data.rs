//! Data tables.

use std::sync::Arc;

use ed_model::history::Document;
use ed_model::sheet::Spill;

use super::*;

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn put(wb: &mut Workbook, row: u32, col: u32, value: f64, formula: Option<&str>) {
    let cell = Cell {
        value: CellValue::Number(value),
        formula: formula.map(str::to_owned),
        ..Cell::default()
    };
    wb.sheets[0].cells.insert(at(row, col), cell);
}

#[test]
fn data_tables_are_written_and_read_back() {
    let mut wb = Workbook::default();
    wb.apply(&SheetOp::add_sheet(0, "Sheet1")).unwrap();
    put(&mut wb, 0, 0, 3.0, None);
    put(&mut wb, 0, 1, 4.0, None);
    // B3 is the corner: along the top for B1, down the side for A1.
    put(&mut wb, 2, 1, 12.0, Some("A1*B1"));
    for (row, col, v) in [(2, 2, 5.0), (2, 3, 6.0), (3, 1, 1.0), (4, 1, 2.0)] {
        put(&mut wb, row, col, v, None);
    }
    put(&mut wb, 3, 2, 5.0, Some("TABLE(B1,A1,B3:D3,B3:B5)"));
    let values = [5.0, 6.0, 10.0, 12.0].map(CellValue::Number).to_vec();
    let spill = Spill {
        rows: 2,
        cols: 2,
        values,
    };
    wb.sheets[0].cells.get_mut(&at(3, 2)).unwrap().spill = Some(Arc::new(spill));

    let bytes = save_new(&wb).unwrap();
    let xml = part_text(&bytes, "/xl/worksheets/sheet1.xml");
    let wanted = r#"<c r="C4"><f t="dataTable" ref="C4:D5" dt2D="1" dtr="1" r1="B1" r2="A1"/><v>5</v></c><c r="D4"><v>6</v></c>"#;
    assert!(xml.contains(wanted), "{xml}");
    let (back, file) = open(&bytes).unwrap();
    assert_eq!(back.sheets[0].cells, wb.sheets[0].cells);
    assert_eq!(parts(&file.save(&back).unwrap()), parts(&bytes));

    // One input, as Excel writes it for a column and for a row.
    for (own, formula) in [
        (r#"dt2D="0" dtr="0" r1="A1""#, "TABLE(,A1,B3:D3,B3:B5)"),
        (r#"dt2D="0" dtr="1" r1="A1""#, "TABLE(A1,,B3:D3,B3:B5)"),
    ] {
        let mut other = wb.clone();
        let cell = other.sheets[0].cells.get_mut(&at(3, 2)).unwrap();
        cell.formula = Some(formula.into());
        let bytes = file.save(&other).unwrap();
        assert!(part_text(&bytes, "/xl/worksheets/sheet1.xml").contains(own));
        assert_eq!(
            open(&bytes).unwrap().0.sheets[0].cells,
            other.sheets[0].cells
        );
    }

    // Out of its place it is only what it shows.
    let mut lost = wb.clone();
    let cell = lost.sheets[0].cells.get_mut(&at(3, 2)).unwrap();
    cell.formula = Some("TABLE(,A1,B2:D2,B3:B5)".into());
    let xml = part_text(&save_new(&lost).unwrap(), "/xl/worksheets/sheet1.xml");
    assert!(!xml.contains("TABLE") && !xml.contains("dataTable"));
}
