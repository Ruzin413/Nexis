use ed_ai_tools::ColumnMatch;
use ed_grid::Book;
use ed_model::sheet::{Border, Borders};

use super::*;

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn book(rows: &[&[&str]]) -> Workbook {
    let mut book = Book::new();
    for (r, row) in rows.iter().enumerate() {
        for (c, text) in row.iter().enumerate().filter(|t| !t.1.is_empty()) {
            book.enter(0, at(r as u32, c as u32), text).unwrap();
        }
    }
    book.workbook().clone()
}

fn paint(wb: &mut Workbook, row: u32, cols: std::ops::Range<u32>, style: Style) {
    let id = StyleId(wb.styles.len() as u32);
    wb.apply(&SheetOp::AddStyle(style)).unwrap();
    for col in cols {
        let op = SheetOp::SetStyle {
            sheet: 0,
            at: at(row, col),
            style: id,
        };
        wb.apply(&op).unwrap();
    }
}

fn filled(fill: u32, format: &str) -> Style {
    Style {
        fill_color: Some(fill),
        number_format: format.into(),
        ..Style::default()
    }
}

/// A designed budget: a title, dark headings, shaded rows, a total line.
fn designed() -> Workbook {
    let mut wb = book(&[
        &["Costs of 2025"],
        &["Item", "Fixed cost", "Share"],
        &["Rent", "2500", "0.4"],
        &["Power", "700", "0.1"],
        &["Water", "300", "0.05"],
        &["Total", "=SUM(B3:B5)", "=SUM(C3:C5)"],
    ]);
    let head = Style {
        bold: true,
        font_color: Some(0xFFFFFF),
        ..filled(0x8A1538, "")
    };
    paint(&mut wb, 1, 0..3, head);
    for (row, fill) in [(2, 0xFFFFFF), (3, 0xF6E6EA), (4, 0xFFFFFF)] {
        paint(&mut wb, row, 0..1, filled(fill, ""));
        paint(&mut wb, row, 1..2, filled(fill, "\"Rs\" #,##0"));
        paint(&mut wb, row, 2..3, filled(fill, "0.0%"));
    }
    let line = Border::default();
    let total = Style {
        bold: true,
        borders: Borders {
            top: Some(line),
            ..Borders::default()
        },
        number_format: "\"Rs\" #,##0".into(),
        ..Style::default()
    };
    paint(&mut wb, 5, 0..3, total);
    let title = Style {
        font_size: Some(18.0),
        ..Style::default()
    };
    paint(&mut wb, 0, 0..1, title);
    let s = &mut wb.sheets[0];
    s.col_widths.extend([(0, 30.0), (1, 16.0)]);
    s.frozen.rows = 2;
    s.page.landscape = true;
    s.page.header.odd = HeaderTexts {
        header: "&L&\"Arial\"Acme Ltd.&RSecret".into(),
        footer: "&CPage &P of &N&R&D".into(),
    };
    s.screen.gridlines = false;
    wb
}

fn taken(own: &Workbook, matches: &[SheetMatch]) -> Workbook {
    let (ops, notes) = take(own, &designed(), matches).unwrap();
    assert_eq!(notes, Vec::<String>::new());
    let mut new = own.clone();
    let mut back = Vec::new();
    for op in &ops {
        back.push(new.apply(op).unwrap());
    }
    // Not one value or formula is another one.
    let said = |wb: &Workbook| -> Vec<_> {
        let cells = wb.sheets[0].cells.iter().filter(|c| is_filled(c.1));
        cells
            .map(|(at, c)| (*at, c.value.clone(), c.formula.clone()))
            .collect()
    };
    assert_eq!(said(&new), said(own));
    let mut undone = new.clone();
    for op in back.iter().rev() {
        undone.apply(op).unwrap();
    }
    assert!(undone == *own, "it cannot be undone");
    new
}

fn style(wb: &Workbook, row: u32, col: u32) -> Style {
    let id = wb.sheets[0].style_at(at(row, col));
    wb.styles[id.0 as usize].clone()
}

