use ed_model::slides::SlideTable;
use ed_text::FakeShaper;

use super::*;

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../pptx/tests/data/");

/// A slide with a table of 3 by 3 cells, "a" to "i", the caret in the first.
fn table() -> (SlideEditor<FakeShaper>, TextLoc) {
    let bytes = std::fs::read(format!("{DATA}powerpoint.pptx")).unwrap();
    let mut e = SlideEditor::new(FakeShaper, ed_pptx::open(&bytes).unwrap().0);
    let id = e.insert_table(3, 3).unwrap();
    let slide = e.current_slide().unwrap();
    for (i, letter) in ('a'..='i').enumerate() {
        e.edit_text_at(TextLoc::cell(slide, id, i / 3, i % 3).at(0, 0));
        e.type_text(&letter.to_string()).unwrap();
    }
    let first = TextLoc::cell(slide, id, 0, 0);
    e.edit_text_at(first.at(0, 0));
    (e, first)
}

fn now(e: &SlideEditor<FakeShaper>) -> SlideTable {
    e.table().unwrap().clone()
}

fn words(t: &SlideTable) -> Vec<Vec<String>> {
    let row = |r: &ed_model::slides::SlideRow| {
        let cells = r.cells.iter();
        cells
            .map(|c| c.text.to_plain().trim().to_string())
            .collect()
    };
    t.rows.iter().map(row).collect()
}

#[test]
fn cells_become_one_and_several_again() {
    let (mut e, first) = table();
    let was = now(&e);
    e.select_cells(first, (1, 1));
    assert!(e.table_state().unwrap().can_merge);
    e.merge_cells().unwrap();
    let t = now(&e);
    let one = t.cell(0, 0).unwrap();
    assert_eq!((one.grid_span, one.row_span), (2, 2));
    assert_eq!(one.text.to_plain(), "a\nb\nd\ne");
    assert!(t.cell(0, 1).unwrap().h_merge && t.cell(1, 0).unwrap().v_merge);
    let hidden = t.cell(1, 1).unwrap();
    assert!(hidden.h_merge && hidden.v_merge && hidden.text.to_plain().is_empty());
    // The caret is in the new cell, which can be divided as it was.
    let state = e.table_state().unwrap();
    assert!(state.can_split && !state.can_merge);
    e.split_cell(2, 2).unwrap();
    let t = now(&e);
    let free = |c: &SlideCell| (c.grid_span, c.row_span) == (1, 1) && !c.h_merge && !c.v_merge;
    assert!(t.rows.iter().flat_map(|r| &r.cells).all(free));
    assert_eq!((t.rows.len(), t.columns.len()), (3, 3));
    e.undo();
    e.undo();
    assert_eq!(now(&e), was);
    assert_eq!(e.cell_selection(), Some([(0, 0), (1, 1)]));
}

#[test]
fn a_cell_is_divided_and_its_neighbors_stay_whole() {
    let (mut e, first) = table();
    let was = now(&e);
    e.edit_text_at(
        TextLoc {
            cell: Some((1, 1)),
            ..first
        }
        .at(0, 0),
    );
    e.split_cell(2, 3).unwrap();
    let t = now(&e);
    assert_eq!((t.rows.len(), t.columns.len()), (4, 5));
    let sum = |t: &SlideTable| {
        (
            t.columns.iter().sum::<i64>(),
            t.rows.iter().map(|r| r.height).sum::<i64>(),
        )
    };
    let (w, h) = sum(&was);
    let (w2, h2) = sum(&t);
    assert!((w - w2).abs() < 5 && (h - h2).abs() < 5);
    // Above it one cell over three columns, beside it one over two rows.
    let above = t.cell(0, 1).unwrap();
    assert_eq!((above.grid_span, above.text.to_plain().as_str()), (3, "b"));
    let beside = t.cell(1, 0).unwrap();
    assert_eq!((beside.row_span, beside.text.to_plain().as_str()), (2, "d"));
    assert_eq!(t.cell(1, 1).unwrap().text.to_plain(), "e");
    for (r, c) in [(1, 1), (1, 2), (1, 3), (2, 1), (2, 2), (2, 3)] {
        let x = t.cell(r, c).unwrap();
        assert!(!x.h_merge && !x.v_merge && x.grid_span == 1 && x.row_span == 1);
    }
    t.check().unwrap();
}

#[test]
fn borders_go_on_both_sides_of_a_line() {
    let (mut e, first) = table();
    let line = Outline {
        width: Some(38_100),
        fill: Some(Fill::Solid(Color::Rgb(0xFF0000))),
        ..Outline::default()
    };
    e.edit_text_at(
        TextLoc {
            cell: Some((1, 1)),
            ..first
        }
        .at(0, 0),
    );
    e.set_cell_lines(CellSides::Outside, Some(line.clone()))
        .unwrap();
    let t = now(&e);
    let l = |r, c| t.cell(r, c).unwrap().lines.clone();
    let some = Some(line.clone());
    let own = l(1, 1);
    assert_eq!([&own.top, &own.bottom, &own.left, &own.right], [&some; 4]);
    assert_eq!(l(0, 1).bottom, some);
    assert_eq!(l(2, 1).top, some);
    assert_eq!(l(1, 0).right, some);
    assert_eq!(l(1, 2).left, some);
    assert_eq!(l(0, 0), Default::default());
    // Only between the cells of the whole table.
    e.undo();
    e.select_table_part(true, true);
    e.set_cell_lines(CellSides::Inside, Some(line)).unwrap();
    let t = now(&e);
    let corner = t.cell(0, 0).unwrap().lines.clone();
    assert_eq!([&corner.top, &corner.left], [&None; 2]);
    assert_eq!([&corner.bottom, &corner.right], [&some; 2]);
}

