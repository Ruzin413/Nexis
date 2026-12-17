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
            let ids: Vec<_> = e.presentation().slide(s).unwrap().shapes.iter().map(|x| x.id).collect();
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
    assert_eq!(e.presentation().text(loc).unwrap().to_plain(), "Bullets now\nनमस्त");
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
        .insert_shape(crate::NewShape::Ellipse, ed_render::Rect::new(100.0, 100.0, 96.0, 48.0))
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
    assert_eq!(back.shape_transform(bs, last).map(|t| t.width), Some(9525 * 192));
    // Undo of everything gives the file as opened.
    while e.undo() {}
    assert_eq!(titles(e.presentation()), titles(&file_pres()));
}

fn file_pres() -> Presentation {
    file()
}
