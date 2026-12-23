//! The Word editor without a window. Layout checks use `FakeShaper`: every
//! character is one cluster half the font size wide, so expected positions
//! are simple arithmetic.

use std::time::Instant;

use ed_model::doc::{
    Align, Block, BlockId, CharFormat, Container, Doc, Inline, LineSpacing, OBJECT, Opaque,
    ParaFormat, ParaProp, Paragraph, Pos, RichText,
};
use ed_model::doc_ops::DocOp;
use ed_model::history::Document;
use ed_text::FakeShaper;
use proptest::prelude::*;

use super::*;

/// A new document (Word's styles and lists) with these paragraphs.
fn doc_with(paras: &[&str]) -> Doc {
    let mut doc = ed_docx::blank();
    let first = doc.body()[0];
    if let Some(t) = paras.first().filter(|t| !t.is_empty()) {
        doc.apply(&DocOp::insert_text(
            Pos::new(first, 0),
            t,
            CharFormat::default(),
        ))
        .unwrap();
    }
    for t in paras.iter().skip(1) {
        doc.append(
            Container::Body,
            Block::Paragraph(Paragraph::new(t, ParaFormat::default())),
        )
        .unwrap();
    }
    doc
}

fn editor(paras: &[&str]) -> DocEditor<FakeShaper> {
    let mut e = DocEditor::new(FakeShaper, doc_with(paras));
    e.set_viewport(700.0);
    e.display_list();
    e
}

fn texts(e: &DocEditor<FakeShaper>) -> Vec<String> {
    e.doc()
        .body()
        .iter()
        .filter_map(|b| e.doc().paragraph(*b))
        .map(|p| p.text.text.clone())
        .collect()
}

fn para(e: &DocEditor<FakeShaper>, i: usize) -> BlockId {
    e.doc().body()[i]
}

fn caret(e: &DocEditor<FakeShaper>) -> Pos {
    e.selection().head
}

fn type_chars(e: &mut DocEditor<FakeShaper>, s: &str) {
    for c in s.chars() {
        e.type_text(&c.to_string());
    }
}

fn undo_all(e: &mut DocEditor<FakeShaper>) {
    while e.undo() {}
}

#[test]
fn typing_is_one_undo_step_and_redo_brings_it_back() {
    let mut e = editor(&[""]);
    let before = e.doc().clone();
    type_chars(&mut e, "Hello world");
    assert_eq!(texts(&e), ["Hello world"]);
    assert_eq!(caret(&e), Pos::new(para(&e, 0), 11));
    assert!(e.is_modified());
    assert!(e.undo());
    assert!(!e.can_undo());
    assert_eq!(*e.doc(), before);
    assert_eq!(caret(&e), Pos::new(para(&e, 0), 0));
    assert!(e.redo());
    assert_eq!(texts(&e), ["Hello world"]);
    assert_eq!(caret(&e), Pos::new(para(&e, 0), 11));
    // A movement ends the step.
    e.move_cursor(Motion::Left, false);
    type_chars(&mut e, "!");
    assert_eq!(texts(&e), ["Hello worl!d"]);
    e.undo();
    assert_eq!(texts(&e), ["Hello world"]);
}

#[test]
fn enter_backspace_and_delete_across_paragraphs() {
    let mut e = editor(&[""]);
    let original = e.doc().clone();
    type_chars(&mut e, "ab");
    e.newline();
    type_chars(&mut e, "cd");
    assert_eq!(texts(&e), ["ab", "cd"]);
    let second = para(&e, 1);
    assert_eq!(caret(&e), Pos::new(second, 2));
    e.move_cursor(Motion::LineStart, false);
    e.backspace();
    assert_eq!(texts(&e), ["abcd"]);
    assert_eq!(caret(&e), Pos::new(para(&e, 0), 2));
    // Delete at a paragraph's end joins the next one.
    e.newline();
    assert_eq!(texts(&e), ["ab", "cd"]);
    e.move_cursor(Motion::Left, false);
    assert_eq!(caret(&e), Pos::new(para(&e, 0), 2));
    e.delete_forward();
    assert_eq!(texts(&e), ["abcd"]);
    undo_all(&mut e);
    assert_eq!(*e.doc(), original);
}

#[test]
fn deleting_a_selection_over_paragraphs_joins_them_and_undo_restores_ids() {
    let mut e = editor(&["one", "two", "three"]);
    let original = e.doc().clone();
    let ids: Vec<BlockId> = e.doc().body().to_vec();
    e.select_range(Pos::new(ids[0], 1), Pos::new(ids[2], 2));
    assert_eq!(e.selected_text(), "ne\ntwo\nth");
    e.type_text("X");
    assert_eq!(texts(&e), ["oXree"]);
    assert_eq!(e.doc().body(), &ids[..1]);
    e.undo();
    assert_eq!(*e.doc(), original);
    assert_eq!(e.doc().body(), &ids[..]);
    assert_eq!(
        e.selection(),
        Selection {
            anchor: Pos::new(ids[0], 1),
            head: Pos::new(ids[2], 2)
        }
    );
}

