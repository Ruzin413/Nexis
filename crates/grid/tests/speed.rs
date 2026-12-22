//! Times on large sheets. Run with
//! `cargo test -p ed-grid --test speed -- --ignored --nocapture`.

use std::time::Instant;

use ed_grid::{Book, Query, Rect, SortKey};
use ed_model::sheet::{
    Cell, CellRef, CellValue, Compare, Condition, Criteria, Sheet, Style, Workbook,
};

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

/// 10,000 rows of ten columns; the last sums the row.
fn large() -> Workbook {
    let mut sheet = Sheet {
        name: "Data".into(),
        ..Sheet::default()
    };
    for row in 0..10_000u32 {
        for col in 0..9 {
            let n = (row * 7919 + col * 31) % 10_007;
            let value = match col {
                0 => CellValue::Text(format!("Item {n}")),
                _ => CellValue::Number(f64::from(n)),
            };
            sheet.cells.insert(
                at(row, col),
                Cell {
                    value,
                    ..Cell::default()
                },
            );
        }
        let formula = Some(format!("SUM(B{0}:I{0})", row + 1));
        sheet.cells.insert(
            at(row, 9),
            Cell {
                formula,
                ..Cell::default()
            },
        );
    }
    Workbook {
        sheets: vec![sheet],
        styles: vec![Style::default()],
        date1904: false,
        ..Workbook::default()
    }
}

fn time<T>(what: &str, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let r = f();
    println!(
        "{what:<34} {:>9.2} ms",
        start.elapsed().as_secs_f64() * 1000.0
    );
    r
}

#[test]
#[ignore = "prints times"]
fn times_on_100_000_cells() {
    let wb = large();
    let mut b = time("load", || Book::from_workbook(wb));
    let all = Rect::spanning(at(0, 0), at(9_999, 9));
    let one = Rect::cell(at(5_000, 3));
    time("bold, 1 cell", || {
        b.format_range(0, one, "Bold", |s| s.bold = true)
    })
    .unwrap();
    time("type, 1 cell", || b.enter(0, at(5_000, 3), "12")).unwrap();
    time("undo of typing", || b.undo());
    time("italic, all cells", || {
        b.format_range(0, all, "Italic", |s| s.italic = true)
    })
    .unwrap();
    time("undo of italic", || b.undo());
    time("status bar totals, all cells", || b.stats(0, all));
    time("status bar totals again", || b.stats(0, all));
    let keys = [
        SortKey {
            col: 0,
            descending: false,
        },
        SortKey {
            col: 1,
            descending: true,
        },
    ];
    time("sort by two columns", || b.sort(0, all, &keys, false)).unwrap();
    time("undo of sort", || b.undo());
    time("put a filter", || b.set_filter(0, Some(all))).unwrap();
    let first = Condition {
        op: Compare::Greater,
        value: "5000".into(),
    };
    let criteria = Criteria::Custom {
        first,
        second: None,
        both: false,
    };
    time("filter by a number", || {
        b.filter_column(0, 3, Some(criteria))
    })
    .unwrap();
    time("values for the filter list", || b.filter_choices(0, 0));
    time("take the filter away", || b.set_filter(0, None)).unwrap();
    let query = |text: &str| Query {
        text: text.into(),
        ..Query::default()
    };
    time("find, no match in the sheet", || {
        b.find(0, &query("zzz"), at(0, 0), false)
    });
    let n = time("replace all", || {
        b.replace_all(0, &query("Item 1"), "Part 1", None)
    })
    .unwrap();
    println!("{} cells replaced", n.cells);
}
