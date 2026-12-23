//! The editor's commands, and undo of everything.

use ed_model::slides::Presentation;
use ed_text::FakeShaper;
use proptest::prelude::*;

use crate::SlideEditor;

fn file() -> Presentation {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../pptx/tests/data/powerpoint.pptx"
    ))
    .unwrap();
    ed_pptx::open(&bytes).unwrap().0
}

fn titles(p: &Presentation) -> Vec<String> {
    p.slide_ids()
        .iter()
        .map(|s| p.slide(*s).unwrap().title().unwrap_or_default())
        .collect()
}

#[test]
fn slide_commands_show_the_slide_they_made() {
    let mut e = SlideEditor::new(FakeShaper, file());
    assert_eq!(e.status(), "Slide 1 of 4");
    let layout = e.layouts()[1].0;
    e.add_slide(layout).unwrap();
    assert_eq!(e.current(), 1);
    assert_eq!(e.status(), "Slide 2 of 5");
    e.go_to(2);
    e.duplicate_slide().unwrap();
    assert_eq!(e.current(), 3);
    assert_eq!(titles(e.presentation())[3], "Bullets");
    e.delete_slide().unwrap();
    assert_eq!(e.current(), 3);
    assert_eq!(e.slide_count(), 5);
    e.go_to(4);
    e.move_slide(0).unwrap();
    assert_eq!(e.current(), 0);
    assert_eq!(titles(e.presentation())[0], "End");
    e.toggle_hidden().unwrap();
    assert!(e.is_hidden(0));
    // Undo goes back through each, showing the slide it was made on.
    e.undo();
    assert!(!e.is_hidden(0));
    e.undo();
    assert_eq!(e.current(), 4);
    assert_eq!(titles(e.presentation())[4], "End");
    e.redo();
    assert_eq!(e.current(), 0);
}

#[test]
fn the_text_for_the_ai_lists_slides_in_order() {
    let e = SlideEditor::new(FakeShaper, file());
    let text = e.text();
    assert!(
        text.starts_with("Slide 1\nTitle: PowerPoint file शीर्षक\nsubtitle नेपाली\n"),
        "{text}"
    );
    assert!(text.contains("Slide 2\nTitle: Bullets\nfirst point\nsecond क्ष\nthird\n"));
    assert!(text.contains("Notes: speaker notes"));
    // The table, row by row: a1 and b2 sit on the diagonal.
    assert!(text.contains("a1 | \n | b2 क्ष\n"), "{text}");
}

#[derive(Clone, Debug)]
enum Cmd {
    Go(usize),
    Add(usize),
    Duplicate,
    Delete,
    Move(usize),
    Hide,
    Undo,
    Redo,
    Edit(usize, usize),
    Type(String),
    Backspace,
    Newline,
    Bold,
    Level,
    Insert,
    MoveShapes,
}

fn cmd() -> impl Strategy<Value = Cmd> {
    prop_oneof![
        (0usize..8).prop_map(Cmd::Go),
        (0usize..12).prop_map(Cmd::Add),
        Just(Cmd::Duplicate),
        Just(Cmd::Delete),
        (0usize..8).prop_map(Cmd::Move),
        Just(Cmd::Hide),
        Just(Cmd::Undo),
        Just(Cmd::Redo),
        (0usize..4, 0usize..30).prop_map(|(s, o)| Cmd::Edit(s, o)),
        "[a-z नमस्ते\n]{0,6}".prop_map(Cmd::Type),
        Just(Cmd::Backspace),
        Just(Cmd::Newline),
        Just(Cmd::Bold),
        Just(Cmd::Level),
        Just(Cmd::Insert),
        Just(Cmd::MoveShapes),
    ]
}