#[test]
fn typing_continues_the_formatting_at_the_cursor() {
    let mut doc = doc_with(&[""]);
    let p = doc.body()[0];
    let bold = CharFormat {
        bold: Some(true),
        ..CharFormat::default()
    };
    doc.apply(&DocOp::insert_text(
        Pos::new(p, 0),
        "plain ",
        CharFormat::default(),
    ))
    .unwrap();
    doc.apply(&DocOp::insert_text(Pos::new(p, 6), "bold", bold.clone()))
        .unwrap();
    let mut e = DocEditor::new(FakeShaper, doc);
    e.move_cursor(Motion::DocEnd, false);
    type_chars(&mut e, "er");
    let spans = &e.doc().paragraph(p).unwrap().text.spans;
    assert_eq!(spans.len(), 2);
    assert_eq!(spans[1].len, "bolder".len());
    assert_eq!(spans[1].format, bold);
    // At a paragraph's start the following text's format is used.
    e.move_cursor(Motion::DocStart, false);
    type_chars(&mut e, ">");
    assert_eq!(
        e.doc().paragraph(p).unwrap().text.spans[0].format,
        CharFormat::default()
    );
    // Ctrl+B inside a word is for all of it, at its end for what is typed
    // next.
    e.select_range(Pos::new(p, 9), Pos::new(p, 9));
    let was = e.char_state().bold;
    e.toggle_bold();
    let t = &e.doc().paragraph(p).unwrap().text;
    assert_eq!(t.text, ">plain bolder");
    let all = |r: std::ops::Range<usize>, on: bool| {
        r.clone()
            .all(|i| t.format_at(i).unwrap().bold.unwrap_or(false) == on)
    };
    assert!(all(7..13, !was) && t.format_at(6).unwrap().bold != Some(!was));
    e.undo();
    e.move_cursor(Motion::DocEnd, false);
    e.toggle_bold();
    assert!(!e.char_state().bold);
    type_chars(&mut e, "!");
    let t = &e.doc().paragraph(p).unwrap().text;
    assert_eq!(t.text, ">plain bolder!");
    assert_eq!(t.format_at(t.len() - 1).unwrap().bold, Some(false));
    e.toggle_bold();
    type_chars(&mut e, "?");
    // Enter at the end keeps the formatting for the new paragraph.
    e.newline();
    type_chars(&mut e, "x");
    let q = para(&e, 1);
    assert_eq!(
        e.doc().paragraph(q).unwrap().text.spans[0].format.bold,
        Some(true)
    );
}

#[test]
fn the_object_character_is_never_typed_pasted_or_split() {
    let mut doc = doc_with(&[""]);
    let p = doc.body()[0];
    let mut text = RichText::plain("a", CharFormat::default());
    text.push_object(
        Inline::Opaque(Opaque {
            kind: "field".into(),
            text: "PAGE".into(),
            raw: "<w:fldSimple/>".into(),
        }),
        CharFormat::default(),
    );
    text.push_str("b", CharFormat::default());
    doc.apply(&DocOp::InsertText {
        at: Pos::new(p, 0),
        text,
    })
    .unwrap();
    let original = doc.clone();
    let mut e = DocEditor::new(FakeShaper, doc);
    e.set_viewport(500.0);
    e.display_list();
    e.move_cursor(Motion::DocEnd, false);
    e.type_text("x\u{FFFC}y");
    e.insert_text("p\u{FFFC}q\nr", "Paste");
    e.compose_utf16(None, "\u{FFFC}", None);
    let all: String = texts(&e).concat();
    assert_eq!(all.matches(OBJECT).count(), 1, "{all:?}");
    assert_eq!(e.doc().paragraph(p).unwrap().text.objects.len(), 1);
    // The cursor steps over the object whole.
    e.move_cursor(Motion::DocStart, false);
    e.move_cursor(Motion::Right, false);
    e.move_cursor(Motion::Right, false);
    assert_eq!(caret(&e).offset, 1 + OBJECT.len_utf8());
    // Backspace deletes it as one character, and undo brings it back.
    e.backspace();
    assert!(e.doc().paragraph(p).unwrap().text.objects.is_empty());
    e.move_cursor(Motion::DocStart, false);
    undo_all(&mut e);
    assert_eq!(*e.doc(), original);
}

#[test]
fn a_keystroke_reshapes_one_paragraph_of_ten_thousand() {
    let lines: Vec<String> = (0..10_000)
        .map(|i| format!("Paragraph {i} with some words in it and नेपाली अक्षर too."))
        .collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let start = Instant::now();
    let mut e = DocEditor::new(FakeShaper, doc_with(&refs));
    e.set_viewport(900.0);
    e.display_list();
    let opened = start.elapsed();
    let visible = e.shaped_paragraphs();
    assert!(
        visible < 60,
        "{visible} paragraphs shaped to show one screen"
    );
    e.scroll_by(5000.0);
    e.display_list();
    let target = e.doc().body()[4999];
    e.select_range(Pos::new(target, 3), Pos::new(target, 3));
    e.display_list();
    let mut worst = std::time::Duration::ZERO;
    for c in "typed".chars() {
        let before = e.shaped_paragraphs();
        let t = Instant::now();
        e.type_text(&c.to_string());
        e.display_list();
        worst = worst.max(t.elapsed());
        assert_eq!(
            e.shaped_paragraphs() - before,
            1,
            "one keystroke, one paragraph"
        );
    }
    // Enter makes two paragraphs out of one.
    let before = e.shaped_paragraphs();
    e.newline();
    e.display_list();
    assert!(e.shaped_paragraphs() - before <= 2);
    eprintln!("10,000 paragraphs: opened in {opened:?}, slowest keystroke {worst:?}");
    assert!(worst.as_millis() < 250, "{worst:?}");
    assert_eq!(e.word_count(), 10_000 * 11 + 1);
}

#[test]
fn composition_replaces_itself_and_ends_on_commit() {
    let mut e = editor(&["ab"]);
    let p = para(&e, 0);
    e.move_cursor(Motion::DocEnd, false);
    e.compose_utf16(None, "क", None);
    assert_eq!(e.composition_utf16(), Some(2..3));
    e.compose_utf16(None, "कि", None);
    assert_eq!(texts(&e), ["abकि"]);
    assert_eq!(e.composition_utf16(), Some(2..4));
    e.replace_utf16(None, "की");
    assert_eq!(texts(&e), ["abकी"]);
    assert_eq!(e.composition_utf16(), None);
    assert_eq!(caret(&e), Pos::new(p, 2 + "की".len()));
    assert_eq!(e.selection_utf16(), (4..4, false));
    assert_eq!(e.text_utf16(0..4), "abकी");
    // All of it is one undo step.
    e.undo();
    assert_eq!(texts(&e), ["ab"]);
}

