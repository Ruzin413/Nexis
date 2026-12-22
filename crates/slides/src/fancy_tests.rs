use ed_text::FakeShaper;

use super::*;
use crate::scene::SlideScene;

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../pptx/tests/data/");

fn deck() -> (SlideEditor<FakeShaper>, ed_pptx::PptxFile) {
    let bytes = std::fs::read(format!("{DATA}powerpoint.pptx")).unwrap();
    let (pres, file) = ed_pptx::open(&bytes).unwrap();
    (SlideEditor::new(FakeShaper, pres), file)
}

fn style(name: &str) -> FancyStyle {
    let all = styles();
    let found = all.into_iter().find(|s| s.name == name);
    found.unwrap_or_else(|| panic!("no style {name}"))
}

fn scene(e: &mut SlideEditor<FakeShaper>) -> std::rc::Rc<SlideScene> {
    let i = e.current();
    e.scene(i).unwrap()
}

/// The items that draw the selected shape.
fn drawn(e: &mut SlideEditor<FakeShaper>) -> Vec<Item> {
    let id = e.selected_shapes()[0];
    let s = scene(e);
    let part = s.parts.iter().find(|p| p.0 == id).unwrap();
    s.items[part.1.clone()].to_vec()
}

#[test]
fn new_text_has_the_style_and_can_be_typed_over() {
    let (mut e, file) = deck();
    e.insert_fancy(&style("Gradient in accent 1")).unwrap();
    assert_eq!(e.selected_text(), WORDS);
    let filled = |i: &Item| matches!(i, Item::Gradient { .. });
    assert_eq!(drawn(&mut e).iter().filter(|i| filled(i)).count(), 1);
    e.type_text("नमस्ते").unwrap();
    assert_eq!(drawn(&mut e).iter().filter(|i| filled(i)).count(), 1);
    // A color takes the place of the gradient.
    e.select_all_text();
    e.set_color(Some(0xC00000)).unwrap();
    assert!(!drawn(&mut e).iter().any(filled));
    e.undo();
    assert!(drawn(&mut e).iter().any(filled));
    let look = e.letter_look();
    assert!(matches!(look.fill, Some(LetterFill::Gradient(_))));

    // And it is the same after saving.
    let saved = file.save(e.presentation()).unwrap();
    let mut back = SlideEditor::new(FakeShaper, ed_pptx::open(&saved).unwrap().0);
    let id = back
        .presentation()
        .slide(back.current_slide().unwrap())
        .unwrap();
    let id = id.shapes.last().unwrap().id;
    back.select_shapes(vec![id]);
    assert_eq!(back.letter_look(), look);
    e.undo();
    e.undo();
}

#[test]
fn lines_and_shadows_are_drawn_and_kept() {
    let (mut e, file) = deck();
    let want = style("White, line in accent 2");
    e.insert_fancy(&want).unwrap();
    e.end_text();
    let items = drawn(&mut e);
    let paths = |stroke: bool| {
        let is = |i: &&Item| matches!(i, Item::Path { stroke: s, .. } if s.is_some() == stroke);
        items.iter().filter(is).count()
    };
    // The shadow and the letters, and the line around these.
    assert_eq!((paths(false), paths(true)), (2, 1));
    let saved = file.save(e.presentation()).unwrap();
    let (pres, _) = ed_pptx::open(&saved).unwrap();
    let mut back = SlideEditor::new(FakeShaper, pres);
    let slide = back.presentation().slide(back.current_slide().unwrap());
    let id = slide.unwrap().shapes.last().unwrap().id;
    back.select_shapes(vec![id]);
    let look = back.letter_look();
    assert_eq!(look.shadow, want.look.shadow);
    let (line, wanted) = (look.outline.unwrap(), want.look.outline.unwrap());
    assert_eq!((line.width, line.fill), (wanted.width, wanted.fill));
    // One part of it is taken off.
    back.change_look(|l| l.shadow = None).unwrap();
    assert!(back.letter_look().shadow.is_none());
    assert!(back.letter_look().outline.is_some());
}

#[test]
fn text_is_bent_unless_one_types_in_it() {
    let (mut e, file) = deck();
    e.insert_fancy(&style("Accent 1, soft shadow")).unwrap();
    e.end_text();
    assert!(e.can_bend() && e.warp().is_none());
    let tops = |items: &[Item]| {
        let boxes = items.iter().filter_map(|i| match i {
            Item::Path {
                cmds, stroke: None, ..
            } => ed_render::path_bounds(cmds),
            _ => None,
        });
        boxes.last().unwrap()
    };
    let flat = tops(&drawn(&mut e));
    e.set_warp(Some("textArchUp")).unwrap();
    let bent = tops(&drawn(&mut e));
    // On half an ellipse the letters reach much further up and down.
    assert!(bent.h > flat.h * 1.3, "{bent:?} {flat:?}");
    let id = e.selected_shapes()[0];
    let loc = TextLoc::shape(e.current_slide().unwrap(), id);
    e.edit_text_at(loc.at(0, 0));
    let typing = drawn(&mut e);
    assert!(typing.iter().any(|i| matches!(i, Item::Glyphs { .. })));
    e.end_text();
    assert_eq!(tops(&drawn(&mut e)), bent);

    let saved = file.save(e.presentation()).unwrap();
    let pres = ed_pptx::open(&saved).unwrap().0;
    let mut back = SlideEditor::new(FakeShaper, pres);
    let slide = back.presentation().slide(back.current_slide().unwrap());
    let id = slide.unwrap().shapes.last().unwrap().id;
    back.select_shapes(vec![id]);
    assert_eq!(back.warp(), Some("textArchUp"));
    back.set_warp(None).unwrap();
    assert_eq!(back.warp(), None);
    e.undo();
    assert_eq!(e.warp(), None);
}

#[test]
fn every_form_bends_text() {
    let (mut e, _) = deck();
    e.insert_fancy(&style("Accent 1, soft shadow")).unwrap();
    e.end_text();
    let names: Vec<&str> = ed_shapes::warp_names().collect();
    assert_eq!(names.len(), 40);
    for name in names {
        e.set_warp(Some(name)).unwrap();
        let paths = drawn(&mut e);
        let boxes = paths.iter().filter_map(|i| match i {
            Item::Path { cmds, .. } => ed_render::path_bounds(cmds),
            _ => None,
        });
        for b in boxes {
            assert!(b.w > 0.0 && b.w.is_finite() && b.h.is_finite(), "{name}");
        }
    }
}