#[test]
fn a_sheet_looks_like_the_other_by_its_headings() {
    // The columns stand in another order, and there are more rows.
    let own = book(&[
        &["Wedding"],
        &[],
        &["Part", "Fixed cost", "Guests"],
        &["Hall", "3000", "200"],
        &["Music", "900", "200"],
        &["Food", "9000", "200"],
        &["Cards", "100", "180"],
        &["Total", "=SUM(B4:B7)"],
    ]);
    let new = taken(&own, &[]);
    assert_eq!(style(&new, 2, 1).fill_color, Some(0x8A1538));
    assert_eq!(style(&new, 2, 2).font_color, Some(0xFFFFFF));
    // Rows are shaded in turn; the total has its line.
    let fills = [3, 4, 5, 6].map(|r| style(&new, r, 0).fill_color);
    assert_eq!(fills, [0xFFFFFF, 0xF6E6EA, 0xFFFFFF, 0xF6E6EA].map(Some));
    assert!(style(&new, 7, 1).borders.top.is_some());
    // Money where the heading is the same; guests are no percents.
    assert_eq!(style(&new, 3, 1).number_format, "\"Rs\" #,##0");
    assert_eq!(kind(&style(&new, 3, 2).number_format), Kind::General);
    let s = &new.sheets[0];
    assert_eq!(s.col_widths.get(&1), Some(&16.0));
    assert_eq!(
        (s.frozen.rows, s.page.landscape, s.screen.gridlines),
        (3, true, false)
    );
    // Page numbers and the date, and none of its words.
    assert_eq!(s.page.header.odd.header, "");
    assert_eq!(s.page.header.odd.footer, "&CPage &P of &N&R&D");
    assert_eq!(style(&new, 0, 0).font_size, Some(18.0));
}

#[test]
fn headings_that_mean_the_same_can_be_named() {
    let own = book(&[&["Was", "Preis"], &["Saal", "3000"], &["Musik", "900"]]);
    let meant = SheetMatch {
        sheet: "Sheet1".into(),
        like: "Sheet1".into(),
        columns: vec![ColumnMatch {
            here: "Preis".into(),
            there: "fixed COST".into(),
        }],
    };
    let new = taken(&own, &[meant]);
    assert_eq!(style(&new, 1, 1).number_format, "\"Rs\" #,##0");
    let none = SheetMatch {
        sheet: "Nowhere".into(),
        ..SheetMatch::default()
    };
    let (_, notes) = take(&own, &designed(), &[none]).unwrap();
    assert!(notes[0].contains("Nowhere"), "{notes:?}");
}

#[test]
fn the_same_look_again_is_no_change() {
    let own = designed();
    assert!(take(&own, &designed(), &[]).unwrap().0.is_empty());
    // A sheet without any table is no error.
    let empty = Book::new().workbook().clone();
    taken(&empty, &[]);
}

#[test]
fn number_formats_are_told_apart() {
    for (format, is) in [
        ("General", Kind::General),
        ("", Kind::General),
        ("#,##0.00", Kind::Number),
        ("0.0%", Kind::Percent),
        ("\"Rs\" #,##0", Kind::Money),
        ("[$Rs-4009] #,##0", Kind::Money),
        ("$#,##0;[Red]-$#,##0", Kind::Money),
        ("[Red]0.00", Kind::Number),
        ("yyyy-mm-dd", Kind::Date),
        ("@", Kind::Text),
    ] {
        assert_eq!(kind(format), is, "{format}");
    }
}

#[test]
fn a_header_keeps_its_codes_and_loses_its_words() {
    for (text, left) in [
        ("&CPage &P", "&CPage &P"),
        ("&LSecret &D&RPage &P of &N", "&L&D&RPage &P of &N"),
        ("&C&\"Arial,Bold\"&12&K8A1538Acme", ""),
        ("&C&\"Arial,Bold\"&12Acme &P", "&C&\"Arial,Bold\"&12&P"),
        ("&G", ""),
        ("AT&&T &F", "&F"),
        ("&", ""),
        ("", ""),
    ] {
        assert_eq!(codes(text), left, "{text}");
    }
}