#[test]
fn utf16_offsets_cross_paragraphs() {
    let mut e = editor(&["ab", "नमस्ते", "c"]);
    let ids: Vec<BlockId> = e.doc().body().to_vec();
    // "ab\n" is 3 units, "नमस्ते\n" 7.
    e.select_range(Pos::new(ids[1], 0), Pos::new(ids[2], 1));
    assert_eq!(e.selection_utf16(), (3..11, false));
    assert_eq!(e.text_utf16(1..11), "b\nनमस्ते\nc");
    e.replace_utf16(Some(1..3), "Z");
    assert_eq!(texts(&e), ["aZनमस्ते", "c"]);
    assert_eq!(e.text_utf16(0..100), "aZनमस्ते\nc");
}

#[test]
fn enter_after_a_heading_gives_normal_and_ends_empty_list_items() {
    let mut e = editor(&["Title text"]);
    e.apply_style(StyleChoice::Heading1);
    assert_eq!(e.para_state().style.unwrap().0, "Heading1");
    e.move_cursor(Motion::DocEnd, false);
    e.newline();
    assert_eq!(e.para_state().style.unwrap().0, "Normal");
    type_chars(&mut e, "item");
    e.toggle_bullets();
    assert!(e.para_state().bullets);
    e.newline();
    // The new item is in the list too...
    assert!(e.para_state().bullets);
    // ...Tab makes it a level deeper, Shift+Tab undoes that...
    e.tab(false);
    assert_eq!(e.para_state().level, 1);
    e.tab(true);
    assert_eq!(e.para_state().level, 0);
    // ...and Enter on the empty item ends the list.
    e.newline();
    assert!(!e.para_state().bullets);
    assert_eq!(texts(&e), ["Title text", "item", ""]);
    // Numbers, and Backspace at an item's start leaves the list.
    type_chars(&mut e, "one");
    e.toggle_numbers();
    assert!(e.para_state().numbers);
    let labels = e.doc().list_labels();
    assert_eq!(labels.get(&para(&e, 2)).map(String::as_str), Some("1."));
    e.move_cursor(Motion::LineStart, false);
    e.backspace();
    assert!(!e.para_state().numbers);
    assert_eq!(texts(&e), ["Title text", "item", "one"]);
    // Tab outside a list types a tab.
    e.tab(false);
    assert_eq!(texts(&e)[2], "\tone");
}

#[test]
fn formatting_commands_set_and_show_their_state() {
    let mut e = editor(&["Some text here", "second"]);
    let original = e.doc().clone();
    let ids: Vec<BlockId> = e.doc().body().to_vec();
    e.select_range(Pos::new(ids[0], 5), Pos::new(ids[0], 9));
    e.toggle_bold();
    e.toggle_italic();
    e.toggle_underline();
    e.toggle_strike();
    e.set_size(16.0);
    e.set_font("Arial");
    e.set_color(Some(0xC00000));
    let s = e.char_state();
    assert!(s.bold && s.italic && s.underline && s.strike);
    assert_eq!(s.size, Some(16.0));
    assert_eq!(s.font.as_deref(), Some("Arial"));
    assert_eq!(s.color, Some(0xC00000));
    let t = &e.doc().paragraph(ids[0]).unwrap().text;
    assert_eq!(t.spans.len(), 3);
    assert_eq!(t.spans[1].len, 4);
    // Toggling again turns bold off only there.
    e.toggle_bold();
    assert!(!e.char_state().bold);
    // A selection over bold and plain text is not bold.
    e.select_range(Pos::new(ids[0], 0), Pos::new(ids[0], 9));
    assert!(!e.char_state().italic);
    for (align, want) in [
        (Align::Center, Align::Center),
        (Align::Right, Align::Right),
        (Align::Justify, Align::Justify),
        (Align::Left, Align::Left),
    ] {
        e.select_range(Pos::new(ids[0], 0), Pos::new(ids[1], 2));
        e.set_align(align);
        assert_eq!(e.para_state().align, Some(want.clone()));
        let f = e.doc().para_format(ids[1]).unwrap();
        assert_eq!(f.align, Some(want));
    }
    e.set_line_spacing(2.0);
    e.set_spacing(6.0, 12.0);
    let f = e.doc().para_format(ids[0]).unwrap();
    assert_eq!(f.line_spacing, Some(ed_model::doc::LineSpacing::Auto(480)));
    assert_eq!((f.space_before, f.space_after), (Some(120), Some(240)));
    for choice in [
        StyleChoice::Title,
        StyleChoice::Heading2,
        StyleChoice::Normal,
    ] {
        e.apply_style(choice);
    }
    assert_eq!(e.para_state().style.unwrap().0, "Normal");
    undo_all(&mut e);
    assert_eq!(*e.doc(), original);
}

#[test]
fn a_style_the_document_lacks_is_added() {
    let mut doc = Doc::new();
    let p = doc.body()[0];
    doc.apply(&DocOp::insert_text(
        Pos::new(p, 0),
        "x",
        CharFormat::default(),
    ))
    .unwrap();
    let mut e = DocEditor::new(FakeShaper, doc);
    e.apply_style(StyleChoice::Heading1);
    let st = e.doc().styles.get("Heading1").unwrap();
    assert_eq!(st.chars.size, Some(32));
    assert_eq!(
        e.doc().para_format(p).unwrap().style.as_deref(),
        Some("Heading1")
    );
    e.undo();
    assert!(e.doc().styles.is_empty());
}

