//! Styles: applying as Word does, making, changing, naming and deleting,
//! and trying a theme.

use ed_model::doc::{Align, COLOR_SETS, CharProp, ParaProp, Pos};
use ed_text::{FakeShaper, TextShaper};

use super::*;

type Ed = DocEditor<FakeShaper>;

fn with(text: &str) -> Ed {
    let mut e = DocEditor::new(FakeShaper, ed_docx::blank());
    e.set_viewport(1000.0);
    e.insert_text(text, "");
    let at = Pos::new(e.doc().body()[0], 0);
    e.select_range(at, at);
    e
}

fn select(e: &mut Ed, a: usize, b: usize) {
    let block = e.doc().body()[0];
    e.select_range(Pos::new(block, a), Pos::new(block, b));
}

fn look(e: &Ed, name: &str) -> Option<StyleLook> {
    e.styles().into_iter().find(|s| s.name == name)
}

/// Which of the letters of the first paragraph are bold themselves.
fn bold(e: &Ed) -> String {
    let p = e.doc().paragraph(e.doc().body()[0]).unwrap();
    let one = |s: &ed_model::doc::Span| {
        let c = if s.format.bold == Some(true) {
            "1"
        } else {
            "0"
        };
        c.repeat(s.len)
    };
    p.text.spans.iter().map(one).collect()
}

/// Checked with Word: what most of the paragraph has goes, the rest stays.
#[test]
fn a_style_replaces_the_formatting_of_the_paragraph_as_in_word() {
    for (n, after) in [(4, "1111000000"), (6, "0000000000"), (10, "0000000000")] {
        let mut e = with("abcdefghij");
        select(&mut e, 0, n);
        e.toggle_bold();
        e.format_paras(
            "",
            vec![
                ParaProp::Align(Some(Align::Center)),
                ParaProp::IndentLeft(Some(720)),
            ],
        );
        select(&mut e, 2, 2);
        assert!(e.use_style("Heading2"));
        assert_eq!(bold(&e), after);
        let p = e.doc().paragraph(e.doc().body()[0]).unwrap();
        assert_eq!(p.format.style.as_deref(), Some("Heading2"));
        assert_eq!((&p.format.align, p.format.indent_left), (&None, None));
        e.undo();
        assert_eq!(bold(&e), format!("{:0<10}", "1".repeat(n)));
    }
}

#[test]
fn a_character_style_goes_on_the_word_at_the_caret() {
    let mut e = with("one two three");
    select(&mut e, 5, 5);
    assert!(e.use_style("Strong"));
    assert_eq!(e.selection().head.offset, 5);
    let p = e.doc().paragraph(e.doc().body()[0]).unwrap();
    let spans: Vec<(usize, Option<&str>)> = p
        .text
        .spans
        .iter()
        .map(|s| (s.len, s.format.style.as_deref()))
        .collect();
    assert_eq!(spans, [(4, None), (3, Some("Strong")), (6, None)]);
    assert!(!e.use_style("No such style"));
}

#[test]
fn styles_are_made_changed_named_and_deleted() {
    let mut e = with("Some text");
    select(&mut e, 0, 9);
    e.format_chars("", &[CharProp::Size(Some(40)), CharProp::Bold(Some(true))]);
    let rev = e.styles_version();
    assert!(e.create_style("मेरो शैली"));
    assert!(e.styles_version() > rev);
    let made = look(&e, "मेरो शैली").unwrap();
    assert_eq!((made.size, made.bold), (20.0, true));
    assert!(made.own && made.can_delete && made.in_gallery);
    // Names are taken once, and a comma would make two of one.
    assert!(!e.create_style("मेरो शैली"));
    assert!(!e.create_style("a, b"));
    // The formatting went into the style.
    assert_eq!(bold(&e), "000000000");

    e.format_chars("", &[CharProp::Italic(Some(true))]);
    assert!(e.update_style());
    assert!(look(&e, "मेरो शैली").unwrap().italic);

    assert!(e.rename_style(&made.id, "Mine"));
    assert!(look(&e, "Mine").is_some());
    assert!(e.delete_style(&made.id));
    assert!(look(&e, "Mine").is_none());
    let p = e.doc().paragraph(e.doc().body()[0]).unwrap();
    assert_eq!(p.format.style, None);
    e.undo();
    let p = e.doc().paragraph(e.doc().body()[0]).unwrap();
    assert_eq!(p.format.style.as_deref(), Some(made.id.as_str()));
}

#[test]
fn the_default_style_takes_no_list_from_a_paragraph() {
    let mut e = with("one\ntwo");
    select(&mut e, 0, 3);
    e.set_size(20.0);
    e.set_list(super::lists::ListChoice::Number(
        super::lists::Counting::Digits,
        ".",
    ));
    assert!(e.update_style());
    let formats = |e: &Ed| -> Vec<bool> {
        let doc = e.doc();
        let all = doc.body().iter();
        all.map(|b| doc.paragraph(*b).unwrap().format.list.is_some())
            .collect()
    };
    assert_eq!(formats(&e), [true, false]);
    let default = e
        .doc()
        .default_style(ed_model::doc::StyleKind::Paragraph)
        .unwrap();
    assert_eq!((default.para.list, default.chars.size), (None, Some(40)));
}

#[test]
fn a_style_stays_in_the_gallery_when_it_is_used() {
    let mut e = with("Some text");
    assert!(e.use_style("Heading2"));
    let used = &e.doc().styles["Heading2"];
    assert!(used.in_gallery);
    assert!(look(&e, "Heading 2").unwrap().in_gallery);
}

#[test]
fn the_gallery_begins_as_in_word() {
    let e = with("");
    let names: Vec<String> = e
        .styles()
        .into_iter()
        .filter(|s| s.in_gallery)
        .map(|s| s.name)
        .collect();
    let first = [
        "Normal",
        "No Spacing",
        "Heading 1",
        "Heading 2",
        "Heading 3",
    ];
    assert_eq!(names[..5], first);
    let h = look(&e, "Heading 1").unwrap();
    assert_eq!((h.size, h.own), (16.0, false));
}

#[test]
fn a_theme_is_tried_without_touching_the_document() {
    let mut e = DocEditor::new(TextShaper::bundled().unwrap(), ed_docx::blank());
    e.set_viewport(1000.0);
    e.type_text("A heading in a colour of the theme");
    assert!(e.use_style("Heading1"));
    let own = e.display_list();
    let before = e.doc().clone();
    let (name, colors) = COLOR_SETS[4];
    let theme = e.theme().with_colors(name, colors);
    e.try_theme(Some(theme.clone()));
    assert_ne!(e.display_list(), own);
    assert_eq!(*e.doc(), before);
    e.try_theme(None);
    assert_eq!(e.display_list(), own);
    assert_eq!(*e.doc(), before);
    e.try_theme(Some(theme.clone()));
    e.set_theme(theme.clone());
    assert_eq!(*e.theme(), theme);
    assert_ne!(e.display_list(), own);
    e.undo();
    assert_eq!(e.display_list(), own);
}

#[test]
fn going_through_the_paragraphs_of_a_style() {
    let mut e = with("a");
    e.use_style("Heading1");
    e.move_cursor(Motion::DocEnd, false);
    e.newline();
    e.type_text("b");
    e.newline();
    e.type_text("c");
    e.use_style("Heading1");
    let body = e.doc().body().to_vec();
    assert!(e.next_with_style("Heading1"));
    assert_eq!(e.selection().head.block, body[0]);
    assert!(e.next_with_style("Heading1"));
    assert_eq!(e.selection().head.block, body[2]);
    assert!(!e.next_with_style("Title"));
}
