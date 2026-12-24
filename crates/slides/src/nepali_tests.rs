//! Fonts of Nepali text: PowerPoint shows it in the font for complex scripts
//! only, whatever the Latin one is.

use ed_model::doc::{CharFormat, FontRef};
use ed_model::slides::{ShapeId, TextLoc};
use ed_text::FakeShaper;

use super::*;
use crate::text::{goes_complex, is_marked};

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../pptx/tests/data/");
const TEXT: &str = "Class 8 का १२ students";

fn deck() -> (SlideEditor<FakeShaper>, TextLoc, TextLoc) {
    let bytes = std::fs::read(format!("{DATA}powerpoint.pptx")).unwrap();
    let mut e = SlideEditor::new(FakeShaper, ed_pptx::open(&bytes).unwrap().0);
    let layouts = e.layouts();
    let layout = layouts.iter().find(|l| l.1 == "Title and Content");
    e.add_slide(layout.unwrap().0).unwrap();
    let slide = e.current_slide().unwrap();
    let shapes = &e.presentation().slide(slide).unwrap().shapes;
    let [title, body] = [shapes[0].id, shapes[1].id].map(|id| TextLoc::shape(slide, id));
    for at in [title, body] {
        e.edit_text_at(at.at(0, 0));
        e.type_text(TEXT).unwrap();
    }
    e.end_text();
    (e, title, body)
}

/// The Latin font and the one for Nepali that a text starts with.
fn fonts(e: &SlideEditor<FakeShaper>, at: TextLoc) -> [Option<String>; 2] {
    let text = &e.presentation().paragraph(at, 0).unwrap().text;
    let format = text.format_at(0).unwrap();
    [&format.font, &format.font_cs].map(|font| match font {
        Some(FontRef::Name(name)) => Some(name.clone()),
        _ => None,
    })
}

fn both(name: &str) -> [Option<String>; 2] {
    [Some(name.into()), Some(name.into())]
}

#[test]
fn a_nepali_font_reaches_selections_shapes_and_tables() {
    let (mut e, title, body) = deck();
    // A placeholder as a whole.
    e.select_shapes(vec![title.shape]);
    e.set_font("Kalimati").unwrap();
    assert_eq!(fonts(&e, title), both("Kalimati"));
    assert_eq!(fonts(&e, body), [None, None]);
    // Letters that are selected.
    e.edit_text_at(body.at(0, 0));
    e.deck.view.text = Some((body.at(0, 0), body.at(0, 5)));
    e.set_font("Kokila").unwrap();
    assert_eq!(fonts(&e, body), both("Kokila"));
    e.end_text();
    // Arial has no Nepali letters: they keep theirs.
    e.select_shapes(vec![title.shape]);
    e.set_font("Arial").unwrap();
    let kept = [Some("Arial".to_string()), Some("Kalimati".to_string())];
    assert_eq!(fonts(&e, title), kept);
    // All cells of a table.
    let table: ShapeId = e.insert_table(2, 2).unwrap();
    let slide = e.current_slide().unwrap();
    let cell = TextLoc::cell(slide, table, 1, 1);
    e.edit_text_at(cell.at(0, 0));
    e.type_text(TEXT).unwrap();
    e.end_text();
    e.select_shapes(vec![table]);
    e.set_font("Kalimati").unwrap();
    assert_eq!(fonts(&e, cell), both("Kalimati"));
}

#[test]
fn the_font_box_shows_the_font_of_the_letters() {
    let (mut e, title, _) = deck();
    e.select_shapes(vec![title.shape]);
    e.set_font("Kalimati").unwrap();
    e.set_font("Arial").unwrap();
    let nepali = TEXT.find('क').unwrap();
    let mut at = |a: usize, b: usize| {
        e.edit_text_at(title.at(0, a));
        e.deck.view.text = Some((title.at(0, a), title.at(0, b)));
        e.text_state().font.unwrap()
    };
    assert_eq!(at(0, 5), "Arial");
    assert_eq!(at(nepali, nepali + 6), "Kalimati");
    // At the caret what is before it counts.
    assert_eq!(at(nepali + 6, nepali + 6), "Kalimati");
    assert_eq!(at(nepali, nepali), "Arial");
}

/// `text` with brackets around what is in the font for complex scripts, in
/// runs of this language.
fn marked(text: &str, language: &str) -> String {
    let format = CharFormat {
        language: Some(language.into()),
        ..CharFormat::default()
    };
    let is_marked = is_marked(&format);
    let mut out = String::new();
    let (mut last, mut complex) = (false, false);
    for c in text.chars() {
        complex = goes_complex(c, complex, is_marked);
        if complex != last {
            out.push(if complex { '<' } else { '>' });
            last = complex;
        }
        out.push(c);
    }
    out
}

#[test]
fn signs_and_digits_are_where_powerpoint_has_them() {
    // As real PowerPoint shows them: in a run that it marked itself, and in
    // one of a file that says nothing or English.
    let marked = |text: &str, language| {
        assert_eq!(marked(&text.replace(['<', '>'], ""), language), text);
    };
    marked("<नेपाल 12, 5% राम", "ne-NP");
    marked("<(नेपाल) \"राम", "ne-NP");
    marked("<नेपाल (२०८३)।", "hi-IN");
    marked("<नेपाल >12, 5% (abc) <राम", "en-US");
    marked("(<नेपाल>) = 7 km, <राम>-<सीता>: x 9", "");
}