#[test]
fn lines_wrap_inside_the_margins_and_pages_break() {
    // A4 with one-inch margins: the column is 9026 twips = 601.7 px; at
    // 11 pt a fake character is 7.33 px, so 82 fit on a line.
    let word = "abcdefghi ";
    let long = word.repeat(30);
    let paras: Vec<&str> = std::iter::repeat_n(long.as_str(), 60).collect();
    let mut e = editor(&paras);
    let first = para(&e, 0);
    let l = e.core.layout(first).unwrap();
    let line_lens: Vec<usize> = l.lines.iter().map(|l| l.end - l.start).collect();
    assert_eq!(line_lens[0], 80, "eight words of ten characters");
    assert!(l.lines.iter().all(|line| line.left == 0.0));
    let column = e.core.sheet(0).column;
    assert!((column - 9026.0 / 15.0).abs() < 0.01);
    // Every line sits inside the text area of its page.
    let pages = e.core.sheet(0).pages;
    let mut seen_pages = std::collections::BTreeSet::new();
    for i in 0..e.core.items.len() {
        e.core.ensure_item(i);
        let id = e.core.items[i].id;
        let (_, top) = e.core.origin(id);
        let l = e.core.layouts.get(&id).unwrap();
        for line in &l.lines {
            let y = top + line.top as f64;
            let p = pages.page_of(y);
            seen_pages.insert(p);
            assert!(y >= pages.text_top(p) - 1e-6, "line above the margin");
            assert!(
                y + line.height as f64 <= pages.text_bottom(p) + 1e-6,
                "line below the margin on page {p}"
            );
        }
    }
    let (_, total) = e.page_info();
    assert_eq!(seen_pages.len(), total);
    // 60 paragraphs of 4 lines of 15.8 px and 10.7 px after: 4,440 px on
    // pages with 931 px of text.
    assert!((5..=6).contains(&total), "{total} pages");
    e.move_cursor(Motion::DocEnd, false);
    assert_eq!(e.page_info(), (total, total));
    // A page break character starts a new page.
    let mut e = editor(&["before"]);
    e.move_cursor(Motion::DocEnd, false);
    e.type_text("\u{C}after");
    assert_eq!(e.page_info(), (2, 2));
}

#[test]
fn clicks_and_vertical_movement_find_the_right_place() {
    let mut e = editor(&["first line", "second"]);
    let ids: Vec<BlockId> = e.doc().body().to_vec();
    let (x, top) = e.core.origin(ids[1]);
    let view = e.core.view_top();
    // Half a character past the fourth character of "second".
    let size = 22.0 * 96.0 / 72.0 / 2.0;
    let at = Point {
        x: x + 4.0 * size * 0.5 + 1.0,
        y: (top - view) as f32 + 5.0,
    };
    e.click(at, false);
    assert_eq!(caret(&e), Pos::new(ids[1], 4));
    e.move_cursor(Motion::Up, false);
    assert_eq!(caret(&e), Pos::new(ids[0], 4));
    e.move_cursor(Motion::Down, false);
    assert_eq!(caret(&e), Pos::new(ids[1], 4));
    e.move_cursor(Motion::Down, false);
    assert_eq!(caret(&e), Pos::new(ids[1], 6));
    e.click(at, true);
    assert_eq!(e.selected_text(), "nd");
}

#[test]
fn copy_and_paste_keep_formatting() {
    let mut doc = doc_with(&["", "target"]);
    let p = doc.body()[0];
    let bold = CharFormat {
        bold: Some(true),
        ..CharFormat::default()
    };
    doc.apply(&DocOp::insert_text(
        Pos::new(p, 0),
        "plain",
        CharFormat::default(),
    ))
    .unwrap();
    doc.apply(&DocOp::insert_text(Pos::new(p, 5), "BOLD", bold.clone()))
        .unwrap();
    let mut e = DocEditor::new(FakeShaper, doc);
    let ids: Vec<BlockId> = e.doc().body().to_vec();
    e.apply_style(StyleChoice::Heading2);
    e.select_range(Pos::new(ids[0], 3), Pos::new(ids[1], 2));
    let clip = e.copy().unwrap();
    assert_eq!(clip.text, "inBOLD\nta");
    e.select_range(Pos::new(ids[1], 6), Pos::new(ids[1], 6));
    e.paste_clip(&clip);
    assert_eq!(texts(&e), ["plainBOLD", "targetinBOLD", "ta"]);
    let q = e.doc().paragraph(ids[1]).unwrap();
    assert_eq!(q.text.format_at(8).unwrap().bold, Some(true));
    // The whole first paragraph came with its style.
    assert_eq!(q.format.style.as_deref(), Some("Heading2"));
    e.undo();
    assert_eq!(texts(&e), ["plainBOLD", "target"]);
}

#[test]
fn plain_text_for_the_ai_reads_tables_cell_by_cell() {
    let mut doc = doc_with(&["before", "after"]);
    let c1 = doc.new_cell_id();
    let c2 = doc.new_cell_id();
    let table = ed_model::doc::Table {
        grid: vec![2000, 2000],
        rows: vec![ed_model::doc::Row {
            cells: vec![ed_model::doc::Cell::new(c1), ed_model::doc::Cell::new(c2)],
            origin: None,
        }],
        origin: None,
    };
    let t = doc.append(Container::Body, Block::Table(table)).unwrap();
    for (c, text) in [(c1, "x"), (c2, "y")] {
        doc.append(
            Container::Cell(c),
            Block::Paragraph(Paragraph::new(text, ParaFormat::default())),
        )
        .unwrap();
    }
    // Put the table between the two paragraphs.
    let after = doc.body()[1];
    doc.apply(&DocOp::MoveBlocks {
        first: t,
        count: 1,
        parent: Container::Body,
        after: Some(doc.body()[0]),
    })
    .unwrap();
    let mut e = DocEditor::new(FakeShaper, doc);
    e.set_viewport(600.0);
    e.display_list();
    assert_eq!(e.text(), "before\nx\ny\nafter");
    // Moving right goes through the cells in order.
    e.move_cursor(Motion::DocStart, false);
    for _ in 0..7 {
        e.move_cursor(Motion::Right, false);
    }
    let x_para = e.doc().table(t).unwrap().rows[0].cells[0].blocks[0];
    assert_eq!(caret(&e), Pos::new(x_para, 0));
    e.type_text("Q");
    assert_eq!(e.doc().paragraph(x_para).unwrap().text.text, "Qx");
    e.move_cursor(Motion::DocEnd, false);
    assert_eq!(caret(&e).block, after);
    assert!(
        e.display_list()
            .items
            .iter()
            .any(|i| matches!(i, ed_render::Item::Line { .. }))
    );
}

