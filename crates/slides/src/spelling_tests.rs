use ed_model::doc::RichText;
use ed_model::slides::SlidePara;
use ed_text::FakeShaper;

use super::*;

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../pptx/tests/data/");

/// A slide whose title and first text are these.
fn deck(title: &str, points: &[&str]) -> (SlideEditor<FakeShaper>, TextLoc, TextLoc) {
    let bytes = std::fs::read(format!("{DATA}powerpoint.pptx")).unwrap();
    let mut e = SlideEditor::new(FakeShaper, ed_pptx::open(&bytes).unwrap().0);
    let layout = e
        .layouts()
        .iter()
        .find(|l| l.1 == "Title and Content")
        .unwrap()
        .0;
    while e.slide_count() > 0 {
        e.delete_slide().unwrap();
    }
    e.add_slide(layout).unwrap();
    let slide = e.current_slide().unwrap();
    let shapes = &e.presentation().slide(slide).unwrap().shapes;
    let [t, b] = [shapes[0].id, shapes[1].id].map(|id| TextLoc::shape(slide, id));
    e.edit_text_at(t.at(0, 0));
    e.type_text(title).unwrap();
    e.edit_text_at(b.at(0, 0));
    e.type_text(&points.join("\n")).unwrap();
    e.end_text();
    (e, t, b)
}

fn text(e: &SlideEditor<FakeShaper>, loc: TextLoc, para: usize) -> String {
    e.para_text(loc, para).to_string()
}

fn found(loc: TextLoc, para: usize, range: Range<usize>) -> Found {
    Found { loc, para, range }
}

#[test]
fn a_word_is_corrected_and_given_back() {
    let (mut e, t, b) = deck("The teh plan", &["teh one", "", "a teh two"]);
    assert_eq!(e.proof_order(), [(t, 0), (b, 0), (b, 2)]);
    assert_eq!(e.proof_shown(), e.proof_order());
    e.correct(&found(t, 0, 4..7), "the").unwrap();
    assert_eq!(text(&e, t, 0), "The the plan");
    assert_eq!(e.text_selection(), Some((t.at(0, 7), t.at(0, 7))));
    e.undo();
    assert_eq!(text(&e, t, 0), "The teh plan");
    let all = [found(t, 0, 4..7), found(b, 0, 0..3), found(b, 2, 2..5)];
    assert_eq!(e.correct_all(&all, "each").unwrap(), 3);
    assert_eq!(text(&e, t, 0), "The each plan");
    assert_eq!(text(&e, b, 0), "each one");
    assert_eq!(text(&e, b, 2), "a each two");
    e.undo();
    assert_eq!(text(&e, b, 2), "a teh two");
    // Places that are not there change nothing.
    let before = e.changes();
    e.correct(&found(t, 0, 4..70), "the").unwrap();
    e.correct(&found(t, 9, 0..1), "the").unwrap();
    assert_eq!(e.changes(), before);
}

#[test]
fn notes_are_read_and_corrected_with_the_slides() {
    let (mut e, t, _) = deck("teh plan", &[""]);
    e.set_notes("Say teh word\n\nनमस्ते teh").unwrap();
    let n = TextLoc::shape(t.slide, NOTES);
    assert_eq!(e.proof_order(), [(t, 0), (n, 0), (n, 2)]);
    assert_eq!(e.proof_shown(), [(t, 0)]);
    assert_eq!(e.proof_text(n, 2).unwrap().text, "नमस्ते teh");
    let read = e.proof_notes();
    assert_eq!(read[1].0, (n, 2));
    assert_eq!(read[1].1.text, "नमस्ते teh");
    // "नमस्ते " is 19 bytes long.
    e.correct(&found(n, 2, 19..22), "the").unwrap();
    assert_eq!(e.notes(), "Say teh word\n\nनमस्ते the");
    e.undo();
    assert_eq!(e.notes(), "Say teh word\n\nनमस्ते teh");
    let all = [found(n, 0, 4..7), found(t, 0, 0..3), found(n, 2, 19..22)];
    assert_eq!(e.correct_all(&all, "the").unwrap(), 3);
    assert_eq!(e.notes(), "Say the word\n\nनमस्ते the");
    assert_eq!(text(&e, t, 0), "the plan");
    e.undo();
    assert_eq!(e.notes(), "Say teh word\n\nनमस्ते teh");
    assert_eq!(text(&e, t, 0), "teh plan");
    // Not in the middle of a letter, not behind the end.
    let before = e.changes();
    e.correct(&found(n, 2, 1..4), "x").unwrap();
    e.correct(&found(n, 7, 0..1), "x").unwrap();
    assert_eq!(e.changes(), before);
    // From another slide the notes are shown with theirs.
    let layout = e.layouts()[0].0;
    e.add_slide(layout).unwrap();
    assert!(e.show_part(n, 0, 4..7));
    assert_eq!(e.current_slide(), Some(t.slide));
}

