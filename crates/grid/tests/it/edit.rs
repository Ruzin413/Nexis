//! The cell editor's text: clusters, UTF-16 positions, composition.

use ed_grid::edit::LineEdit;
use ed_grid::view::{width_chars, width_px};

#[test]
fn backspace_removes_a_whole_cluster_never_part_of_one() {
    let mut e = LineEdit::new("नमस्ते");
    e.backspace();
    // The vowel sign never stays without its consonant.
    assert!("नमस्ते".starts_with(&e.text));
    assert!(!e.text.ends_with('त'));
    assert!(!e.text.ends_with('्'));
    let mut e = LineEdit::new("कि");
    e.backspace();
    assert_eq!(e.text, "");
}

#[test]
fn caret_moves_by_cluster_and_word() {
    let mut e = LineEdit::new("ab नमस्ते");
    e.move_to(0);
    e.right(false, false);
    assert_eq!(e.cursor(), 1);
    e.right(false, true);
    assert_eq!(e.cursor(), 2);
    e.right(false, true);
    assert_eq!(e.cursor(), e.text.len());
    e.left(true, false);
    assert!(e.text.is_char_boundary(e.cursor()));
    assert!(!e.sel.is_empty());
    // A position inside a cluster snaps to its start.
    e.move_to("ab न".len() + 1);
    assert_eq!(e.cursor(), "ab न".len());
}

#[test]
fn utf16_positions_map_to_bytes() {
    let e = LineEdit::new("a😀बी");
    assert_eq!(e.to_utf16(1), 1);
    assert_eq!(e.to_utf16(5), 3);
    assert_eq!(e.from_utf16(3), 5);
    assert_eq!(e.to_utf16(e.text.len()), 5);
    assert_eq!(e.range_from_utf16(&(1..3)), 1..5);
}

#[test]
fn composition_marks_then_commits() {
    let mut e = LineEdit::new("=");
    e.replace_and_mark(None, "न", None);
    assert_eq!(e.marked, Some(1..4));
    e.replace_and_mark(None, "नम", Some(2..2));
    assert_eq!(e.text, "=नम");
    assert_eq!(e.cursor(), e.text.len());
    e.replace_utf16(None, "नमस्ते");
    assert_eq!(e.text, "=नमस्ते");
    assert_eq!(e.marked, None);
    assert_eq!(e.cursor(), e.text.len());
}

#[test]
fn line_breaks_become_spaces() {
    let mut e = LineEdit::new("a");
    e.insert("b\r\nc\nd");
    assert_eq!(e.text, "ab c d");
}

#[test]
fn column_widths_convert_like_excel() {
    // Excel writes these for columns 64 and 145 pixels wide.
    assert_eq!(width_px(9.140625), 64.0);
    assert_eq!(width_px(20.7109375), 145.0);
    assert_eq!(width_px(0.0), 0.0);
    assert_eq!(width_chars(64.0), 9.140625);
    assert_eq!(width_chars(145.0), 20.7109375);
    assert_eq!(width_chars(0.0), 0.0);
}