// ---- Random editing, then undo of everything ----

#[derive(Clone, Debug)]
enum Cmd {
    Type(String),
    Paste(String),
    Newline,
    LineBreak,
    Backspace,
    Delete,
    Move(Motion, bool),
    SelectAll,
    Bold,
    Italic,
    Size(f32),
    Align(u8),
    Bullets,
    Numbers,
    Tab(bool),
    Style(u8),
    Undo,
    Redo,
    Compose(String),
    CopyPaste,
}

fn piece() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("a".to_string()),
        Just("word ".to_string()),
        Just("क्ष".to_string()),
        Just("ि".to_string()),
        Just("\u{FFFC}".to_string()),
        Just(" ".to_string()),
        Just("\t".to_string()),
        Just("\n".to_string()),
        Just("नेपाली".to_string()),
    ]
}

fn motion() -> impl Strategy<Value = Motion> {
    prop_oneof![
        Just(Motion::Left),
        Just(Motion::Right),
        Just(Motion::Up),
        Just(Motion::Down),
        Just(Motion::WordLeft),
        Just(Motion::WordRight),
        Just(Motion::LineStart),
        Just(Motion::LineEnd),
        Just(Motion::DocStart),
        Just(Motion::DocEnd),
    ]
}

fn cmd() -> impl Strategy<Value = Cmd> {
    prop_oneof![
        4 => piece().prop_map(Cmd::Type),
        1 => proptest::collection::vec(piece(), 1..4).prop_map(|v| Cmd::Paste(v.concat())),
        2 => Just(Cmd::Newline),
        1 => Just(Cmd::LineBreak),
        2 => Just(Cmd::Backspace),
        2 => Just(Cmd::Delete),
        4 => (motion(), any::<bool>()).prop_map(|(m, e)| Cmd::Move(m, e)),
        1 => Just(Cmd::SelectAll),
        1 => Just(Cmd::Bold),
        1 => Just(Cmd::Italic),
        1 => (8.0f32..30.0).prop_map(Cmd::Size),
        1 => (0u8..4).prop_map(Cmd::Align),
        1 => Just(Cmd::Bullets),
        1 => Just(Cmd::Numbers),
        1 => any::<bool>().prop_map(Cmd::Tab),
        1 => (0u8..4).prop_map(Cmd::Style),
        1 => Just(Cmd::Undo),
        1 => Just(Cmd::Redo),
        1 => piece().prop_map(Cmd::Compose),
        1 => Just(Cmd::CopyPaste),
    ]
}

fn run_cmd(e: &mut DocEditor<FakeShaper>, c: &Cmd) {
    match c {
        Cmd::Type(t) => e.type_text(t),
        Cmd::Paste(t) => e.insert_text(t, "Paste"),
        Cmd::Newline => e.newline(),
        Cmd::LineBreak => e.line_break(),
        Cmd::Backspace => e.backspace(),
        Cmd::Delete => e.delete_forward(),
        Cmd::Move(m, x) => e.move_cursor(*m, *x),
        Cmd::SelectAll => e.select_all(),
        Cmd::Bold => e.toggle_bold(),
        Cmd::Italic => e.toggle_italic(),
        Cmd::Size(s) => e.set_size(*s),
        Cmd::Align(a) => e.set_align(
            [Align::Left, Align::Center, Align::Right, Align::Justify][*a as usize].clone(),
        ),
        Cmd::Bullets => e.toggle_bullets(),
        Cmd::Numbers => e.toggle_numbers(),
        Cmd::Tab(b) => e.tab(*b),
        Cmd::Style(s) => e.apply_style(
            [
                StyleChoice::Normal,
                StyleChoice::Heading1,
                StyleChoice::Heading2,
                StyleChoice::Title,
            ][*s as usize],
        ),
        Cmd::Undo => {
            e.undo();
        }
        Cmd::Redo => {
            e.redo();
        }
        Cmd::Compose(t) => e.compose_utf16(None, t, None),
        Cmd::CopyPaste => {
            if let Some(clip) = e.copy() {
                e.move_cursor(Motion::DocEnd, false);
                e.paste_clip(&clip);
            }
        }
    }
}

fn check_doc(e: &mut DocEditor<FakeShaper>) {
    let doc = e.doc().clone();
    for id in doc.blocks_in_order() {
        if let Some(p) = doc.paragraph(id) {
            p.text.check().unwrap();
        }
    }
    let sel = e.selection();
    for p in [sel.anchor, sel.head] {
        doc.check_pos(p).unwrap();
    }
    e.display_list();
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn random_editing_then_undo_of_all_restores_the_document(
        start in proptest::collection::vec(piece(), 0..6),
        cmds in proptest::collection::vec(cmd(), 1..40),
    ) {
        let first = start.concat();
        let paras: Vec<&str> = first.split('\n').collect();
        let mut doc = doc_with(&[""]);
        let p = doc.body()[0];
        let text = ed_model::doc::clean_text(&paras.join(" "));
        if !text.is_empty() {
            doc.apply(&DocOp::insert_text(Pos::new(p, 0), &text, CharFormat::default())).unwrap();
        }
        let original = doc.clone();
        let mut e = DocEditor::new(FakeShaper, doc);
        e.set_viewport(400.0);
        e.display_list();
        for c in &cmds {
            run_cmd(&mut e, c);
            check_doc(&mut e);
        }
        let edited = e.doc().clone();
        let mut steps = 0;
        while e.undo() {
            steps += 1;
            check_doc(&mut e);
        }
        prop_assert_eq!(e.doc(), &original);
        for _ in 0..steps {
            prop_assert!(e.redo());
        }
        prop_assert_eq!(e.doc(), &edited);
        // The layout follows: everything shown is what a fresh editor shows.
        let mut fresh = DocEditor::new(FakeShaper, edited.clone());
        fresh.set_viewport(400.0);
        e.select_all();
        fresh.select_all();
        prop_assert_eq!(e.text(), fresh.text());
        prop_assert_eq!(e.word_count(), fresh.word_count());
    }
}

