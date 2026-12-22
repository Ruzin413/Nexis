//! Tables in the book: what they do on their own, how formulas see them, and
//! that each step comes back with undo.

use ed_formula::parse_column;
use ed_grid::{Book, FilterColumn, FilterOf, Rect};
use ed_model::sheet::{CellRef, CellValue, Criteria, Table, Total};
use ed_model::sheet_ops::Axis;

fn at(name: &str) -> CellRef {
    let letters: String = name.chars().take_while(char::is_ascii_alphabetic).collect();
    let row: u32 = name[letters.len()..].parse().unwrap();
    CellRef {
        row: row - 1,
        col: parse_column(&letters).unwrap(),
    }
}

fn rect(name: &str) -> Rect {
    let (a, b) = name.split_once(':').unwrap_or((name, name));
    Rect::spanning(at(a), at(b))
}

fn put(b: &mut Book, name: &str, text: &str) {
    b.enter(0, at(name), text).unwrap();
}

/// What a cell shows without a format.
fn val(b: &Book, name: &str) -> String {
    match b.cell(0, at(name)).map(|c| &c.value) {
        None | Some(CellValue::Empty) => String::new(),
        Some(CellValue::Number(n)) => n.to_string(),
        Some(CellValue::Text(t)) => t.clone(),
        Some(other) => format!("{other:?}"),
    }
}

fn table(b: &Book) -> &Table {
    &b.sheet(0).unwrap().tables[0]
}

fn covers(b: &Book) -> String {
    Rect::from(table(b).range).name()
}

/// Fruit, count, price and what they make, in A1:D4.
fn sales() -> Book {
    let mut b = Book::new();
    let rows = [
        ["Fruit", "Count", "Price", "Amount"],
        ["Apple", "2", "10", "=B2*C2"],
        ["आँप", "3", "20", "=B3*C3"],
        ["Plum", "4", "30", "=B4*C4"],
    ];
    for (r, row) in rows.iter().enumerate() {
        for (c, text) in row.iter().enumerate() {
            let at = CellRef {
                row: r as u32,
                col: c as u32,
            };
            b.enter(0, at, text).unwrap();
        }
    }
    let (r, header) = b.table_guess(0, rect("B3"));
    assert_eq!((r.name().as_str(), header), ("A1:D4", true));
    let made = b.create_table(0, r, header, None).unwrap();
    assert_eq!(made, rect("A1:D4"));
    b.rename_table(0, table(&b).id, "Sales").unwrap();
    b
}

#[test]
fn a_header_is_guessed_as_people_see_it() {
    let mut b = Book::new();
    for (name, text) in [("A1", "1"), ("B1", "2"), ("A2", "3"), ("B2", "4")] {
        put(&mut b, name, text);
    }
    assert_eq!(b.table_guess(0, rect("A1")), (rect("A1:B2"), false));
    // Without a header one is put above, and the cells move down.
    let made = b.create_table(0, rect("A1:B2"), false, None).unwrap();
    assert_eq!(made, rect("A1:B3"));
    assert_eq!(val(&b, "A1"), "Column1");
    assert_eq!(val(&b, "B2"), "2");
    assert!(b.undo());
    assert_eq!(val(&b, "A1"), "1");
    assert!(b.sheet(0).unwrap().tables.is_empty());
}

#[test]
fn a_table_grows_as_a_step_of_its_own() {
    let mut b = sales();
    put(&mut b, "F1", "=SUM(Sales[Count])");
    assert_eq!(val(&b, "F1"), "9");
    put(&mut b, "A5", "Fig");
    assert_eq!(covers(&b), "A1:D5");
    put(&mut b, "B5", "5");
    assert_eq!(val(&b, "F1"), "14");
    // The column's formula came along with the row.
    put(&mut b, "C5", "7");
    assert_eq!(val(&b, "D5"), "35");
    b.undo();
    b.undo();
    // First the growing goes, then what was typed.
    assert!(b.undo());
    assert_eq!(
        (covers(&b).as_str(), val(&b, "A5").as_str()),
        ("A1:D4", "Fig")
    );
    assert_eq!(val(&b, "F1"), "9");
    assert!(b.undo());
    assert_eq!(val(&b, "A5"), "");
    while b.redo() {}
    assert_eq!(
        (covers(&b).as_str(), val(&b, "D5").as_str()),
        ("A1:D5", "35")
    );
    assert_eq!(val(&b, "F1"), "14");
    // A name beside it is a new column.
    put(&mut b, "E1", "Note");
    assert_eq!(covers(&b), "A1:E5");
    assert_eq!(table(&b).columns[4].name, "Note");
}

