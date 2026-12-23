//! Another theme for the workbook, and how it looks before it is chosen.

use ed_grid::Book;
use ed_model::doc::{COLOR_SETS, THEMES};
use ed_model::sheet::{CellRef, NamedStyle};

/// A1 has the style Accent1, A2 a blue of its own.
fn book() -> Book {
    let mut b = Book::default();
    let all = NamedStyle::built_in(&b.workbook().theme);
    let accent = all.iter().find(|s| &*s.name == "Accent1").unwrap();
    let at = |row| CellRef { row, col: 0 };
    let cell = |row| ed_grid::Rect::cell(at(row));
    b.format_range(0, cell(0), "Style", |s| accent.put_on(s))
        .unwrap();
    b.format_range(0, cell(1), "Fill", |s| s.fill_color = Some(0x4472C4))
        .unwrap();
    b
}

fn fills(b: &Book) -> [Option<u32>; 2] {
    [0, 1].map(|row| b.cell_style(0, CellRef { row, col: 0 }).fill_color)
}

#[test]
fn a_theme_is_one_step_and_changes_only_what_follows_it() {
    let mut b = book();
    assert_eq!(fills(&b), [Some(0x4472C4); 2]);
    let facet = THEMES.iter().find(|t| t.name == "Facet").unwrap();
    let new = b.workbook().design().with_all(facet);
    b.set_design("Theme", new.clone()).unwrap();
    assert_eq!(fills(&b), [Some(0x90C226), Some(0x4472C4)]);
    assert_eq!(b.default_font().0, "Trebuchet MS");
    assert_eq!(b.undo_label(), Some("Theme"));
    // The same once more is no step.
    b.set_design("Again", new).unwrap();
    assert_eq!(b.undo_label(), Some("Theme"));
    assert!(b.undo());
    assert_eq!(fills(&b), [Some(0x4472C4); 2]);
    assert_eq!(b.default_font().0, "Calibri");
    assert!(b.redo());
    assert_eq!(fills(&b), [Some(0x90C226), Some(0x4472C4)]);
}

#[test]
fn a_theme_on_trial_is_gone_with_the_next_change() {
    let mut b = book();
    let before = b.workbook().clone();
    let steps = b.undo_label().map(str::to_owned);
    for (name, colors) in &COLOR_SETS {
        let design = before.design().with_colors(name, *colors);
        b.try_design(Some(design));
        assert_eq!(fills(&b), [Some(colors[4]), Some(0x4472C4)], "{name}");
    }
    assert_eq!(b.undo_label().map(str::to_owned), steps);
    b.enter(0, CellRef { row: 5, col: 5 }, "रु ५००").unwrap();
    assert_eq!(fills(&b), [Some(0x4472C4); 2]);
    assert!(b.undo());
    assert_eq!(*b.workbook(), before);
}
