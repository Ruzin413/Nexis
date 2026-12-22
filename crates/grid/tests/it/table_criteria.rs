//! Lists filtered by conditions in cells. What fits was looked up in Excel:
//! a text means "begins with", conditions side by side hold together, and
//! rows below each other are alternatives.

use ed_formula::parse_column;
use ed_grid::{Advanced, Book, Rect};
use ed_model::sheet::{CellRef, CellValue};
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

/// Conditions in A1:C3, a list in A5:C11.
fn trees() -> Book {
    let mut b = Book::new();
    let text = "रुख\tHeight\tHeight\n\n\n\nरुख\tHeight\tAge\nआँप\t18\t20\nनास्पाती\t12\t12\n\
                आँप\t13\t14\nCherry\t14\t15\nआँप\t18\t20\nCherry tree\t9\t8\n";
    b.paste_text(0, text, Rect::cell(at("A1"))).unwrap();
    b
}

fn ask(conditions: &str, once: bool) -> Advanced {
    Advanced {
        list: rect("A5:C11"),
        conditions: Some((0, rect(conditions))),
        once,
    }
}

/// The rows as they are numbered on the screen.
fn wanted(b: &Book, a: &Advanced) -> Vec<u32> {
    let rows = b.rows_wanted(0, a).unwrap();
    rows.into_iter().map(|r| r + 1).collect()
}

fn hidden(b: &Book) -> Vec<u32> {
    let s = b.sheet(0).unwrap();
    (0..20)
        .filter(|r| s.hidden_rows.contains(*r))
        .map(|r| r + 1)
        .collect()
}

fn shown(b: &Book, r: &str) -> Vec<String> {
    let r = rect(r);
    let text = |row, col| match &*b.value_at(0, CellRef { row, col }) {
        CellValue::Empty => String::new(),
        CellValue::Number(n) => n.to_string(),
        CellValue::Text(t) => t.clone(),
        other => format!("{other:?}"),
    };
    (r.top..=r.bottom)
        .map(|row| {
            let cells: Vec<_> = (r.left..=r.right).map(|col| text(row, col)).collect();
            cells.join("|")
        })
        .collect()
}

#[test]
fn conditions_say_which_rows() {
    let mut b = trees();
    // Nothing said yet: every row.
    assert_eq!(wanted(&b, &ask("A1:C3", false)), [6, 7, 8, 9, 10, 11]);
    put(&mut b, "A2", "आँप");
    put(&mut b, "B2", ">13");
    assert_eq!(wanted(&b, &ask("A1:C3", false)), [6, 10]);
    assert_eq!(wanted(&b, &ask("A1:C3", true)), [6]);
    // Between, by the same heading twice; the other row is an alternative.
    put(&mut b, "C2", "<18");
    put(&mut b, "A3", "cherry");
    assert_eq!(wanted(&b, &ask("A1:C3", false)), [9, 11]);
    put(&mut b, "A3", "'=Cherry");
    assert_eq!(wanted(&b, &ask("A1:C3", false)), [9]);
    // A formula for the first row under a heading of its own.
    put(&mut b, "E1", "Older than high");
    put(&mut b, "E2", "=C6>B6");
    assert_eq!(wanted(&b, &ask("E1:E2", false)), [6, 8, 9, 10]);
}

#[test]
fn rows_hide_in_place_and_come_back() {
    let mut b = trees();
    put(&mut b, "A2", "आँप");
    put(&mut b, "E5", "=SUBTOTAL(9,B6:B11)");
    b.filter_by_cells(0, &ask("A1:C2", true), "Advanced filter")
        .unwrap();
    assert_eq!(hidden(&b), [7, 9, 10, 11]);
    assert_eq!(shown(&b, "E5"), ["31"]);
    let records = b.records(0).unwrap();
    assert_eq!((records.shown, records.all), (2, 6));
    // Commands leave the hidden rows alone, as with any filter.
    b.clear(0, rect("C6:C11")).unwrap();
    assert_eq!(shown(&b, "C6:C9"), ["", "12", "", "15"]);
    assert!(b.undo());
    // Changed conditions are looked at again, and "once" is remembered.
    put(&mut b, "A2", "Cherry");
    b.reapply_filter(0).unwrap();
    assert_eq!(hidden(&b), [6, 7, 8, 10]);
    assert!(b.advanced(0).unwrap().once);
    // The list moves with its rows.
    b.insert(0, Axis::Rows, 4, 1).unwrap();
    assert_eq!(b.advanced(0).unwrap().list, rect("A6:C12"));
    assert!(b.undo());
    b.clear_filter(0).unwrap();
    assert_eq!((hidden(&b), b.advanced(0)), (vec![], None));
    assert!(b.undo());
    assert_eq!(hidden(&b), [6, 7, 8, 10]);
    // Filter buttons take its place.
    b.set_filter(0, Some(rect("A5:C11"))).unwrap();
    assert_eq!((hidden(&b), b.advanced(0)), (vec![], None));
}

#[test]
fn rows_are_copied_to_another_place() {
    let mut b = trees();
    put(&mut b, "A2", "आँप");
    let a = ask("A1:C2", true);
    let (_, area) = b.copy_by_cells(0, &a, (0, rect("E5"))).unwrap();
    assert_eq!(area, rect("E5:G7"));
    assert_eq!(
        shown(&b, "E5:G8"),
        ["रुख|Height|Age", "आँप|18|20", "आँप|13|14", "||"]
    );
    assert_eq!(hidden(&b), Vec::<u32>::new());
    assert!(b.undo());
    // What stands below the copy stays.
    put(&mut b, "F8", "7");
    put(&mut b, "F9", "8");
    b.copy_by_cells(0, &a, (0, rect("E5"))).unwrap();
    assert_eq!(shown(&b, "F6:F9"), ["18", "13", "7", "8"]);
    assert!(b.undo());
    assert_eq!(shown(&b, "E5:G6"), ["||", "||"]);
    // Headings at the target choose the columns, and an old copy goes.
    for (name, text) in [("I5", "Age"), ("J5", "रुख"), ("I6", "1"), ("I7", "2")] {
        put(&mut b, name, text);
    }
    put(&mut b, "A2", "नास्पाती");
    let (_, area) = b.copy_by_cells(0, &a, (0, rect("I5"))).unwrap();
    assert_eq!(area, rect("I5:J6"));
    assert_eq!(shown(&b, "I5:J7"), ["Age|रुख", "12|नास्पाती", "|"]);
    put(&mut b, "I5", "Weight");
    let refused = b.copy_by_cells(0, &a, (0, rect("I5:J5"))).unwrap_err();
    assert_eq!(refused, "The list has no column “Weight”");
    assert!(b.copy_by_cells(0, &a, (0, rect("B9"))).is_err());
}

#[test]
fn a_gap_parts_the_conditions_from_the_list() {
    let mut b = trees();
    put(&mut b, "A2", "आँप");
    let (list, all) = (rect("A5:C11"), rect("A1:C11"));
    // With the active cell in the empty row, both are one block.
    assert_eq!(b.below_gap(0, all, 3, None), list);
    assert_eq!(b.below_gap(0, all, 7, Some(2)), list);
    assert_eq!(b.below_gap(0, list, 7, None), list);
    let conditions = b.conditions_guess(0, list);
    assert_eq!(conditions.map(|r| r.top_left()), Some(at("A1")));
    // Another list above is no condition.
    put(&mut b, "B1", "Weight");
    assert_eq!(b.conditions_guess(0, list), None);
}