#[test]
fn a_formula_fills_its_column_down() {
    let mut b = sales();
    put(&mut b, "E1", "Tax");
    put(&mut b, "E3", "=[@Amount]/10");
    for (cell, v) in [("E2", "2"), ("E3", "6"), ("E4", "12")] {
        assert_eq!(val(&b, cell), v, "{cell}");
    }
    assert_eq!(b.edit_text(0, at("E4")), "=[@Amount]/10");
    // Undo takes back only the filling.
    b.undo();
    assert_eq!((val(&b, "E2"), val(&b, "E3")), (String::new(), "6".into()));
    b.redo();
    // One cell may differ.
    put(&mut b, "E4", "99");
    assert_eq!(
        (val(&b, "E3").as_str(), val(&b, "E4").as_str()),
        ("6", "99")
    );
}

#[test]
fn formulas_follow_the_names() {
    let mut b = sales();
    put(&mut b, "G1", "=SUM(Sales[Amount])");
    assert_eq!(val(&b, "G1"), "200");
    put(&mut b, "D1", "रकम");
    assert_eq!(b.edit_text(0, at("G1")), "=SUM(Sales[रकम])");
    assert_eq!(val(&b, "G1"), "200");
    b.rename_table(0, table(&b).id, "बिक्री").unwrap();
    assert_eq!(b.edit_text(0, at("G1")), "=SUM(बिक्री[रकम])");
    put(&mut b, "B2", "12");
    assert_eq!(val(&b, "G1"), "300");
    // Without the column there is nothing to add up.
    b.delete(0, Axis::Cols, 3, 1).unwrap();
    assert_eq!(covers(&b), "A1:C4");
    assert!(
        b.edit_text(0, at("F1")).contains("#REF!"),
        "{}",
        b.edit_text(0, at("F1"))
    );
    b.undo();
    assert_eq!(val(&b, "G1"), "300");
    assert!(b.enter(0, at("H1"), "=SUM(Nothing[Amount])").is_err());
}

#[test]
fn clicked_cells_are_named_in_formulas() {
    let b = sales();
    let point = |host: &str, r: &str| b.pointed(0, at(host), rect(r));
    assert_eq!(point("G9", "B2:B4"), "Sales[Count]");
    assert_eq!(point("G9", "B2:C4"), "Sales[[Count]:[Price]]");
    assert_eq!(point("G9", "A2:D4"), "Sales");
    assert_eq!(point("G9", "A1:D4"), "Sales[#All]");
    assert_eq!(point("G9", "A1:D1"), "Sales[#Headers]");
    assert_eq!(point("G3", "B3"), "Sales[@Count]");
    // In the table itself without its name.
    assert_eq!(point("D3", "B3"), "[@Count]");
    // Other cells keep their addresses.
    assert_eq!(point("G9", "B2:B3"), "B2:B3");
    assert_eq!(point("G9", "D2:E4"), "D2:E4");
}

#[test]
fn the_total_row_counts_what_shows() {
    let mut b = sales();
    let id = table(&b).id;
    b.show_totals(0, id, true).unwrap();
    assert_eq!(covers(&b), "A1:D5");
    assert_eq!(val(&b, "A5"), "Total");
    assert_eq!(val(&b, "D5"), "200");
    b.set_total(0, id, 1, Total::Max).unwrap();
    assert_eq!(val(&b, "B5"), "4");
    // Only the filtered rows count.
    let column = FilterColumn {
        of: FilterOf::Table(id),
        column: 0,
    };
    let keep = Criteria::Values {
        shown: vec!["Apple".into(), "आँप".into()],
        blanks: false,
        dates: Vec::new(),
    };
    b.filter_column(0, column, Some(keep)).unwrap();
    assert_eq!(
        (val(&b, "B5").as_str(), val(&b, "D5").as_str()),
        ("3", "80")
    );
    b.clear_filter(0).unwrap();
    b.show_totals(0, id, false).unwrap();
    assert_eq!((covers(&b).as_str(), val(&b, "D5").as_str()), ("A1:D4", ""));
    // Its choices are kept for the next time.
    b.show_totals(0, id, true).unwrap();
    assert_eq!(val(&b, "B5"), "4");
}