#[test]
fn what_was_typed_is_corrected_before_the_caret() {
    let (mut e, t, _) = deck("Go to teh", &[""]);
    e.edit_text_at(t.at(0, 9));
    e.type_text(" ").unwrap();
    assert_eq!(e.proof_before_caret().unwrap().text, "Go to teh ");
    assert!(e.auto_correct(6..9, "the", None).unwrap());
    assert_eq!(text(&e, t, 0), "Go to the ");
    assert_eq!(e.text_selection().unwrap().1, t.at(0, 10));
    e.undo();
    assert_eq!(text(&e, t, 0), "Go to teh ");
    assert_eq!(e.text_selection().unwrap().1, t.at(0, 10));
    e.redo();
    // The letters behind a number are raised.
    e.type_text("1st ").unwrap();
    assert!(e.auto_correct(10..13, "1st", Some(1..3)).unwrap());
    let p = e.presentation().paragraph(t, 0).unwrap();
    let raised = |at| p.text.format_at(at).unwrap().vertical;
    assert_eq!(raised(11), Some(VerticalAlign::Superscript));
    assert_eq!(raised(10), None);
    // Nothing behind the caret.
    e.edit_text_at(t.at(0, 2));
    assert!(!e.auto_correct(3..5, "x", None).unwrap());
}

#[test]
fn the_languages_of_a_file_count_for_their_own_script() {
    let (mut e, t, _) = deck("x", &[""]);
    let as_ = |tag: &str| CharFormat {
        language: Some(tag.into()),
        ..CharFormat::default()
    };
    let mut p = SlidePara::new("");
    p.text = RichText::plain("Bonjour नमस्ते", as_("fr-FR"));
    e.edit_text_at(t.at(0, 0));
    let ops = vec![
        SlideOp::DeleteText {
            at: t.at(0, 0),
            len: 1,
        },
        SlideOp::InsertText {
            at: t.at(0, 0),
            text: p.text,
        },
    ];
    e.edit("Text", None, ops, |_, v| v.clone()).unwrap();
    let p = e.proof_text(t, 0).unwrap();
    // "fr-FR" says nothing about Devanagari.
    assert_eq!(p.languages, [(0..8, "fr-FR".to_string())]);
    assert_eq!(p.range(8..26), 8..26);
    e.select_all_text();
    e.set_language("ne-NP").unwrap();
    let p = e.proof_text(t, 0).unwrap();
    assert_eq!(p.languages, [(8..26, "ne-NP".to_string())]);
    e.set_language(UNCHECKED).unwrap();
    let p = e.proof_text(t, 0).unwrap();
    assert!(p.languages.iter().all(|l| l.1 == UNCHECKED));
    e.undo();
    e.undo();
    assert_eq!(e.proof_text(t, 0).unwrap().languages.len(), 1);
}

#[test]
fn waves_are_under_the_word_on_every_scale() {
    let (mut e, t, _) = deck("The teh plan", &[""]);
    let mark = ProofMark {
        loc: t,
        para: 0,
        range: 4..7,
        grammar: false,
    };
    let word = e.text_box(t).unwrap().span_rects(0, 4, 7, false)[0];
    for scale in [0.5, 1.0, 3.0] {
        let items = e.proof_lines(&[mark.clone()], scale, Point::new(100.0, 50.0));
        let [Item::Path { cmds, stroke, .. }] = &items[..] else {
            panic!("one line, not {items:?}");
        };
        assert!((stroke.unwrap() - 1.0).abs() < 0.01);
        let at = |c: &PathCmd| match c {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => *p,
            _ => panic!("only straight pieces"),
        };
        let (a, z) = (at(&cmds[0]), at(cmds.last().unwrap()));
        assert!((a.x - (100.0 + word.x * scale)).abs() < 0.1);
        assert!((z.x - (100.0 + (word.x + word.w) * scale)).abs() < 0.1);
        let (top, foot) = (word.y * scale + 50.0, (word.y + word.h) * scale + 50.0);
        assert!(a.y > top + (foot - top) / 2.0 && a.y <= foot + 1.0);
    }
    assert!(e.proof_lines(&[], 1.0, Point::new(0.0, 0.0)).is_empty());
    // The place under a point is in the word.
    let middle = Point::new(word.x + word.w / 2.0, word.y + word.h / 2.0);
    let at = e.text_under(middle).unwrap();
    assert!(at.loc == t && (4..=7).contains(&at.offset));
    e.edit_text_at(at);
    let (here, words) = e.words_here().unwrap();
    assert_eq!((here.range, words.as_str()), (4..7, "teh"));
}