fn run(e: &mut SlideEditor<FakeShaper>, c: &Cmd) {
    match c {
        Cmd::Go(i) => e.go_to(*i),
        Cmd::Add(i) => {
            let layouts = e.layouts();
            let _ = e.add_slide(layouts[i % layouts.len()].0);
        }
        Cmd::Duplicate => {
            let _ = e.duplicate_slide();
        }
        Cmd::Delete => {
            let _ = e.delete_slide();
        }
        Cmd::Move(i) => {
            let _ = e.move_slide(*i);
        }
        Cmd::Hide => {
            let _ = e.toggle_hidden();
        }
        Cmd::Undo => {
            e.undo();
        }
        Cmd::Redo => {
            e.redo();
        }
        Cmd::Edit(shape, offset) => {
            let Some(s) = e.current_slide() else { return };
            let ids: Vec<_> = e
                .presentation()
                .slide(s)
                .unwrap()
                .shapes
                .iter()
                .map(|x| x.id)
                .collect();
            if let Some(id) = ids.get(*shape) {
                let loc = ed_model::slides::TextLoc::shape(s, *id);
                if e.presentation().text(loc).is_some() {
                    e.edit_text_at(loc.at(0, *offset));
                } else {
                    e.select_shapes(vec![*id]);
                }
            }
        }
        Cmd::Type(t) => {
            let _ = e.type_text(t);
        }
        Cmd::Backspace => {
            let _ = e.backspace();
        }
        Cmd::Newline => {
            let _ = e.newline();
        }
        Cmd::Bold => {
            let _ = e.toggle_bold();
        }
        Cmd::Level => {
            let _ = e.tab(false);
        }
        Cmd::Insert => {
            let _ = e.insert_shape(
                crate::NewShape::Rect,
                ed_render::Rect::new(10.0, 20.0, 50.0, 40.0),
            );
        }
        Cmd::MoveShapes => {
            let _ = e.move_shapes(9525, -9525, true);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn undoing_everything_restores_the_file(cmds in prop::collection::vec(cmd(), 1..30)) {
        let original = file();
        let mut e = SlideEditor::new(FakeShaper, original.clone());
        for c in &cmds {
            run(&mut e, c);
            // The view points at a slide that exists, unless none does.
            match e.current_slide() {
                Some(cur) => prop_assert!(e.presentation().slide(cur).is_some()),
                None => prop_assert_eq!(e.slide_count(), 0),
            }
        }
        while e.undo() {}
        prop_assert_eq!(e.presentation(), &original);
        prop_assert!(!e.is_modified());
    }
}

#[test]
fn typing_formatting_and_shapes_save_and_read_back() {
    use ed_editor::Motion;
    use ed_model::slides::TextLoc;
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../pptx/tests/data/powerpoint.pptx"
    ))
    .unwrap();
    let (pres, file) = ed_pptx::open(&bytes).unwrap();
    let mut e = SlideEditor::new(FakeShaper, pres);
    e.go_to(1);
    let s = e.current_slide().unwrap();
    let title = e.presentation().slide(s).unwrap().shapes[0].id;
    let loc = TextLoc::shape(s, title);
    // "Bullets": caret at the end, type, new paragraph, Devanagari.
    e.edit_text_at(loc.at(0, 7));
    e.type_text(" now").unwrap();
    e.newline().unwrap();
    e.type_text("नमस्ते").unwrap();
    // Backspace takes back the last sign typed: ते -> त.
    e.backspace().unwrap();
    assert_eq!(
        e.presentation().text(loc).unwrap().to_plain(),
        "Bullets now\nनमस्त"
    );
    // Select "Bullets" and make it bold and 40 pt.
    e.move_caret(Motion::DocStart, false);
    e.move_caret(Motion::WordRight, true);
    assert_eq!(e.selected_text(), "Bullets ");
    e.toggle_bold().unwrap();
    e.set_size(40.0).unwrap();
    let st = e.text_state();
    assert!(st.bold);
    assert_eq!(st.size, Some(40.0));
    // A selection over two paragraphs deletes and joins them.
    e.move_caret(Motion::DocStart, false);
    e.move_caret(Motion::Right, false);
    e.move_caret(Motion::DocEnd, true);
    e.type_text("x").unwrap();
    assert_eq!(e.presentation().text(loc).unwrap().to_plain(), "Bx");
    // A new ellipse, moved and resized.
    let id = e
        .insert_shape(
            crate::NewShape::Ellipse,
            ed_render::Rect::new(100.0, 100.0, 96.0, 48.0),
        )
        .unwrap();
    e.move_shapes(9525 * 10, 0, false).unwrap();
    let t = e.transform_of(id).unwrap();
    let t2 = crate::shapes::resize(t, crate::Handle::SE, 96.0, 48.0, false);
    e.set_transform(id, t2, "Resize").unwrap();
    assert_eq!(e.transform_of(id).unwrap().width, 9525 * 192);
    let saved = file.save(e.presentation()).unwrap();
    let (back, _) = ed_pptx::open(&saved).unwrap();
    let bs = back.slide_ids()[1];
    let btitle = back.slide(bs).unwrap().shapes[0].id;
    let bloc = TextLoc::shape(bs, btitle);
    assert_eq!(back.text(bloc).unwrap().to_plain(), "Bx");
    assert!(back.char_format(bloc.at(0, 0)).unwrap().bold);
    assert_eq!(back.char_format(bloc.at(0, 0)).unwrap().size, 80);
    let last = back.slide(bs).unwrap().shapes.last().unwrap().id;
    assert_eq!(
        back.shape_transform(bs, last).map(|t| t.width),
        Some(9525 * 192)
    );
    // Undo of everything gives the file as opened.
    while e.undo() {}
    assert_eq!(titles(e.presentation()), titles(&file_pres()));
}

