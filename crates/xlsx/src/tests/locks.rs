//! Links of cells, sparklines, and the protection of sheets and workbooks.

use ed_model::sheet::{
    BookProtection, CellLink, EditRange, Password, Permission, Spark, SparkBlanks, SparkColors,
    SparkEnd, SparkGroup, SparkKind, Style, StyleId,
};

use ed_model::history::Document;

use super::*;
use crate::XlsxFile;

fn range(top: u32, left: u32, bottom: u32, right: u32) -> CellRange {
    CellRange {
        top,
        left,
        bottom,
        right,
    }
}

fn link(at: CellRange, target: &str, tip: &str) -> CellLink {
    CellLink {
        range: at,
        target: target.into(),
        tip: tip.into(),
    }
}

fn book() -> Workbook {
    let mut wb = Workbook::default();
    for (i, name) in ["Sales", "बिक्री"].into_iter().enumerate() {
        wb.apply(&SheetOp::add_sheet(i, name)).unwrap();
    }
    wb
}

/// Saves `wb` new and over `file`; both must read back as `wb`.
fn there_and_back(wb: &Workbook, file: Option<&XlsxFile>) -> (Vec<u8>, XlsxFile) {
    let bytes = match file {
        Some(file) => file.save(wb).unwrap(),
        None => save_new(wb).unwrap(),
    };
    let (back, file) = open(&bytes).unwrap();
    for (a, b) in back.sheets.iter().zip(&wb.sheets) {
        assert_eq!(a.links, b.links);
        assert_eq!(a.sparks, b.sparks);
        assert_eq!(a.protection, b.protection);
    }
    assert_eq!(back.protection, wb.protection);
    // Nothing changed: nothing is written.
    assert_eq!(parts(&file.save(&back).unwrap()), parts(&bytes));
    (bytes, file)
}

#[test]
fn links_come_back_with_their_addresses() {
    let mut wb = book();
    wb.sheets[0].links = vec![
        link(
            range(0, 0, 0, 0),
            "https://example.com/?a=1&b=2#part",
            "Example",
        ),
        link(range(1, 0, 2, 1), "#'बिक्री'!B2", ""),
        link(
            range(4, 0, 4, 0),
            "mailto:someone@example.com?subject=Hi",
            "",
        ),
        link(range(5, 0, 5, 0), "https://example.com/?a=1&b=2", ""),
    ];
    let (bytes, file) = there_and_back(&wb, None);
    let xml = sheet_xml(&bytes);
    assert!(
        xml.contains("ref=\"A2:B3\" location=\"'बिक्री'!B2\"/>"),
        "{xml}"
    );
    let rels = part_text(&bytes, "/xl/worksheets/_rels/sheet1.xml.rels");
    // Two links share an address.
    assert_eq!(rels.matches("TargetMode=\"External\"").count(), 2, "{rels}");
    wb.sheets[0].links.clear();
    let (bytes, _) = there_and_back(&wb, Some(&file));
    assert!(!sheet_xml(&bytes).contains("hyperlink"));
}

#[test]
fn sparklines_come_back() {
    let mut wb = book();
    let spark = |row, source: &str| Spark {
        at: CellRef { row, col: 6 },
        source: source.into(),
    };
    let line = SparkGroup {
        min: SparkEnd::At(-1.5),
        max: SparkEnd::Shared,
        dates: Some("Sales!A1:F1".into()),
        blanks: SparkBlanks::Joined,
        weight: 2.25,
        axis: true,
        colors: SparkColors::new(0x123456, 0xABCDEF),
        ..SparkGroup::new(
            SparkKind::Line,
            vec![spark(1, "Sales!A2:F2"), spark(2, "'बिक्री'!A3:F3")],
        )
    };
    let wins = SparkGroup::new(SparkKind::WinLoss, vec![spark(3, "Sales!A4:F4")]);
    wb.sheets[0].sparks = vec![line, wins];
    let (_, file) = there_and_back(&wb, None);
    wb.sheets[0].sparks.remove(0);
    wb.sheets[0].sparks[0].kind = SparkKind::Column;
    wb.sheets[0].sparks[0].show_hidden = true;
    let (_, file) = there_and_back(&wb, Some(&file));
    wb.sheets[0].sparks.clear();
    let (bytes, _) = there_and_back(&wb, Some(&file));
    assert!(!sheet_xml(&bytes).contains("extLst"));
}

#[test]
fn protection_comes_back_and_its_passwords_still_fit() {
    let mut wb = book();
    let p = &mut wb.sheets[0].protection;
    p.on = true;
    p.password = Password::new("नमस्ते");
    p.permit(Permission::SelectLocked, false);
    p.permit(Permission::Sort, true);
    p.permit(Permission::Objects, true);
    p.edit_ranges = vec![
        EditRange {
            name: "Prices".into(),
            ranges: vec![range(1, 1, 5, 1), range(1, 3, 5, 3)],
            password: Some(Password::Old(0xCBEB)),
        },
        EditRange {
            name: "Notes".into(),
            ranges: vec![range(0, 5, 9, 5)],
            password: None,
        },
    ];
    wb.protection = BookProtection {
        structure: true,
        windows: false,
        password: Password::new("book"),
    };
    let (bytes, file) = there_and_back(&wb, None);
    let (back, _) = open(&bytes).unwrap();
    let p = &back.sheets[0].protection;
    assert!(p.opens("नमस्ते") && !p.opens("other"));
    let prices = p.edit_ranges[0].password.as_ref();
    assert!(prices.is_some_and(|p| p.fits("test") && !p.fits("Test")));
    assert!(back.protection.opens("book"));

    // The password stays when something else changes.
    let password = wb.sheets[0].protection.password.clone();
    wb.sheets[0].protection.permit(Permission::Filter, true);
    let (_, file) = there_and_back(&wb, Some(&file));
    assert_eq!(wb.sheets[0].protection.password, password);
    wb.sheets[0].protection = Default::default();
    wb.protection = Default::default();
    let (bytes, _) = there_and_back(&wb, Some(&file));
    assert!(!sheet_xml(&bytes).contains("rotect"));
    assert!(!part_text(&bytes, "/xl/workbook.xml").contains("rotect"));
}

#[test]
fn what_is_locked_is_part_of_a_cells_format() {
    let mut wb = book();
    wb.styles = vec![
        Style::default(),
        Style {
            unlocked: true,
            wrap: true,
            ..Style::default()
        },
        Style {
            formula_hidden: true,
            ..Style::default()
        },
    ];
    let cell = |n: f64, style| Cell {
        value: CellValue::Number(n),
        style: StyleId(style),
        ..Cell::default()
    };
    for i in 0..3 {
        let at = CellRef { row: i, col: 0 };
        wb.sheets[0].cells.insert(at, cell(f64::from(i), i));
    }
    let bytes = save_new(&wb).unwrap();
    let (mut back, file) = open(&bytes).unwrap();
    let state = |wb: &Workbook| {
        let s = &wb.sheets[0];
        let of = |i| {
            let style = &wb.styles[s.cells[&CellRef { row: i, col: 0 }].style.0 as usize];
            (style.unlocked, style.formula_hidden, style.wrap)
        };
        [of(0), of(1), of(2)]
    };
    assert_eq!(state(&back), state(&wb));
    // Locked again.
    let i = back.sheets[0].cells[&CellRef { row: 1, col: 0 }].style.0 as usize;
    back.styles[i].unlocked = false;
    let (again, _) = open(&file.save(&back).unwrap()).unwrap();
    assert_eq!(state(&again)[1], (false, false, true));
}