// ---- What files contain ----

fn picture_doc() -> (Doc, BlockId, BlockId, BlockId) {
    let mut doc = doc_with(&["before", "after"]);
    doc.apply(&DocOp::SetMedia {
        key: "/word/media/dot.png".into(),
        media: Some(ed_model::doc::Media {
            content_type: "image/png".into(),
            bytes: std::sync::Arc::from(&b"not decoded here"[..]),
        }),
    })
    .unwrap();
    let first = doc.body()[0];
    let mut pic = RichText::plain("pic ", CharFormat::default());
    pic.push_object(
        Inline::Image(ed_model::doc::Image {
            media: "/word/media/dot.png".into(),
            // One inch by half an inch.
            width: 914_400,
            height: 457_200,
            ..Default::default()
        }),
        CharFormat::default(),
    );
    doc.apply(&DocOp::InsertText {
        at: Pos::new(first, 6),
        text: pic,
    })
    .unwrap();
    let opaque = doc
        .append(
            Container::Body,
            Block::Opaque(Opaque {
                kind: "text box".into(),
                text: "kept".into(),
                raw: "<w:p><w:r><w:pict/></w:r></w:p>".into(),
            }),
        )
        .unwrap();
    let last = doc
        .append(
            Container::Body,
            Block::Paragraph(Paragraph::new("end", ParaFormat::default())),
        )
        .unwrap();
    (doc, first, opaque, last)
}

#[test]
fn pictures_are_drawn_at_their_size() {
    let (doc, first, _, _) = picture_doc();
    let mut e = DocEditor::new(FakeShaper, doc);
    e.set_viewport(800.0);
    let list = e.display_list();
    let images: Vec<&ed_render::Rect> = list
        .items
        .iter()
        .filter_map(|i| match i {
            ed_render::Item::Image { rect, media } if media == "/word/media/dot.png" => Some(rect),
            _ => None,
        })
        .collect();
    assert_eq!(images.len(), 1);
    let r = images[0];
    assert!(
        (r.w - 96.0).abs() < 0.01 && (r.h - 48.0).abs() < 0.01,
        "{r:?}"
    );
    // After "beforepic ", ten fake characters of 7.33 px, at the margin.
    let size = 22.0 * 96.0 / 72.0 / 2.0;
    assert!((r.x - (96.0 + 10.0 * size * 0.5)).abs() < 0.01, "{r:?}");
    // The line is as tall as the picture: its bottom sits on the baseline.
    let l = e.core.layout(first).unwrap();
    assert!(l.lines[0].height >= 48.0);
    // A picture wider than the column is scaled to fit it.
    let wide = Inline::Image(ed_model::doc::Image {
        width: 914_400 * 10,
        height: 914_400,
        ..Default::default()
    });
    let b = super::objects::object_box(&wide, 600.0);
    assert_eq!((b.width, b.ascent), (600.0, 60.0));
}

#[test]
fn kept_content_is_a_grey_box_that_can_be_deleted_but_not_edited() {
    let (doc, _, opaque, last) = picture_doc();
    let original = doc.clone();
    let mut e = DocEditor::new(FakeShaper, doc);
    e.set_viewport(800.0);
    let list = e.display_list();
    assert!(list.items.iter().any(|i| matches!(i,
        ed_render::Item::Rect { color, .. } if *color == ed_render::Color(0xE4E4E4FF))));
    // The cursor goes over it, never into it.
    let after = e.doc().body()[1];
    e.select_range(Pos::new(after, 5), Pos::new(after, 5));
    e.move_cursor(Motion::Right, false);
    assert_eq!(caret(&e), Pos::new(last, 0));
    // Typing beside it leaves it alone.
    e.type_text("x");
    assert!(e.doc().block(opaque).is_some());
    // Backspace at the start of the next paragraph removes it whole.
    e.move_cursor(Motion::LineStart, false);
    e.backspace();
    assert!(e.doc().block(opaque).is_none());
    assert_eq!(e.block_kinds(), ["paragraph", "paragraph", "paragraph"]);
    undo_all(&mut e);
    assert_eq!(*e.doc(), original);
    // A selection across it removes it too.
    e.select_range(Pos::new(after, 2), Pos::new(last, 1));
    e.delete_selection("Cut");
    assert!(e.doc().block(opaque).is_none());
    assert_eq!(texts(&e).last().unwrap(), "afnd");
    e.undo();
    assert_eq!(*e.doc(), original);
}

