//! Devanagari next to Latin text, with the real fonts.

use ed_model::doc::{CharFormat, FontRef, Pos, RichText};
use ed_model::doc_ops::DocOp;
use ed_render::Item;
use ed_text::TextShaper;

use super::*;

/// The glyphs drawn on the first page, and their places in it.
fn drawn(e: &mut DocEditor<TextShaper>) -> Vec<(u32, f32)> {
    e.lay_out_all();
    let page = e.page_list()[0];
    let mut out = Vec::new();
    for item in e.print_page(&page).items {
        if let Item::Glyphs { origin, glyphs, .. } = item {
            out.extend(glyphs.iter().map(|g| (g.id, origin.x + g.x)));
        }
    }
    out
}

fn editor(text: &str, style: Option<&str>) -> DocEditor<TextShaper> {
    let mut e = DocEditor::new(TextShaper::bundled().unwrap(), ed_docx::blank());
    e.set_viewport(1000.0);
    e.type_text(text);
    if let Some(style) = style {
        assert!(e.use_style(style), "{style}");
    }
    e
}

#[test]
fn a_word_typed_before_another_keeps_all_its_signs() {
    for style in [None, Some("Heading1")] {
        let mut whole = editor("नमस्तेTitle", style);
        let mut typed = editor("Title", style);
        let first = Pos::new(typed.doc().body()[0], 0);
        typed.select_range(first, first);
        for c in "नमस्ते".chars() {
            typed.type_text(&c.to_string());
        }
        let latin = drawn(&mut editor("Title", style)).len();
        let nepali = drawn(&mut editor("नमस्ते", style)).len();
        let (a, b) = (drawn(&mut whole), drawn(&mut typed));
        assert_eq!(a.len(), latin + nepali, "{style:?}");
        assert_eq!(a, b, "{style:?}");
    }
}

/// The pieces of the first paragraph and whether they are marked as Nepali.
fn marks(e: &DocEditor<TextShaper>, paragraph: usize) -> Vec<(String, bool)> {
    let text = &e.doc().paragraph(e.doc().body()[paragraph]).unwrap().text;
    let mut at = 0;
    let own = text.spans.iter().map(|span| {
        at += span.len;
        let piece = text.text[at - span.len..at].to_string();
        (piece, span.format.complex == Some(true))
    });
    own.collect()
}

fn typed(text: &str) -> DocEditor<TextShaper> {
    let mut e = editor("", None);
    text.chars().for_each(|c| e.type_text(&c.to_string()));
    e
}

#[test]
fn typed_nepali_is_marked_as_word_marks_it() {
    let text = "Class 8 का १२ students and 5 शिक्षक (teachers) गए।";
    let expected = [
        ("Class 8 ", false),
        ("का १२ ", true),
        ("students and 5 ", false),
        ("शिक्षक (", true),
        ("teachers) ", false),
        ("गए।", true),
    ];
    let expected = expected.map(|(text, mark)| (text.to_string(), mark));
    // Letter by letter, all at once, and in several paragraphs.
    assert_eq!(marks(&typed(text), 0), expected);
    assert_eq!(marks(&editor(text, None), 0), expected);
    let several = editor(&format!("{text}\n{text}\n{text}"), None);
    for paragraph in 0..3 {
        assert_eq!(marks(&several, paragraph), expected);
    }
    // The file says it to Word, and it comes back the same.
    let e = typed(text);
    let file = ed_docx::save_new(e.doc()).unwrap();
    let back = ed_docx::open(&file).unwrap().0;
    let own = |doc: &ed_model::doc::Doc| doc.paragraph(doc.body()[0]).unwrap().text.clone();
    assert_eq!(own(&back).text, own(e.doc()).text);
    let marks = |doc: &ed_model::doc::Doc| -> Vec<_> {
        let spans = own(doc).spans.into_iter();
        spans
            .map(|s| (s.len, s.format.complex, s.format.language_cs))
            .collect()
    };
    assert_eq!(marks(&back), marks(e.doc()));
}

#[test]
fn nepali_of_a_file_without_marks_stays_as_it_is() {
    let mut doc = ed_docx::blank();
    let id = doc.body()[0];
    let bare = RichText::plain("नेपाल सरकार", CharFormat::default());
    doc.apply(&DocOp::InsertText {
        at: Pos::new(id, 0),
        text: bare,
    })
    .unwrap();
    let mut e = DocEditor::new(TextShaper::bundled().unwrap(), doc);
    e.set_viewport(1000.0);
    // A letter more in a word does not cut it in two.
    let end = Pos::new(id, "नेपाल".len());
    e.select_range(end, end);
    e.type_text("ी");
    assert_eq!(marks(&e, 0), [("नेपाली सरकार".to_string(), false)]);
    // A new word is new text.
    let end = Pos::new(id, "नेपाली सरकार".len());
    e.select_range(end, end);
    e.type_text(" को");
    let own = marks(&e, 0);
    assert_eq!(own[0], ("नेपाली सरकार ".to_string(), false));
    assert_eq!(own[1], ("को".to_string(), true));
}

#[test]
fn a_font_with_nepali_letters_is_for_them_too() {
    let font = |e: &DocEditor<TextShaper>| {
        let text = &e.doc().paragraph(e.doc().body()[0]).unwrap().text;
        let format = text.spans[0].format.clone();
        let name = |font: Option<FontRef>| match font {
            Some(FontRef::Name(name)) => name,
            _ => String::new(),
        };
        (name(format.font), name(format.font_cs))
    };
    let mut e = typed("नेपाल सरकार");
    e.select_all();
    e.set_font("Kalimati");
    assert_eq!(font(&e), ("Kalimati".into(), "Kalimati".into()));
    // Arial has none: they keep theirs.
    e.set_font("Arial");
    assert_eq!(font(&e), ("Arial".into(), "Kalimati".into()));
    e.set_size(20.0);
    e.toggle_bold();
    let text = &e.doc().paragraph(e.doc().body()[0]).unwrap().text;
    let own = &text.spans[0].format;
    assert_eq!((own.size_cs, own.bold_cs), (Some(40), Some(true)));
    // Without its formats it is Nepali still.
    e.clear_format();
    assert_eq!(marks(&e, 0), [("नेपाल सरकार".to_string(), true)]);
}
