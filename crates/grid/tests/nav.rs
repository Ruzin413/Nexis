//! Keyboard movement and selection rules, as in Excel.

use std::collections::BTreeMap;

use ed_grid::nav::{Dir, Rect, Selection, current_region, jump, last_cell};
use ed_model::sheet::{Cell, CellRef, CellValue};
use ed_model::sheet_ops::{MAX_COLS, MAX_ROWS};

fn p(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn sheet(filled: &[(u32, u32)]) -> BTreeMap<CellRef, Cell> {
    filled
        .iter()
        .map(|&(r, c)| {
            (
                p(r, c),
                Cell {
                    value: CellValue::Number(1.0),
                    ..Cell::default()
                },
            )
        })
        .collect()
}

#[test]
fn ctrl_arrow_jumps_like_excel() {
    // Column A: rows 1-3 and 6-7 hold data (zero-based 0..=2 and 5..=6).
    let mut cells = sheet(&[(0, 0), (1, 0), (2, 0), (5, 0), (6, 0)]);
    // A cell with only formatting is not data.
    cells.insert(p(9, 0), Cell::default());
    assert_eq!(
        jump(&cells, p(0, 0), Dir::Down),
        p(2, 0),
        "to the end of the run"
    );
    assert_eq!(
        jump(&cells, p(2, 0), Dir::Down),
        p(5, 0),
        "to the next data"
    );
    assert_eq!(jump(&cells, p(3, 0), Dir::Down), p(5, 0), "from a blank");
    assert_eq!(
        jump(&cells, p(6, 0), Dir::Down),
        p(MAX_ROWS - 1, 0),
        "no more data"
    );
    assert_eq!(jump(&cells, p(2, 0), Dir::Up), p(0, 0));
    assert_eq!(jump(&cells, p(5, 0), Dir::Up), p(2, 0));
    assert_eq!(jump(&cells, p(0, 0), Dir::Up), p(0, 0), "at the edge");
    assert_eq!(jump(&cells, p(0, 2), Dir::Left), p(0, 0));
    assert_eq!(jump(&cells, p(0, 0), Dir::Right), p(0, MAX_COLS - 1));
    let row = sheet(&[(4, 1), (4, 2), (4, 3), (4, 8)]);
    assert_eq!(jump(&row, p(4, 1), Dir::Right), p(4, 3));
    assert_eq!(jump(&row, p(4, 3), Dir::Right), p(4, 8));
    assert_eq!(jump(&row, p(4, 8), Dir::Left), p(4, 3));
    assert_eq!(jump(&row, p(4, 0), Dir::Right), p(4, 1));
}

#[test]
fn shift_moves_the_far_corner_and_keeps_the_active_cell() {
    let cells = sheet(&[]);
    let mut s = Selection::at(p(2, 2));
    s.arrow(&cells, Dir::Down, false, true);
    s.arrow(&cells, Dir::Right, false, true);
    assert_eq!(s.active, p(2, 2));
    assert_eq!(s.rect(), Rect::spanning(p(2, 2), p(3, 3)));
    s.arrow(&cells, Dir::Up, false, true);
    s.arrow(&cells, Dir::Up, false, true);
    assert_eq!(s.rect(), Rect::spanning(p(1, 2), p(2, 3)));
    s.arrow(&cells, Dir::Left, false, false);
    assert_eq!(s, Selection::at(p(2, 1)));
    s.arrow(&cells, Dir::Left, false, false);
    s.arrow(&cells, Dir::Left, false, false);
    assert_eq!(s.active, p(2, 0), "stops at column A");
}

#[test]
fn enter_and_tab_cycle_inside_a_selection() {
    let mut s = Selection {
        active: p(0, 0),
        anchor: p(0, 0),
        corner: p(1, 1),
    };
    let mut seen = Vec::new();
    for _ in 0..4 {
        s.advance(Dir::Down);
        seen.push(s.active);
    }
    assert_eq!(seen, [p(1, 0), p(0, 1), p(1, 1), p(0, 0)]);
    assert_eq!(s.rect(), Rect::spanning(p(0, 0), p(1, 1)));
    s.advance(Dir::Right);
    assert_eq!(s.active, p(0, 1));
    s.advance(Dir::Right);
    assert_eq!(s.active, p(1, 0));
    let mut one = Selection::at(p(4, 4));
    one.advance(Dir::Right);
    assert_eq!(one, Selection::at(p(4, 5)));
}

#[test]
fn page_and_select_all() {
    let mut s = Selection::at(p(5, 1));
    s.page(true, 20, false);
    assert_eq!(s.active, p(25, 1));
    s.page(false, 100, false);
    assert_eq!(s.active, p(0, 1));

    let cells = sheet(&[(1, 1), (1, 2), (2, 2), (3, 3), (9, 9)]);
    assert_eq!(
        current_region(&cells, p(1, 1)),
        Rect::spanning(p(1, 1), p(3, 3))
    );
    let mut s = Selection::at(p(1, 1));
    s.select_all(&cells);
    assert_eq!(s.rect(), Rect::spanning(p(1, 1), p(3, 3)));
    s.select_all(&cells);
    assert_eq!(s.rect(), Rect::whole_sheet());
    assert_eq!(last_cell(&cells), p(9, 9));
}

#[test]
fn rect_names() {
    assert_eq!(Rect::cell(p(0, 0)).name(), "A1");
    assert_eq!(Rect::spanning(p(9, 27), p(0, 1)).name(), "B1:AB10");
    assert!(Rect::whole_sheet().full_rows() && Rect::whole_sheet().full_cols());
}
