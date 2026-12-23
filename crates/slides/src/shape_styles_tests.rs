use ed_model::slides::{Paint, ShapeId};
use ed_render::Rect;
use ed_text::FakeShaper;

use super::*;
use crate::shapes::NewShape;

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../pptx/tests/data/");

fn deck() -> (ed_pptx::PptxFile, SlideEditor<FakeShaper>) {
    let bytes = std::fs::read(format!("{DATA}powerpoint.pptx")).unwrap();
    let (pres, file) = ed_pptx::open(&bytes).unwrap();
    let mut e = SlideEditor::new(FakeShaper, pres);
    e.go_to(1);
    (file, e)
}

fn square(e: &mut SlideEditor<FakeShaper>) -> ShapeId {
    let place = Rect::new(100.0, 100.0, 200.0, 100.0);
    let id = e.insert_shape(NewShape::Rect, place).unwrap();
    e.select_shapes(vec![id]);
    id
}

fn shape(e: &SlideEditor<FakeShaper>, id: ShapeId) -> Shape {
    let slide = e.current_slide().unwrap();
    e.presentation()
        .slide(slide)
        .unwrap()
        .find_shape(id)
        .unwrap()
        .clone()
}

#[test]
fn every_look_is_saved_and_found_again() {
    let (file, mut e) = deck();
    let id = square(&mut e);
    let before = shape(&e, id);
    for (row, column) in [
        (0, 0),
        (1, 1),
        (2, 6),
        (3, 2),
        (5, 4),
        (7, 3),
        (8, 1),
        (9, 5),
        (10, 2),
    ] {
        e.set_shape_look(row, column).unwrap();
        assert_eq!(e.shape_look(), Some((row, column)));
        let bytes = file.save(e.presentation()).unwrap();
        let mut back = SlideEditor::new(FakeShaper, ed_pptx::open(&bytes).unwrap().0);
        back.go_to(1);
        let slide = back
            .presentation()
            .slide(back.current_slide().unwrap())
            .unwrap();
        let last = slide.shapes.last().unwrap().id;
        back.select_shapes(vec![last]);
        assert_eq!(back.shape_look(), Some((row, column)));
        e.undo();
        assert_eq!(shape(&e, id), before);
    }
}

#[test]
fn styles_are_drawn_with_the_fills_of_the_theme() {
    let (_, mut e) = deck();
    let id = square(&mut e);
    let slide = e.current_slide().unwrap();
    e.set_shape_look(1, 1).unwrap();
    let pres = e.presentation();
    let accent = pres.colors(slide).unwrap().0.colors[4];
    assert_eq!(pres.shape_fill(slide, id), Paint::Solid(accent));
    // The line of number 2 is one point thick in the Office theme.
    assert_eq!(pres.shape_outline(slide, id).1, 12_700);
    assert_eq!(pres.style_detail(slide, &shape(&e, id)), None);

    e.set_shape_look(5, 1).unwrap();
    let (pres, s) = (e.presentation(), shape(&e, id));
    let Some(ed_model::slides::FillDetail::Gradient(g)) = pres.style_detail(slide, &s) else {
        panic!("no gradient");
    };
    assert_eq!(g.stops.len(), 3);
    assert_eq!(pres.style_shadow(slide, &s).unwrap().blur, 57_150);
    // A fill of its own goes before that of the style.
    e.set_fill(Some(0xFF0000)).unwrap();
    let (pres, s) = (e.presentation(), shape(&e, id));
    assert_eq!(pres.style_detail(slide, &s), None);
    assert!(matches!(s.fill, Some(Fill::Solid(_))));
}