#[test]
fn page_size_and_margins_come_from_the_document() {
    let mut doc = doc_with(&["text"]);
    // US Letter, landscape, half-inch margins.
    let mut page = ed_model::doc::PageSetup::a4();
    page.width = 15840;
    page.height = 12240;
    page.landscape = true;
    page.left = 720;
    page.right = 720;
    page.top = 720;
    page.bottom = 720;
    doc.apply(&DocOp::SetPage(page)).unwrap();
    let mut e = DocEditor::new(FakeShaper, doc);
    e.set_viewport(900.0);
    let list = e.display_list();
    assert_eq!(e.page_width(), 1056.0);
    assert!((e.core.sheet(0).column - 960.0).abs() < 0.01);
    let first = para(&e, 0);
    let (x, y) = e.core.origin(first);
    assert_eq!(x, 48.0);
    assert_eq!(y, (core::PAGE_GAP + 48.0) as f64);
    // The page is drawn 816 px tall, at the gap's depth.
    assert!(list.items.iter().any(|i| matches!(i,
        ed_render::Item::Rect { rect, color }
            if *color == ed_render::Color(0xFFFFFFFF) && rect.w == 1056.0 && rect.h == 816.0)));
    // Changing the page through an operation lays out again, and undoes.
    let mut a4 = ed_model::doc::PageSetup::a4();
    a4.left = 2880;
    e.apply_ops("Page", vec![DocOp::SetPage(a4)]).unwrap();
    e.display_list();
    assert!((e.page_width() - 11906.0 / 15.0).abs() < 0.01);
    assert!((e.core.sheet(0).column - (11906.0 - 2880.0 - 1440.0) / 15.0).abs() < 0.01);
    e.undo();
    e.display_list();
    assert_eq!(e.page_width(), 1056.0);
}

#[test]
fn table_cells_are_laid_out_side_by_side_and_edited() {
    let mut doc = doc_with(&["before"]);
    let cells: Vec<_> = (0..4).map(|_| doc.new_cell_id()).collect();
    let row = |a, b| ed_model::doc::Row {
        cells: vec![ed_model::doc::Cell::new(a), ed_model::doc::Cell::new(b)],
        origin: None,
    };
    let table = ed_model::doc::Table {
        grid: vec![1440, 2880],
        rows: vec![row(cells[0], cells[1]), row(cells[2], cells[3])],
        origin: None,
    };
    let t = doc.append(Container::Body, Block::Table(table)).unwrap();
    for (c, text) in cells
        .iter()
        .zip(["a", "b", "c", "long text that wraps inside its cell"])
    {
        doc.append(
            Container::Cell(*c),
            Block::Paragraph(Paragraph::new(text, ParaFormat::default())),
        )
        .unwrap();
    }
    let mut e = DocEditor::new(FakeShaper, doc);
    e.set_viewport(800.0);
    e.display_list();
    let tbl = e.doc().table(t).unwrap().clone();
    let pa = tbl.rows[0].cells[0].blocks[0];
    let pb = tbl.rows[0].cells[1].blocks[0];
    let pd = tbl.rows[1].cells[1].blocks[0];
    let (xa, ya) = e.core.origin(pa);
    let (xb, yb) = e.core.origin(pb);
    // One inch columns: b starts 96 px right of a, on the same row.
    assert!((xb - xa - 96.0).abs() < 0.01);
    assert_eq!(ya, yb);
    // The second column is 192 px less padding: the long text wraps.
    let lines = e.core.layout(pd).unwrap().lines.len();
    assert!(lines >= 2, "{lines}");
    // Clicking in a cell puts the caret there, and typing edits it.
    let view = e.core.view_top();
    e.click(
        Point {
            x: xb + 1.0,
            y: (yb - view) as f32 + 4.0,
        },
        false,
    );
    assert_eq!(caret(&e).block, pb);
    e.type_text("Z");
    assert_eq!(e.doc().paragraph(pb).unwrap().text.text, "Zb");
    // Enter in a cell makes a paragraph in that cell.
    e.newline();
    assert_eq!(e.doc().table(t).unwrap().rows[0].cells[1].blocks.len(), 2);
    undo_all(&mut e);
    assert_eq!(e.doc().paragraph(pb).unwrap().text.text, "b");
}

// ---- Suggestions ----

#[test]
fn accepted_suggestions_are_one_undo_step_and_conflicts_change_nothing() {
    use ed_model::doc_ops::DocTarget;
    use ed_model::suggest::{Proposed, Suggestions};

    let mut e = editor(&["Hello world", "नमस्ते", "end"]);
    let (a, b) = (para(&e, 0), para(&e, 1));
    let new = BlockId(5_000_000);
    let mut list = Suggestions::new();
    let mut copy = e.doc().clone();
    let id = list
        .propose(
            &mut copy,
            "Change",
            "AI",
            vec![
                DocOp::DeleteText {
                    at: Pos::new(a, 0),
                    len: 5,
                },
                DocOp::insert_text(Pos::new(a, 0), "Goodbye", CharFormat::default()),
                DocOp::insert_paragraph(
                    Container::Body,
                    Some(a),
                    new,
                    Paragraph::new("नयाँ", ParaFormat::default()),
                ),
                DocOp::DeleteBlocks { first: b, count: 1 },
            ],
        )
        .unwrap();
    let ops: Vec<&Proposed<Doc>> = list.get(id).unwrap().ops().iter().collect();

    // The caret is in the paragraph that goes away.
    e.select_range(Pos::new(b, 3), Pos::new(b, 3));
    let changes = e.changes();
    e.accept_proposed("Change", &ops).unwrap();
    assert_eq!(texts(&e), ["Goodbye world", "नयाँ", "end"]);
    assert!(e.changes() > changes);
    assert!(e.doc().paragraph(caret(&e).block).is_some());
    e.display_list();
    assert!(e.undo());
    assert_eq!(texts(&e), ["Hello world", "नमस्ते", "end"]);
    assert_eq!(caret(&e), Pos::new(b, 3));
    assert!(!e.can_undo());
    assert!(e.redo());
    assert_eq!(texts(&e), ["Goodbye world", "नयाँ", "end"]);
    e.undo();

    // An edit since then is not overwritten.
    e.select_range(Pos::new(b, 0), Pos::new(b, 0));
    e.type_text("ए ");
    let before = e.doc().clone();
    match e.accept_proposed("Change", &ops) {
        Err(AcceptError::Conflict(DocTarget::Block(at))) => assert_eq!(at, b),
        other => panic!("{other:?}"),
    }
    assert_eq!(e.doc(), &before);
    e.undo();
    assert_eq!(texts(&e), ["Hello world", "नमस्ते", "end"]);
}

