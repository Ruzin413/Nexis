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
    let place = Rect::new(96.0, 96.0, 192.0, 96.0);
    let id = e.insert_shape(NewShape::Rect, place).unwrap();
    e.select_shapes(vec![id]);
    (file, e)
}

fn numbers(e: &SlideEditor<FakeShaper>) -> ShapeNumbers {
    e.shape_numbers().unwrap()
}

fn accent() -> Color {
    Color::Theme {
        color: ed_model::doc::ThemeColor::Accent2,
        tint: Some(153),
        shade: None,
    }
}

/// The numbers of the last shape after saving and opening.
fn saved(file: &ed_pptx::PptxFile, e: &SlideEditor<FakeShaper>) -> ShapeNumbers {
    let bytes = file.save(e.presentation()).unwrap();
    let mut back = SlideEditor::new(FakeShaper, ed_pptx::open(&bytes).unwrap().0);
    back.go_to(1);
    let slide = back.presentation().slide(back.current_slide().unwrap());
    let last = slide.unwrap().shapes.last().unwrap().id;
    back.select_shapes(vec![last]);
    ShapeNumbers {
        shape: numbers(e).shape,
        ..numbers(&back)
    }
}

#[test]
fn fills_lines_and_shadows_are_saved() {
    let (file, mut e) = deck();
    let shadow = Shadow {
        blur: 63_500,
        ..Shadow::default()
    };
    let changes = [
        ShapeChange::Inside(Inside::Plain(Color::Rgb(0x336699), 40_000)),
        ShapeChange::Inside(Inside::Gradient(
            Color::Rgb(0xFF0000),
            Color::Rgb(0x0000FF),
            Some(5_400_000),
        )),
        ShapeChange::Inside(Inside::Gradient(
            Color::Rgb(0x112233),
            Color::Rgb(0xFFFFFF),
            None,
        )),
        ShapeChange::Inside(Inside::Plain(accent(), 70_000)),
        ShapeChange::Inside(Inside::Plain(accent(), OPAQUE)),
        ShapeChange::Inside(Inside::None),
        ShapeChange::Line(Some(Color::Rgb(0x00AA00))),
        ShapeChange::LineWidth(38_100),
        ShapeChange::Dash("sysDash".into()),
        ShapeChange::Shadow(Some(shadow.clone())),
        ShapeChange::Line(None),
    ];
    for c in &changes {
        e.change_shape("x", c).unwrap();
        let now = numbers(&e);
        match c {
            ShapeChange::Inside(i) => assert_eq!(&now.inside, i),
            ShapeChange::Line(l) => assert_eq!(&now.line, l),
            _ => {}
        }
        assert_eq!(saved(&file, &e), now, "{c:?}");
    }
    let now = numbers(&e);
    assert_eq!((now.line_width, now.dash.as_str()), (38_100, "sysDash"));
    assert_eq!(now.shadow, Some(shadow));
}

#[test]
fn what_is_typed_into_a_field_is_one_step() {
    let (file, mut e) = deck();
    let before = numbers(&e);
    let frame = before.frame.unwrap();
    assert_eq!((frame.x, frame.width), (914_400, 1_828_800));
    for w in [1, 12, 120].map(|mm| mm * 36_000) {
        e.change_shape("width", &ShapeChange::Size(w, frame.height))
            .unwrap();
    }
    e.change_shape("turn", &ShapeChange::Rotation(-5_400_000))
        .unwrap();
    let now = numbers(&e);
    assert_eq!(now.frame.unwrap().width, 4_320_000);
    assert_eq!(now.frame.unwrap().rotation, 16_200_000);
    assert_eq!(saved(&file, &e), now);
    e.undo();
    assert_eq!(numbers(&e).frame.unwrap().width, 4_320_000);
    e.undo();
    assert_eq!(numbers(&e), before);
}

#[test]
fn the_opacity_changes_and_the_color_stays() {
    let (_, mut e) = deck();
    e.set_fill(Some(0x336699)).unwrap();
    e.change_shape("a", &ShapeChange::Opacity(25_000)).unwrap();
    assert_eq!(
        numbers(&e).inside,
        Inside::Plain(Color::Rgb(0x336699), 25_000)
    );
    // Another color and back, as before.
    e.set_fill(Some(0xFF0000)).unwrap();
    e.undo();
    assert_eq!(
        numbers(&e).inside,
        Inside::Plain(Color::Rgb(0x336699), 25_000)
    );
    e.change_shape("a", &ShapeChange::Opacity(OPAQUE)).unwrap();
    assert_eq!(
        numbers(&e).inside,
        Inside::Plain(Color::Rgb(0x336699), OPAQUE)
    );
}

#[test]
fn a_text_box_has_other_margins() {
    let (file, mut e) = deck();
    let loc = ed_model::slides::TextLoc::shape(e.current_slide().unwrap(), numbers(&e).shape);
    e.edit_text_at(loc.at(0, 0));
    e.type_text("नमस्ते hello").unwrap();
    e.end_text();
    let insets = ShapeChange::Insets {
        left: 0,
        top: 36_000,
        right: 72_000,
        bottom: 108_000,
    };
    e.change_shape("insets", &insets).unwrap();
    e.change_shape("wrap", &ShapeChange::Wrap(false)).unwrap();
    let body = numbers(&e).body.unwrap();
    let sides = [
        body.inset_left,
        body.inset_top,
        body.inset_right,
        body.inset_bottom,
    ];
    assert_eq!(sides, [0, 36_000, 72_000, 108_000].map(Some));
    assert_eq!(body.wrap, Some(false));
    assert_eq!(saved(&file, &e).body, Some(body));
}
