//! Devanagari next to Latin text, with the real fonts.

use ed_model::doc::Pos;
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
