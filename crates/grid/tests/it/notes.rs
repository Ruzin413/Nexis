//! Notes on cells. What becomes of them when cells are copied, cut and
//! sorted was looked up in the real Excel.

use ed_grid::clip::copy;
use ed_grid::{Book, Rect, SortKey};
use ed_model::sheet::CellRef;

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn notes(b: &Book, sheet: usize) -> Vec<(u32, u32, &str)> {
    let list = &b.sheet(sheet).unwrap().comments;
    list.iter()
        .map(|(p, n)| (p.row, p.col, n.text.as_str()))
        .collect()
}

fn book() -> Book {
    let mut b = Book::new();
    for (row, n) in ["3", "1", "2", "5", "4"].iter().enumerate() {
        b.enter(0, at(row as u32, 0), n).unwrap();
    }
    b.set_note(0, at(0, 0), "three", "Sita").unwrap();
    b.set_note(0, at(2, 0), "दुई", "Sita").unwrap();
    b
}

#[test]
fn a_note_is_written_changed_and_deleted() {
    let mut b = book();
    b.set_note(0, at(0, 0), "drei", "Ram").unwrap();
    let note = b.note_at(0, at(0, 0)).unwrap();
    assert_eq!((note.author.as_str(), note.text.as_str()), ("Sita", "drei"));
    b.set_note(0, at(0, 0), "", "Ram").unwrap();
    assert_eq!(notes(&b, 0), [(2, 0, "दुई")]);
    assert!(b.undo());
    assert!(b.undo());
    assert_eq!(notes(&b, 0), [(0, 0, "three"), (2, 0, "दुई")]);
    b.clear_notes(0, Rect::spanning(at(0, 0), at(9, 9)))
        .unwrap();
    assert!(notes(&b, 0).is_empty());
}

#[test]
fn notes_go_with_their_cells() {
    let mut b = book();
    let r = Rect::spanning(at(0, 0), at(4, 0));
    let key = SortKey {
        col: 0,
        descending: false,
    };
    b.sort(0, r, &[key], false).unwrap();
    assert_eq!(notes(&b, 0), [(1, 0, "दुई"), (2, 0, "three")]);
    // Copied with the cells, over those that are there.
    b.set_note(0, at(0, 2), "old", "Ram").unwrap();
    let clip = copy(&b, 0, Rect::spanning(at(0, 0), at(2, 0)), false);
    b.paste_clip(0, &clip, Rect::cell(at(0, 2))).unwrap();
    assert_eq!(
        notes(&b, 0),
        [(1, 0, "दुई"), (1, 2, "दुई"), (2, 0, "three"), (2, 2, "three")]
    );
    assert!(b.undo());
    assert_eq!(notes(&b, 0).len(), 3);
}

#[test]
fn cut_notes_leave_their_place() {
    let mut b = book();
    let clip = copy(&b, 0, Rect::spanning(at(0, 0), at(2, 0)), true);
    b.paste_clip(0, &clip, Rect::cell(at(1, 0))).unwrap();
    assert_eq!(notes(&b, 0), [(1, 0, "three"), (3, 0, "दुई")]);
    let other = b.add_sheet().unwrap();
    let clip = copy(&b, 0, Rect::cell(at(1, 0)), true);
    b.paste_clip(other, &clip, Rect::cell(at(5, 5))).unwrap();
    assert_eq!(notes(&b, 0), [(3, 0, "दुई")]);
    assert_eq!(notes(&b, other), [(5, 5, "three")]);
    assert!(b.undo());
    assert_eq!(notes(&b, 0).len(), 2);
    assert!(notes(&b, other).is_empty());
}
