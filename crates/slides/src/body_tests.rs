use ed_text::FakeShaper;

use super::*;
use crate::editor::SlideEditor;
use crate::shapes::NewShape;

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../pptx/tests/data/");

fn deck() -> SlideEditor<FakeShaper> {
    let bytes = std::fs::read(format!("{DATA}powerpoint.pptx")).unwrap();
    let mut e = SlideEditor::new(FakeShaper, ed_pptx::open(&bytes).unwrap().0);
    let layouts = e.layouts();
    let layout = layouts.iter().find(|l| l.1 == "Title and Content");
    e.add_slide(layout.unwrap().0).unwrap();
    e
}

/// A text box of 200 by 100 pixels with the caret in it.
fn text_box(e: &mut SlideEditor<FakeShaper>) -> TextLoc {
    let id = e
        .insert_shape(NewShape::TextBox, Rect::new(100.0, 100.0, 200.0, 100.0))
        .unwrap();
    let loc = TextLoc::shape(e.current_slide().unwrap(), id);
    e.edit_text_at(loc.at(0, 0));
    loc
}

fn place(e: &SlideEditor<FakeShaper>, loc: TextLoc) -> Transform {
    e.transform_of(loc.shape).unwrap()
}

#[test]
fn a_text_box_is_as_high_as_its_lines() {
    let mut e = deck();
    let loc = text_box(&mut e);
    let drawn = place(&e, loc);
    e.type_text("a").unwrap();
    let one = place(&e, loc);
    assert_eq!((one.x, one.y, one.width), (drawn.x, drawn.y, drawn.width));
    let margins = 2 * 45_720;
    let line = one.height - margins;
    e.type_text("\nb\nc").unwrap();
    let three = place(&e, loc);
    assert!((three.height - margins - 3 * line).abs() < 200, "{three:?}");
    assert_eq!(three.y, drawn.y);
    // One undo for the letters and the size.
    e.undo();
    e.undo();
    assert_eq!(place(&e, loc), drawn);
}

#[test]
fn text_at_the_bottom_grows_upward() {
    let mut e = deck();
    let loc = text_box(&mut e);
    e.type_text("a").unwrap();
    let one = place(&e, loc);
    e.set_text_anchor(TextAnchor::Bottom).unwrap();
    e.type_text("\nb").unwrap();
    let two = place(&e, loc);
    assert!(two.height > one.height);
    assert!((two.y + two.height - one.y - one.height).abs() <= 2);
}

#[test]
fn text_in_a_placeholder_shrinks_and_grows_again() {
    let mut e = deck();
    let slide = e.current_slide().unwrap();
    let id = e.presentation().slide(slide).unwrap().shapes[1].id;
    let loc = TextLoc::shape(slide, id);
    let frame = place(&e, loc);
    e.edit_text_at(loc.at(0, 0));
    e.type_text("one").unwrap();
    let fit = |e: &SlideEditor<FakeShaper>| e.presentation().body_props(slide, id).autofit;
    let whole = Some(Autofit::Shrink {
        font_scale: None,
        line_reduction: None,
    });
    assert_eq!(fit(&e), whole);
    // Room for 335 points. The 10 before each paragraph never shrink, as a PDF
    // of PowerPoint shows: 13 lines of 28 points fit at about 70 %, and 25
    // would not fit at any size.
    e.type_text(&"\npoint".repeat(12)).unwrap();
    let Some(Autofit::Shrink {
        font_scale: Some(scale),
        ..
    }) = fit(&e)
    else {
        panic!("{:?}", fit(&e));
    };
    assert!(scale < 90_000, "{scale}");
    // The placeholder keeps its size and the text stays in it.
    assert_eq!(place(&e, loc), frame);
    let laid = e.text_box(loc).unwrap();
    assert!(laid.height <= laid.inner.h + 0.5);
    e.undo();
    assert_eq!(fit(&e), whole);
}

#[test]
fn a_shape_that_is_told_so_takes_the_size_of_its_text() {
    let mut e = deck();
    let loc = text_box(&mut e);
    e.type_text("some words").unwrap();
    e.end_text();
    let props = |e: &mut SlideEditor<FakeShaper>, to| {
        e.change_shape("fit", &crate::select_format::ShapeChange::Autofit(to))
    };
    props(&mut e, Autofit::None).unwrap();
    let was = place(&e, loc);
    let tall = Transform {
        height: 3_000_000,
        ..was
    };
    e.set_transform(loc.shape, tall, "Resize").unwrap();
    assert_eq!(place(&e, loc), tall);
    props(&mut e, Autofit::Resize).unwrap();
    assert!((place(&e, loc).height - was.height).abs() <= 2);
}
