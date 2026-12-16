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
