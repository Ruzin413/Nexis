//! Links of cells.

use ed_grid::clip::copy;
use ed_grid::{Book, Rect};
use ed_model::sheet::{CellLink, CellRef};

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn r(name: &str) -> Rect {
    Book::new().cells_named(0, name).unwrap().1
}

fn target(b: &Book, name: &str) -> Option<String> {
    let link = b.link_at(0, r(name).top_left());
    link.map(|l| l.target.clone())
}

const WEB: &str = "https://example.com";

#[test]
fn a_link_is_set_and_taken_off_in_one_step() {
    let mut b = Book::new();
    b.enter(0, at(0, 0), "यहाँ").unwrap();
    b.set_link(0, &[r("A1")], WEB, "Example", None).unwrap();
    let style = b.cell_style(0, at(0, 0)).clone();
    assert!(style.underline && style.font_color == Some(0x0563C1));
    assert_eq!(b.edit_text(0, at(0, 0)), "यहाँ");
    b.remove_links(0, &[r("A1")]).unwrap();
    assert!(!b.cell_style(0, at(0, 0)).underline);
    assert_eq!(target(&b, "A1"), None);
    assert!(b.undo() && b.undo());
    assert_eq!(target(&b, "A1"), None);
    assert!(!b.cell_style(0, at(0, 0)).underline);
    assert_eq!(b.edit_text(0, at(0, 0)), "यहाँ");
}

#[test]
fn a_part_of_a_link_can_lead_elsewhere() {
    let mut b = Book::new();
    b.set_link(0, &[r("A1:A5")], WEB, "", Some("Web")).unwrap();
    assert_eq!(b.edit_text(0, at(0, 0)), "Web");
    b.set_link(0, &[r("A3")], "#B1", "", None).unwrap();
    let of = |n| target(&b, n);
    assert_eq!((of("A2"), of("A3")), (Some(WEB.into()), Some("#B1".into())));
    assert_eq!((of("A5"), of("A6")), (Some(WEB.into()), None));
    // Clearing the text takes the link too.
    b.clear(0, r("A1:A2")).unwrap();
    assert_eq!(
        (target(&b, "A1"), target(&b, "A4")),
        (None, Some(WEB.into()))
    );
    assert!(b.set_link(0, &[r("A1")], "", "", None).is_err());
}

#[test]
fn links_are_copied_and_moved_with_their_cells() {
    let mut b = Book::new();
    b.set_link(0, &[r("A2")], WEB, "Tip", Some("Web")).unwrap();
    let clip = copy(&b, 0, r("A1:B2"), false);
    b.paste_clip(0, &clip, r("D1:G2")).unwrap();
    assert_eq!(target(&b, "D2"), Some(WEB.into()));
    assert_eq!(
        (target(&b, "F2"), target(&b, "E2")),
        (Some(WEB.into()), None)
    );
    let one = copy(&b, 0, r("A2"), false);
    b.paste_clip(0, &one, r("A10:A20")).unwrap();
    let links = &b.sheet(0).unwrap().links;
    let last: &CellLink = links.last().unwrap();
    assert_eq!(
        (Rect::from(last.range), last.tip.as_str()),
        (r("A10:A20"), "Tip")
    );
    let cut = copy(&b, 0, r("A2"), true);
    b.paste_clip(0, &cut, r("C9")).unwrap();
    assert_eq!(
        (target(&b, "A2"), target(&b, "C9")),
        (None, Some(WEB.into()))
    );
}

#[test]
fn links_into_the_workbook_follow_names_and_rows() {
    let mut b = Book::new();
    b.add_sheet().unwrap();
    b.set_link(0, &[r("A1")], "#'Sheet2'!B5", "", None).unwrap();
    b.rename_sheet(1, "बिक्री 2").unwrap();
    b.insert(1, ed_model::sheet_ops::Axis::Rows, 0, 2).unwrap();
    let place = target(&b, "A1").unwrap();
    assert_eq!(b.cells_named(0, &place[1..]), Some((1, r("B7"))));
}
