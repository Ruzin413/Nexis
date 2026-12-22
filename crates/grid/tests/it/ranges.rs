//! Commands on several ranges at once.

use ed_grid::{Book, BorderEdges, Rect};
use ed_model::sheet::{Border, BorderLine, CellRef};

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn r(name: &str) -> Rect {
    Book::new().cells_named(0, name).unwrap().1
}

fn text(b: &Book, name: &str) -> String {
    b.edit_text(0, r(name).top_left())
}

#[test]
fn an_entry_goes_into_every_cell() {
    let mut b = Book::new();
    b.enter(0, at(0, 0), "=C1*2").unwrap();
    b.repeat(0, at(0, 0), "=C1*2", &[r("A1:A3"), r("E5")])
        .unwrap();
    // Formulas read the cells beside each, as after Ctrl+Enter in Excel.
    assert_eq!(text(&b, "A3"), "=C3*2");
    assert_eq!(text(&b, "E5"), "=G5*2");
    assert!(b.undo());
    assert_eq!(
        (text(&b, "A1"), text(&b, "A3")),
        ("=C1*2".into(), "".into())
    );
    b.enter(0, at(8, 0), "५०%").unwrap();
    b.repeat(0, at(8, 0), "५०%", &[r("A9:B10")]).unwrap();
    assert_eq!(text(&b, "B10"), text(&b, "A9"));
    let whole = Rect::whole_sheet();
    assert!(b.repeat(0, at(0, 0), "1", &[whole]).is_err());
}

#[test]
fn ranges_are_cleared_counted_and_formatted_as_one() {
    let mut b = Book::new();
    for row in 0..4 {
        for col in 0..4 {
            b.enter(0, at(row, col), "1").unwrap();
        }
    }
    let ranges = [r("A1:B2"), r("D4")];
    let s = b.stats_of(0, &ranges);
    assert_eq!((s.count, s.sum), (5, 5.0));
    // Asked again for others, the count is not the one from before.
    assert_eq!(b.stats_of(0, &ranges[1..]).sum, 1.0);
    b.format_ranges(0, &ranges, "Bold", |s| s.bold = true)
        .unwrap();
    assert!(b.cell_style(0, at(3, 3)).bold && b.cell_style(0, at(1, 1)).bold);
    assert!(!b.cell_style(0, at(2, 2)).bold);
    let line = Border {
        line: BorderLine::Thin,
        color: None,
    };
    b.set_borders_on(0, &ranges, BorderEdges::Outside, Some(line))
        .unwrap();
    assert!(b.cell_style(0, at(3, 3)).borders.left.is_some());
    assert!(b.cell_style(0, at(0, 0)).borders.right.is_none());
    b.clear_all(0, &ranges).unwrap();
    assert_eq!(b.stats(0, r("A1:D4")).count, 11);
    assert!(b.undo());
    assert_eq!(b.stats(0, r("A1:D4")).count, 16);
    assert!(b.undo() && b.undo());
    assert!(!b.cell_style(0, at(0, 0)).bold);
}

#[test]
fn several_areas_are_named_with_commas() {
    let mut b = Book::new();
    b.define_name("टिप्पणी", 0, r("C1:C3")).unwrap();
    let areas = b.areas_named(0, "A1:A9, टिप्पणी").unwrap();
    assert_eq!(areas, (0, vec![r("A1:A9"), r("C1:C3")]));
    // No cell comes twice.
    let areas = b.areas_named(0, "A1:B2,B2:C3").unwrap().1;
    let cells: u32 = areas.iter().map(|r| r.rows() * r.cols()).sum();
    assert_eq!(cells, 7);
    assert_eq!(b.areas_named(0, "A1,nothing"), None);
}
