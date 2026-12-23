//! Lists: beginning, levels, menus, restarting and where labels stand.

use ed_model::doc::{Align, Doc, LabelEnd, Level, NumFormat, ParaProp, Pos};
use ed_model::doc_ops::DocOp;
use ed_text::{FakeShaper, TextShaper};

use super::*;

type Ed = DocEditor<FakeShaper>;

fn empty() -> Ed {
    let mut e = DocEditor::new(FakeShaper, Doc::new());
    e.set_viewport(1000.0);
    e
}

fn type_all(e: &mut Ed, text: &str) {
    for c in text.chars() {
        match c {
            '\n' => e.newline(),
            '\t' => e.tab(false),
            c => e.type_text(&c.to_string()),
        }
    }
}

/// Every paragraph with its label before it.
fn show(e: &Ed) -> Vec<String> {
    let labels = e.doc().list_labels();
    let one = |id: &ed_model::doc::BlockId| {
        let text = &e.doc().paragraph(*id).unwrap().text.text;
        match labels.get(id) {
            Some(l) => format!("{l} {text}"),
            None => text.clone(),
        }
    };
    e.doc().body().iter().map(one).collect()
}

fn go(e: &mut Ed, i: usize) {
    let at = Pos::new(e.doc().body()[i], 0);
    e.select_range(at, at);
}

#[test]
fn typed_markers_begin_lists() {
    for (typed, label) in [
        ("1. ", "1."),
        ("1) ", "1)"),
        ("- ", "–"),
        ("* ", "•"),
        ("a) ", "a)"),
        ("A. ", "A."),
        ("i. ", "i."),
        ("I. ", "I."),
        ("१. ", "१."),
        ("१) ", "१)"),
        ("क) ", "क)"),
    ] {
        let mut e = empty();
        type_all(&mut e, typed);
        type_all(&mut e, "text");
        assert_eq!(show(&e), [format!("{label} text")], "{typed}");
    }
    for typed in ["2024. ", "x- ", "1 ", "and 1. "] {
        let mut e = empty();
        type_all(&mut e, typed);
        assert_eq!(show(&e), [typed]);
    }
}

#[test]
fn undo_after_an_automatic_list_brings_back_what_was_typed() {
    let mut e = empty();
    type_all(&mut e, "1. ");
    assert!(e.list_state().numbered);
    e.undo();
    assert_eq!(show(&e), ["1. "]);
    // Going on does not begin it again.
    type_all(&mut e, "May");
    assert_eq!(show(&e), ["1. May"]);
    assert!(!e.list_state().on);
}

#[test]
fn levels_go_deeper_with_tab_and_back_with_enter() {
    let mut e = empty();
    type_all(&mut e, "1. one\n\tinner\n\tdeep\n");
    assert_eq!(show(&e), ["1. one", "a) inner", "i. deep", "ii. "]);
    e.newline();
    assert_eq!(e.list_state().level, 1);
    assert_eq!(show(&e).last().unwrap(), "b) ");
    e.newline();
    assert_eq!(show(&e).last().unwrap(), "2. ");
    e.newline();
    assert_eq!(show(&e), ["1. one", "a) inner", "i. deep", ""]);
    go(&mut e, 1);
    e.tab(true);
    assert_eq!(show(&e)[1], "2. inner");
    e.set_level(2);
    assert_eq!(show(&e)[1], "i. inner");
}

#[test]
fn a_choice_changes_the_whole_list_at_the_caret() {
    let mut e = empty();
    type_all(&mut e, "1. one\ntwo\n\tinner");
    go(&mut e, 0);
    e.set_list(ListChoice::Number(Counting::DevanagariDigits, "."));
    assert_eq!(show(&e), ["१. one", "२. two", "a) inner"]);
    e.set_list(ListChoice::Bullet("✓"));
    assert_eq!(show(&e), ["✓ one", "✓ two", "a) inner"]);
    e.set_list(ListChoice::Levels(MULTILEVELS[1]));
    assert_eq!(show(&e), ["1. one", "2. two", "2.1. inner"]);
    // One step each.
    e.undo();
    assert_eq!(show(&e), ["✓ one", "✓ two", "a) inner"]);
    // With a selection only what is selected.
    let b = e.doc().body().to_vec();
    e.select_range(Pos::new(b[1], 0), Pos::new(b[1], 3));
    e.set_list(ListChoice::Number(Counting::Capitals, "."));
    assert_eq!(show(&e), ["✓ one", "A. two", "a) inner"]);
    e.remove_list();
    assert_eq!(show(&e)[1], "two");
}

#[test]
fn a_new_list_counts_from_one_and_can_go_on() {
    let mut e = empty();
    type_all(&mut e, "1. one\ntwo\n\nbetween\n1. three\nfour");
    let first = ["1. one", "2. two", "between", "1. three", "2. four"];
    assert_eq!(show(&e), first);
    go(&mut e, 3);
    assert!(e.continue_list());
    let on = ["1. one", "2. two", "between", "3. three", "4. four"];
    assert_eq!(show(&e), on);
    assert!(!e.continue_list());
    go(&mut e, 4);
    assert!(e.restart_list(7));
    assert_eq!(show(&e)[3..], ["3. three", "7. four"]);
    e.undo();
    e.undo();
    assert_eq!(show(&e), first);
    // Right after a list that looks the same it is that list.
    let mut e = empty();
    type_all(&mut e, "1. one\n\nplain");
    e.toggle_numbers();
    assert_eq!(show(&e), ["1. one", "2. plain"]);
}