#[test]
fn rows_and_columns_come_and_go() {
    let mut b = sales();
    put(&mut b, "G1", "=SUM(Sales[Amount])");
    b.insert(0, Axis::Rows, 2, 1).unwrap();
    assert_eq!(covers(&b), "A1:D5");
    put(&mut b, "B3", "1");
    put(&mut b, "C3", "5");
    assert_eq!(
        (val(&b, "D3").as_str(), val(&b, "G1").as_str()),
        ("5", "205")
    );
    b.delete(0, Axis::Rows, 1, 2).unwrap();
    assert_eq!(covers(&b), "A1:D3");
    // 60 and 120 are left.
    assert_eq!(val(&b, "G1"), "180");
    assert_eq!(val(&b, "D2"), "60");
    b.undo();
    assert_eq!(val(&b, "G1"), "205");
    b.insert(0, Axis::Cols, 1, 1).unwrap();
    assert_eq!(covers(&b), "A1:E5");
    let names: Vec<_> = table(&b).columns.iter().map(|c| c.name.clone()).collect();
    assert_eq!(names, ["Fruit", "Column1", "Count", "Price", "Amount"]);
    assert_eq!(val(&b, "B1"), "Column1");
    assert_eq!(val(&b, "H1"), "205");
}

#[test]
fn a_table_becomes_plain_cells() {
    let mut b = sales();
    put(&mut b, "G1", "=SUM(Sales[Amount])");
    put(&mut b, "D3", "=[@Count]*[@Price]");
    b.table_to_range(0, table(&b).id).unwrap();
    assert!(b.sheet(0).unwrap().tables.is_empty());
    assert_eq!(b.edit_text(0, at("G1")), "=SUM(Sheet1!$D$2:$D$4)");
    assert_eq!(
        (val(&b, "G1").as_str(), val(&b, "D3").as_str()),
        ("200", "60")
    );
    b.undo();
    assert_eq!(b.edit_text(0, at("G1")), "=SUM(Sales[Amount])");
    assert_eq!(covers(&b), "A1:D4");
}

#[test]
fn the_look_of_a_table_shows_below_that_of_the_cells() {
    let mut b = sales();
    let accent = b.workbook().theme.0[4];
    assert_eq!(b.drawn_style(0, at("A1")).fill_color, Some(accent));
    b.format_range(0, rect("A1"), "Fill", |s| s.fill_color = Some(0x123456))
        .unwrap();
    assert_eq!(b.drawn_style(0, at("A1")).fill_color, Some(0x123456));
    assert_eq!(b.drawn_style(0, at("F1")).fill_color, None);
    // A style on trial changes the drawing and nothing else.
    let mut trial = table(&b).clone();
    trial.style = None;
    let steps = b.version();
    b.try_look(Some((0, trial)));
    assert_eq!(b.drawn_style(0, at("B1")).fill_color, None);
    b.try_look(None);
    assert_eq!(b.drawn_style(0, at("B1")).fill_color, Some(accent));
    assert_eq!(b.version(), steps);
}

#[test]
fn the_header_can_go_and_come_back() {
    let mut b = sales();
    let id = table(&b).id;
    b.show_header(0, id, false).unwrap();
    assert_eq!((covers(&b).as_str(), val(&b, "A1").as_str()), ("A2:D4", ""));
    put(&mut b, "G1", "=SUM(Sales[Count])");
    assert_eq!(val(&b, "G1"), "9");
    b.show_header(0, id, true).unwrap();
    assert_eq!(
        (covers(&b).as_str(), val(&b, "D1").as_str()),
        ("A1:D4", "Amount")
    );
    b.undo();
    b.undo();
    b.undo();
    assert_eq!(
        (covers(&b).as_str(), val(&b, "D1").as_str()),
        ("A1:D4", "Amount")
    );
}