#[test]
fn several_rows_are_added_and_taken_away() {
    let (mut e, first) = table();
    e.select_cells(first, (1, 0));
    e.edit_table(crate::TableEdit::RowBelow).unwrap();
    let now_words = words(&now(&e));
    assert_eq!(now_words.len(), 5);
    assert_eq!(now_words[1], ["d", "e", "f"]);
    assert_eq!(now_words[2], ["", "", ""]);
    assert_eq!(now_words[4], ["g", "h", "i"]);
    e.undo();
    e.edit_table(crate::TableEdit::DeleteRow).unwrap();
    assert_eq!(words(&now(&e)), [["g", "h", "i"]]);
    e.undo();
    e.select_cells(
        TextLoc {
            cell: Some((0, 1)),
            ..first
        },
        (0, 2),
    );
    e.edit_table(crate::TableEdit::DeleteColumn).unwrap();
    assert_eq!(words(&now(&e)), [["a"], ["d"], ["g"]]);
}

#[test]
fn delete_empties_the_selected_cells_only() {
    let (mut e, first) = table();
    e.select_cells(first, (1, 1));
    e.delete_shapes().unwrap();
    assert_eq!(
        words(&now(&e)),
        [["", "", "c"], ["", "", "f"], ["g", "h", "i"]]
    );
    // Formats go to the selected cells too.
    e.undo();
    e.set_cell_anchor(TextAnchor::Bottom).unwrap();
    let t = now(&e);
    let low = |r, c| t.cell(r, c).unwrap().text.props.anchor == Some(TextAnchor::Bottom);
    assert!(low(0, 0) && low(1, 1) && !low(0, 2) && !low(2, 0));
}

#[test]
fn rows_and_columns_get_the_same_size() {
    let (mut e, _) = table();
    e.set_column_width(3_000_000).unwrap();
    e.set_row_height(900_000).unwrap();
    let t = now(&e);
    assert_eq!((t.columns[0], t.rows[0].height), (3_000_000, 900_000));
    let state = e.table_state().unwrap();
    assert_eq!(state.width, t.columns.iter().sum::<i64>());
    e.even_cells(false).unwrap();
    e.even_cells(true).unwrap();
    let t = now(&e);
    assert!(t.columns.iter().all(|c| *c == t.columns[0]));
    assert!(t.rows.iter().all(|r| r.height == t.rows[0].height));
}

#[test]
fn styles_draw_as_powerpoint_does() {
    let (mut e, first) = table();
    let fills = |e: &mut SlideEditor<FakeShaper>| -> Vec<u32> {
        let index = e.current();
        let items = e.scene(index).unwrap().items.clone();
        let rects = items.iter().filter_map(|i| match i {
            Item::Rect { color, .. } => Some(color.0 >> 8),
            _ => None,
        });
        rects.collect()
    };
    // Medium Style 2 with an accent of 4472C4 or another; the head has it.
    let accent = e.presentation().rgb(
        first.slide,
        &Color::Theme {
            color: ed_model::doc::ThemeColor::Accent1,
            tint: None,
            shade: None,
        },
    );
    let drawn = fills(&mut e);
    assert_eq!(drawn.iter().filter(|c| **c == accent).count(), 3);
    // Without a style there is no fill at all.
    e.set_table_style(Some("{2D5ABB26-0587-4C30-8999-92F81FD0307C}"))
        .unwrap();
    assert!(!fills(&mut e).contains(&accent));
    e.set_cell_fill(Some(Color::Rgb(0x12_3456))).unwrap();
    assert_eq!(fills(&mut e).iter().filter(|c| **c == 0x12_3456).count(), 1);
    e.toggle_table_option(TOTAL_ROW).unwrap();
    assert!(
        e.table_state()
            .unwrap()
            .options
            .iter()
            .any(|o| o == TOTAL_ROW)
    );
    e.clear_cells().unwrap();
    assert!(!fills(&mut e).contains(&0x12_3456));
}

#[test]
fn text_on_its_side_is_typed_in_where_it_shows() {
    let (mut e, first) = table();
    e.set_row_height(1_800_000).unwrap();
    e.set_text_direction("vert").unwrap();
    let tb = e.text_box(first).unwrap();
    assert_eq!(tb.turn, 90.0);
    // Lines go down from the right edge of the cell.
    let f = tb.frame;
    let near = Point::new(f.x + f.w - 12.0, f.y + 60.0);
    e.click_text(first, near, false);
    let (caret, _) = e.text_selection().unwrap();
    assert_eq!(caret.offset, 1);
}