#[test]
fn headings_get_numbers_and_tab_changes_the_heading() {
    let mut e = empty();
    type_all(&mut e, "Top\nPart\nText");
    go(&mut e, 0);
    e.apply_style(StyleChoice::Heading1);
    go(&mut e, 1);
    e.apply_style(StyleChoice::Heading2);
    e.number_headings(false);
    assert!(e.headings_numbered());
    assert_eq!(show(&e), ["1 Top", "1.1 Part", "Text"]);
    e.tab(true);
    assert_eq!(show(&e), ["1 Top", "2 Part", "Text"]);
    let level = |e: &Ed, i: usize| {
        let p = e.doc().paragraph(e.doc().body()[i]).unwrap();
        e.doc().outline_level(&p.format)
    };
    assert_eq!(level(&e, 1), Some(1));
    e.undo();
    e.number_headings(false);
    assert!(!e.headings_numbered());
    assert_eq!(show(&e), ["Top", "Part", "Text"]);
    e.number_headings(true);
    assert_eq!(show(&e), ["१ Top", "१.१ Part", "Text"]);
}

/// Where the label and the text start, from the left margin.
fn places(align: Align, end: LabelEnd, left: i32, first: i32) -> (f32, f32, f32) {
    let mut e = DocEditor::new(TextShaper::bundled().unwrap(), Doc::new());
    e.set_viewport(1100.0);
    e.type_text("Text");
    let mut level = Level::new(NumFormat::Decimal, "(%1)");
    level.align = align;
    level.end = end;
    level.para.indent_left = Some(left);
    level.para.indent_first = Some(first);
    let (num, mut ops) = e.doc().add_list(vec![level]);
    let block = e.doc().body()[0];
    ops.push(DocOp::FormatParagraph {
        block,
        props: vec![ParaProp::List(Some(num))],
    });
    e.apply_ops("", ops).unwrap();
    let at = Pos::new(block, 0);
    e.select_range(at, at);
    let text = e.caret_box().x - 96.0;
    let l = &e.core.layouts[&block];
    let width = l.label.as_ref().unwrap().shaped.width;
    (l.label_x(), width, text)
}

#[test]
fn labels_stand_as_their_level_says() {
    let near = |a: f32, b: f32| assert!((a - b).abs() < 0.1, "{a} {b}");
    // 720 twips are 48 px.
    let (x, _, text) = places(Align::Left, LabelEnd::Tab, 720, -360);
    near(x, 24.0);
    near(text, 48.0);
    let (x, w, text) = places(Align::Right, LabelEnd::Tab, 1440, -720);
    near(x + w, 48.0);
    near(text, 96.0);
    let (x, w, _) = places(Align::Center, LabelEnd::Tab, 1440, -720);
    near(x + w / 2.0, 48.0);
    let (x, w, text) = places(Align::Left, LabelEnd::Nothing, 1440, -720);
    near(text, x + w);
    let (x, w, text) = places(Align::Left, LabelEnd::Space, 1440, -720);
    assert!(text > x + w + 2.0 && text < x + w + 6.0);
    // No room before the indent: the next stop after the label.
    let (_, _, text) = places(Align::Left, LabelEnd::Tab, 0, 0);
    near(text, 48.0);
}

#[test]
fn a_high_bullet_makes_its_line_higher_above_the_text_only() {
    let mut e = empty();
    type_all(&mut e, "text");
    let heights = |e: &Ed| {
        let line = &e.core.layouts.get(&e.doc().body()[0]).unwrap().lines[0];
        (line.height, line.baseline)
    };
    e.set_list(ListChoice::Bullet("•"));
    e.lay_out_all();
    let (height, baseline) = heights(&e);
    let f = e.doc().paragraph(e.doc().body()[0]).unwrap().format.clone();
    let mut level = e.doc().list_level(f.list.unwrap(), 0).unwrap().clone();
    level.chars.size = Some(80);
    let ops = e.doc().set_list_level(f.list.unwrap(), 0, level).unwrap();
    e.apply_list("Level", ops);
    e.lay_out_all();
    // 40 points are 53.3 px, 0.8 of them above the line.
    let (higher, lower) = heights(&e);
    assert!((lower - 53.333 * 0.8).abs() < 0.1, "{lower}");
    assert!((higher - height - (lower - baseline)).abs() < 0.1);
}

#[test]
fn promoting_goes_through_the_heading_styles() {
    let mut e = empty();
    type_all(&mut e, "Top\nText");
    go(&mut e, 0);
    e.apply_style(StyleChoice::Heading1);
    let level = |e: &Ed| {
        let p = e.doc().paragraph(e.doc().body()[0]).unwrap();
        e.doc().outline_level(&p.format)
    };
    for n in 2..=4 {
        e.promote(false);
        assert_eq!(level(&e), Some(n));
    }
    e.promote(true);
    assert_eq!(level(&e), Some(3));
    // The first is the highest.
    (0..5).for_each(|_| e.promote(true));
    assert_eq!(level(&e), Some(1));
    // Other text gets an indent.
    go(&mut e, 1);
    e.promote(false);
    let p = e.doc().paragraph(e.doc().body()[1]).unwrap();
    assert_eq!(p.format.indent_left, Some(720));
}