fn file_pres() -> Presentation {
    file()
}

/// A rectangle drawn from a file with no text body at all.
fn insert_textless_rect(e: &mut SlideEditor<FakeShaper>) -> ed_model::slides::TextLoc {
    use ed_model::slide_ops::SlideOp;
    use ed_model::slides::{Geometry, Shape, ShapeId, ShapeKind, TextLoc, Transform};
    let s = e.current_slide().unwrap();
    let id = ShapeId(9001);
    let shape = Shape::geometry(id, Transform::new(0, 0, 952_500, 476_250), Geometry::Rect);
    assert!(matches!(&shape.kind, ShapeKind::Auto(a) if a.text.is_none()));
    e.edit(
        "Insert shape",
        None,
        vec![SlideOp::InsertShape {
            slide: s,
            index: 0,
            shape: Box::new(shape),
        }],
        |_, v| v.clone(),
    )
    .unwrap();
    TextLoc::shape(s, id)
}

#[test]
fn pasting_a_nexis_clip_starts_text_in_a_shape_without_a_text_body() {
    use ed_model::slides::SlidePara;
    let mut e = SlideEditor::new(FakeShaper, file());
    let loc = insert_textless_rect(&mut e);
    e.edit_text_at(loc.at(0, 0));
    let clip = crate::TextClip {
        text: "clip".into(),
        paras: vec![SlidePara::new("clip")],
    };
    e.paste_text("clip", Some(&clip)).unwrap();
    assert_eq!(e.presentation().text(loc).unwrap().to_plain(), "clip");
}

#[test]
fn a_line_break_starts_text_in_a_shape_without_a_text_body() {
    let mut e = SlideEditor::new(FakeShaper, file());
    let loc = insert_textless_rect(&mut e);
    e.edit_text_at(loc.at(0, 0));
    e.line_break().unwrap();
    assert_eq!(e.presentation().text(loc).unwrap().to_plain(), "\n");
}

#[test]
fn collapsing_a_selection_ends_typing_merge() {
    use ed_editor::Motion;
    use ed_model::slides::TextLoc;
    let mut e = SlideEditor::new(FakeShaper, file());
    e.go_to(1);
    let s = e.current_slide().unwrap();
    let title = e.presentation().slide(s).unwrap().shapes[0].id;
    let loc = TextLoc::shape(s, title);
    e.edit_text_at(loc.at(0, 7));
    e.type_text("x").unwrap();
    e.select_all_text();
    e.move_caret(Motion::Left, false);
    e.type_text("y").unwrap();
    assert_eq!(e.presentation().text(loc).unwrap().to_plain(), "yBulletsx");
    // Undo removes only the typing after the selection was collapsed.
    e.undo();
    assert_eq!(e.presentation().text(loc).unwrap().to_plain(), "Bulletsx");
}

#[test]
fn a_paste_clears_formatting_pending_for_the_next_typing() {
    use ed_model::slides::SlidePara;
    use ed_model::slides::TextLoc;
    let mut e = SlideEditor::new(FakeShaper, file());
    e.go_to(1);
    let s = e.current_slide().unwrap();
    let title = e.presentation().slide(s).unwrap().shapes[0].id;
    let loc = TextLoc::shape(s, title);
    e.edit_text_at(loc.at(0, 0));
    e.toggle_bold().unwrap();
    assert!(e.text_state().bold);
    let clip = crate::TextClip {
        text: "x".into(),
        paras: vec![SlidePara::new("x")],
    };
    e.paste_text("x", Some(&clip)).unwrap();
    assert_eq!(e.presentation().text(loc).unwrap().to_plain(), "xBullets");
    e.type_text("y").unwrap();
    assert_eq!(e.presentation().text(loc).unwrap().to_plain(), "xyBullets");
    assert!(!e.presentation().char_format(loc.at(0, 0)).unwrap().bold);
    assert!(!e.presentation().char_format(loc.at(0, 1)).unwrap().bold);
}