#[test]
fn a_table_is_pulled_larger_and_smaller() {
    let mut b = sales();
    let id = table(&b).id;
    b.resize_table(0, id, rect("A1:E6")).unwrap();
    assert_eq!(table(&b).columns[4].name, "Column1");
    assert_eq!(val(&b, "E1"), "Column1");
    // New rows have the column's formula.
    assert_eq!(val(&b, "D6"), "0");
    b.resize_table(0, id, rect("A1:B3")).unwrap();
    assert_eq!(
        (table(&b).columns.len(), val(&b, "D4").as_str()),
        (2, "120")
    );
    assert!(b.resize_table(0, id, rect("F10:G12")).is_err());
    b.undo();
    b.undo();
    assert_eq!(covers(&b), "A1:D4");
}

/// As in Excel: the total row goes to the new last row.
#[test]
fn a_total_row_moves_with_the_end_of_the_table() {
    let mut b = sales();
    let id = table(&b).id;
    b.show_totals(0, id, true).unwrap();
    assert_eq!(
        (covers(&b).as_str(), val(&b, "A5").as_str()),
        ("A1:D5", "Total")
    );
    let total = val(&b, "D5");
    b.resize_table(0, id, rect("A1:D8")).unwrap();
    assert_eq!(covers(&b), "A1:D8");
    assert_eq!(
        (val(&b, "A5").as_str(), val(&b, "A8").as_str()),
        ("", "Total")
    );
    assert_eq!(val(&b, "D8"), total);
    assert!(b.resize_table(0, id, rect("A1:D2")).is_err());
    b.undo();
    assert_eq!((covers(&b), val(&b, "D5")), ("A1:D5".to_owned(), total));
}

#[test]
fn dates_are_not_added_up() {
    let mut b = Book::new();
    let rows = [
        ["Name", "Amount", "Date"],
        ["Ram", "20", "2024-05-01"],
        ["हरि", "22", "2024-05-02"],
    ];
    for (row, texts) in (0..).zip(rows) {
        for (col, t) in (0..).zip(texts) {
            b.enter(0, CellRef { row, col }, t).unwrap();
        }
    }
    b.create_table(0, rect("A1:C3"), true, None).unwrap();
    let id = table(&b).id;
    b.show_totals(0, id, true).unwrap();
    assert_eq!((val(&b, "B4"), val(&b, "C4")), ("42".into(), "".into()));
}

/// One key in a table of 100,000 rows, and a formula filled down it.
#[test]
#[ignore = "a measurement"]
fn speed() {
    use std::time::Instant;
    let rows = 100_000;
    let mut wb = ed_model::sheet::Workbook::default();
    let mut sheet = ed_model::sheet::Sheet {
        name: "Sheet1".into(),
        ..Default::default()
    };
    for row in 0..=rows {
        for col in 0..3 {
            let value = match row {
                0 => CellValue::Text(format!("Name {col}")),
                _ => CellValue::Number(f64::from(row * (col + 1))),
            };
            let cell = ed_model::sheet::Cell {
                value,
                ..Default::default()
            };
            sheet.cells.insert(CellRef { row, col }, cell);
        }
    }
    wb.sheets = vec![sheet];
    let mut b = Book::from_workbook(wb);
    let mut step = |what: &str, f: &mut dyn FnMut(&mut Book)| {
        let t = Instant::now();
        f(&mut b);
        println!("{what}: {:.2} ms", t.elapsed().as_secs_f64() * 1e3);
    };
    step("make the table", &mut |b| {
        let (r, header) = b.table_guess(0, rect("A1"));
        b.create_table(0, r, header, None).unwrap();
    });
    step("a total over it", &mut |b| {
        put(b, "F1", "=SUM(Table1[Name 1])")
    });
    step("type in it", &mut |b| put(b, "B500", "7"));
    step("type below it", &mut |b| put(b, "A100002", "7"));
    step("rename a column", &mut |b| put(b, "B1", "Count"));
    step("a new column", &mut |b| put(b, "D1", "Sum"));
    step("fill a formula down", &mut |b| {
        put(b, "D2", "=[@Count]+[@[Name 2]]");
    });
    step("undo the filling", &mut |b| assert!(b.undo()));
    step("look of 2000 cells", &mut |b| {
        for row in 0..100 {
            for col in 0..20 {
                std::hint::black_box(b.drawn_style(0, CellRef { row, col }));
            }
        }
    });
}