/// Measured in Word with one line 14.4 pt tall: see the numbers.
#[test]
fn spacing_between_and_inside_paragraphs_is_as_in_word() {
    let mut e = editor(&["a", "b", "c", "d"]);
    let ids: Vec<BlockId> = e.doc().body().to_vec();
    let set = |block, props| DocOp::FormatParagraph { block, props };
    let plain = |id: &BlockId| {
        let props = vec![
            ParaProp::SpaceBefore(Some(0)),
            ParaProp::SpaceAfter(Some(0)),
            ParaProp::LineSpacing(Some(LineSpacing::Auto(240))),
        ];
        set(*id, props)
    };
    e.apply_ops("", ids.iter().map(plain).collect()).unwrap();
    let tops = |e: &mut DocEditor<FakeShaper>| -> Vec<f32> {
        e.display_list();
        let top = |id: &BlockId| {
            let i = e.core.item_of(*id).unwrap();
            let y = e.core.item_top(i) - e.core.item_top(0);
            y as f32 + e.core.layouts[id].lines[0].top
        };
        ids.iter().map(top).collect()
    };
    let near = |a: f32, b: f32| assert!((a - b).abs() < 0.01, "{a} {b}");
    let line = tops(&mut e)[1];
    // 10 pt after and 24 pt before are 24 pt, 32 px.
    e.apply_ops(
        "",
        vec![
            set(ids[1], vec![ParaProp::SpaceAfter(Some(200))]),
            set(ids[2], vec![ParaProp::SpaceBefore(Some(480))]),
        ],
    )
    .unwrap();
    near(tops(&mut e)[2], 2.0 * line + 32.0);
    // The larger one may be the one after.
    e.apply_ops("", vec![set(ids[1], vec![ParaProp::SpaceAfter(Some(960))])])
        .unwrap();
    near(tops(&mut e)[2], 2.0 * line + 64.0);
    // Double spacing leaves the text where it is, with room below it.
    let base = |e: &DocEditor<FakeShaper>| e.core.layouts[&ids[0]].lines[0].baseline;
    let single = base(&e);
    let spacing = |s| vec![set(ids[0], vec![ParaProp::LineSpacing(Some(s))])];
    e.apply_ops("", spacing(LineSpacing::Auto(480))).unwrap();
    near(tops(&mut e)[1], 2.0 * line);
    near(base(&e), single);
    // At least 60 pt: the room is above. Exactly 60 pt: four fifths.
    e.apply_ops("", spacing(LineSpacing::AtLeast(1200)))
        .unwrap();
    near(tops(&mut e)[1], 80.0);
    near(base(&e), 80.0 - (line - single));
    e.apply_ops("", spacing(LineSpacing::Exact(1200))).unwrap();
    tops(&mut e);
    near(base(&e), 64.0);
}

#[test]
fn a_picture_adds_no_room_between_lines() {
    let (doc, first, _, _) = picture_doc();
    let mut e = DocEditor::new(FakeShaper, doc);
    e.set_viewport(800.0);
    e.display_list();
    let height = |e: &DocEditor<FakeShaper>| e.core.layout(first).unwrap().lines[0].height;
    e.select_range(Pos::new(first, 0), Pos::new(first, 0));
    let mut spaced = |n| {
        e.set_paragraph(vec![ParaProp::LineSpacing(Some(LineSpacing::Auto(n)))]);
        e.display_list();
        height(&e)
    };
    let (single, more) = (spaced(240), spaced(360));
    // In Word a picture of 30 pt beside text of 13.45 pt makes a line of
    // 32.95 pt, and one of 39.65 pt at one and a half: half the text more.
    // The fake font is as high as its size, 11 pt.
    let text = 11.0 * 96.0 / 72.0;
    assert!((more - single - text / 2.0).abs() < 0.05, "{more} {single}");
}

#[test]
fn three_clicks_select_the_paragraph() {
    let mut e = editor(&["one two", "three four", "five"]);
    let ids: Vec<BlockId> = e.doc().body().to_vec();
    let right = Align::Right;
    e.select_range(Pos::new(ids[1], 0), Pos::new(ids[1], 0));
    e.set_paragraph(vec![ParaProp::Align(Some(right))]);
    let y = |e: &mut DocEditor<FakeShaper>, i: usize| {
        e.select_range(Pos::new(ids[i], 1), Pos::new(ids[i], 1));
        let r = e.caret_box();
        Point {
            x: r.x,
            y: r.y + r.h / 2.0,
        }
    };
    let at = y(&mut e, 0);
    e.select_paragraph_at(at);
    let sel = e.selection();
    assert_eq!(
        (sel.anchor, sel.head),
        (Pos::new(ids[0], 0), Pos::new(ids[1], 0))
    );
    assert_eq!(e.selected_text(), "one two\n");
    // What is typed takes the place of the text, not of the paragraph.
    e.type_text("X");
    assert_eq!(texts(&e), ["X", "three four", "five"]);
    assert_eq!(caret(&e), Pos::new(ids[0], 1));
    // Deleted it goes whole, and the next one keeps its look.
    let at = y(&mut e, 0);
    e.select_paragraph_at(at);
    e.delete_selection("Cut");
    assert_eq!(texts(&e), ["three four", "five"]);
    assert_eq!(e.doc().paragraph(ids[1]).unwrap().format.align, Some(right));
    e.undo();
    assert_eq!(texts(&e), ["X", "three four", "five"]);
    // The last one has no mark to take.
    let at = y(&mut e, 2);
    e.select_paragraph_at(at);
    assert_eq!(e.selected_text(), "five");
}
