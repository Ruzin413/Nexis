//! Copy and paste: clipboard text and reference shifting.

use ed_grid::Book;
use ed_grid::clip::{copy, parse_tsv, shift_formula, to_tsv};
use ed_grid::nav::Rect;
use ed_model::sheet::{CellRef, CellValue};

fn at(name: &str) -> CellRef {
    let letters: String = name.chars().take_while(char::is_ascii_alphabetic).collect();
    let row: u32 = name[letters.len()..].parse().unwrap();
    CellRef {
        row: row - 1,
        col: ed_formula::parse_column(&letters).unwrap(),
    }
}

fn put(b: &mut Book, name: &str, text: &str) {
    b.enter(0, at(name), text).unwrap();
}

fn formula(b: &Book, name: &str) -> Option<String> {
    b.cell(0, at(name)).and_then(|c| c.formula.clone())
}

fn val(b: &Book, name: &str) -> CellValue {
    b.cell(0, at(name))
        .map(|c| c.value.clone())
        .unwrap_or_default()
}

#[test]
fn relative_references_shift_and_absolute_ones_stay() {
    assert_eq!(shift_formula("A1+$B$1+B$2+$C3", 2, 1), "B3+$B$1+C$2+$C5");
    assert_eq!(shift_formula("SUM(A1:A3)", 0, 3), "SUM(D1:D3)");
    assert_eq!(shift_formula("A1*2", -1, 0), "#REF!*2");
}

#[test]
fn clipboard_text_is_tab_separated_as_excel_writes_it() {
    let mut b = Book::new();
    put(&mut b, "A1", "1");
    put(&mut b, "B1", "12.5%");
    put(&mut b, "A2", "नमस्ते");
    put(&mut b, "B2", "=A1*2");
    let clip = copy(&b, 0, Rect::spanning(at("A1"), at("B2")), false);
    assert_eq!(clip.text, "1\t12.50%\r\nनमस्ते\t2\r\n");

    let rows = vec![vec!["a\tb".to_owned(), "say \"hi\"".to_owned()]];
    assert_eq!(to_tsv(&rows), "\"a\tb\"\t\"say \"\"hi\"\"\"\r\n");
    assert_eq!(parse_tsv(&to_tsv(&rows)), rows);
    assert_eq!(
        parse_tsv("1\t2\r\n3\t4\r\n"),
        vec![vec!["1", "2"], vec!["3", "4"]]
    );
    assert_eq!(
        parse_tsv("x\n\"two\nlines\"\ty"),
        vec![
            vec!["x".to_owned()],
            vec!["two\nlines".to_owned(), "y".to_owned()]
        ]
    );
    assert_eq!(parse_tsv(""), Vec::<Vec<String>>::new());
}

#[test]
fn pasting_copied_formulas_shifts_them() {
    let mut b = Book::new();
    put(&mut b, "A1", "1");
    put(&mut b, "B1", "2");
    put(&mut b, "A2", "10");
    put(&mut b, "B2", "20");
    put(&mut b, "C1", "=A1+$B$1");
    let clip = copy(&b, 0, Rect::cell(at("C1")), false);
    let area = b.paste_clip(0, &clip, Rect::cell(at("C2"))).unwrap();
    assert_eq!(area, Rect::cell(at("C2")));
    assert_eq!(formula(&b, "C2").as_deref(), Some("A2+$B$1"));
    assert_eq!(val(&b, "C2"), CellValue::Number(12.0));

    // A selection that is a multiple of the copy is filled.
    let area = b
        .paste_clip(0, &clip, Rect::spanning(at("D1"), at("D3")))
        .unwrap();
    assert_eq!(area, Rect::spanning(at("D1"), at("D3")));
    assert_eq!(formula(&b, "D3").as_deref(), Some("B3+$B$1"));

    assert!(b.undo());
    assert_eq!(b.cell(0, at("D3")), None);
}

#[test]
fn cut_moves_cells_without_changing_formulas() {
    let mut b = Book::new();
    put(&mut b, "A1", "5");
    put(&mut b, "B1", "=A1*3");
    let clip = copy(&b, 0, Rect::cell(at("B1")), true);
    b.paste_clip(0, &clip, Rect::cell(at("D4"))).unwrap();
    assert_eq!(b.cell(0, at("B1")), None);
    assert_eq!(formula(&b, "D4").as_deref(), Some("A1*3"));
    assert_eq!(val(&b, "D4"), CellValue::Number(15.0));
    assert!(b.undo());
    assert_eq!(formula(&b, "B1").as_deref(), Some("A1*3"));
    assert_eq!(b.cell(0, at("D4")), None);
}

#[test]
fn pasting_text_from_another_program_reads_each_field() {
    let mut b = Book::new();
    let area = b
        .paste_text(
            0,
            "Item\tCost\r\nTea\t$4.50\r\nTotal\t=SUM(B2)\r\n",
            Rect::cell(at("B2")),
        )
        .unwrap();
    assert_eq!(area, Rect::spanning(at("B2"), at("C4")));
    assert_eq!(val(&b, "B3"), CellValue::Text("Tea".into()));
    assert_eq!(val(&b, "C3"), CellValue::Number(4.5));
    assert_eq!(b.shown(0, at("C3")).text.as_deref(), Some("$4.50"));
    assert_eq!(formula(&b, "C4").as_deref(), Some("SUM(B2)"));
    assert_eq!(b.undo_label(), Some("Paste"));
    assert!(b.undo());
    assert!(b.workbook().sheets[0].cells.is_empty());
}