#[test]
fn moving_shapes_by_nothing_is_not_an_edit() {
    let mut e = SlideEditor::new(FakeShaper, file());
    e.go_to(1);
    let s = e.current_slide().unwrap();
    let id = e.presentation().slide(s).unwrap().shapes[0].id;
    e.select_shapes(vec![id]);
    let changes = e.changes();
    let before = e.transform_of(id);
    e.move_shapes(0, 0, false).unwrap();
    assert_eq!(e.changes(), changes);
    assert_eq!(e.transform_of(id), before);
    assert!(!e.is_modified());
    assert!(!e.can_undo());
}

#[test]
fn going_to_the_current_slide_clears_selection_and_text_editing() {
    use ed_model::slides::TextLoc;
    let mut e = SlideEditor::new(FakeShaper, file());
    e.go_to(1);
    let s = e.current_slide().unwrap();
    let title = e.presentation().slide(s).unwrap().shapes[0].id;
    e.edit_text_at(TextLoc::shape(s, title).at(0, 2));
    assert!(e.editing_text().is_some());
    e.go_to(1);
    assert_eq!(e.current(), 1);
    assert!(e.editing_text().is_none());
    assert!(e.view().shapes.is_empty());
    e.select_shapes(vec![title]);
    assert_eq!(e.selected_shapes(), [title]);
    e.go_to(1);
    assert!(e.selected_shapes().is_empty());
}

#[test]
fn accepted_suggestions_are_one_undo_step_and_conflicts_change_nothing() {
    use crate::editor::AcceptError;
    use ed_model::slide_ops::{SlideOp, SlideTarget};
    use ed_model::slides::{TextBody, TextLoc};
    use ed_model::suggest::{Proposed, Suggestions};

    let mut e = SlideEditor::new(FakeShaper, file());
    let before = titles(e.presentation());
    let first = e.presentation().slide_ids()[0];
    let shape = e.presentation().slide(first).unwrap().shapes[0].id;
    let mut copy = e.presentation().clone();
    let set = SlideOp::SetText {
        loc: TextLoc::shape(first, shape),
        body: Some(Box::new(TextBody::plain("नमस्ते"))),
    };
    let mut list = Suggestions::new();
    let layout = e.layouts()[1].0;
    let add = copy.add_slide(layout, 4).unwrap();
    let id = list
        .propose(&mut copy, "Change", "AI", vec![set, add])
        .unwrap();
    let ops: Vec<&Proposed<Presentation>> = list.get(id).unwrap().ops().iter().collect();

    e.accept_proposed("Change", &ops).unwrap();
    assert_eq!(titles(e.presentation())[0], "नमस्ते");
    // The new slide is shown.
    assert_eq!(e.status(), "Slide 5 of 5");
    assert!(e.undo());
    assert_eq!(titles(e.presentation()), before);
    assert_eq!(e.status(), "Slide 1 of 4");
    assert!(!e.can_undo());

    // Another slide in between does no harm: the new one still goes after
    // the slides it was made to follow.
    e.duplicate_slide().unwrap();
    e.accept_proposed("Change", &ops).unwrap();
    assert_eq!(e.status(), "Slide 6 of 6");
    e.undo();

    // An edit since then is not overwritten, and nothing is half applied.
    let other = SlideOp::SetText {
        loc: TextLoc::shape(first, shape),
        body: Some(Box::new(TextBody::plain("Mine"))),
    };
    e.edit("Title", None, vec![other], |_, v| v.clone())
        .unwrap();
    let now = e.presentation().clone();
    match e.accept_proposed("Change", &ops) {
        Err(AcceptError::Conflict(at)) => assert_eq!(at, SlideTarget::Shape(first, shape)),
        other => panic!("{other:?}"),
    }
    assert_eq!(e.presentation(), &now);
}

#[test]
fn text_pasted_on_the_slide_is_one_step() {
    let mut e = SlideEditor::new(FakeShaper, file());
    let s = e.current_slide().unwrap();
    let count = |e: &SlideEditor<FakeShaper>| e.presentation().slide(s).unwrap().shapes.len();
    let before = count(&e);
    let place = ed_render::Rect::new(100.0, 100.0, 300.0, 40.0);
    e.paste_text_box("one\nदुई", place).unwrap();
    assert_eq!(count(&e), before + 1);
    let id = e.selected_shapes()[0];
    let loc = ed_model::slides::TextLoc::shape(s, id);
    assert_eq!(e.presentation().text(loc).unwrap().to_plain(), "one\nदुई");
    e.type_text("x").unwrap();
    e.undo();
    assert_eq!(e.presentation().text(loc).unwrap().to_plain(), "one\nदुई");
    e.undo();
    assert_eq!(count(&e), before);
    e.redo();
    assert_eq!(e.presentation().text(loc).unwrap().to_plain(), "one\nदुई");
}
