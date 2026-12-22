//! Fills, shadows, groups, themes and backgrounds, on screen and through
//! the editor's commands.

use ed_model::doc::Color;
use ed_model::slide_ops::AlignShapes;
use ed_model::slides::*;
use ed_render::{Item, Point, Rect};
use ed_text::FakeShaper;

use crate::{BoxKind, NewShape, SlideEditor};

fn editor() -> SlideEditor<FakeShaper> {
    let (pres, _) = ed_pptx::blank().unwrap();
    SlideEditor::new(FakeShaper, pres)
}

fn add(e: &mut SlideEditor<FakeShaper>, kind: NewShape, x: f32, y: f32) -> ShapeId {
    e.insert_shape(kind, Rect::new(x, y, 100.0, 60.0)).unwrap()
}

fn frame(e: &mut SlideEditor<FakeShaper>, id: ShapeId) -> (f32, f32, f32, f32) {
    let f = e.scene(0).unwrap().shape(id).unwrap().frame;
    (f.x, f.y, f.w, f.h)
}

/// What the slide draws beyond its own page and placeholders.
fn drawn(e: &mut SlideEditor<FakeShaper>) -> Vec<Item> {
    e.scene(0).unwrap().items.clone()
}

#[test]
fn a_linear_gradient_background_covers_the_slide_from_colour_to_colour() {
    let mut e = editor();
    let down = GradientShape::Linear { angle: 5_400_000 };
    let g = FillDetail::gradient(Color::Rgb(0xFF0000), Color::Rgb(0x0000FF), down);
    e.fill_background(g, false).unwrap();
    let items = drawn(&mut e);
    let Item::Gradient { cmds, gradient } = &items[1] else {
        panic!("{:?}", items[1]);
    };
    // Red at the top edge, blue at the bottom one, over the whole slide.
    assert_eq!(
        ed_render::path_bounds(cmds),
        Some(Rect::new(0.0, 0.0, 1280.0, 720.0))
    );
    let at = |x, y| {
        gradient
            .place(Point::new(x, y))
            .and_then(|t| gradient.color(t))
    };
    assert_eq!(at(0.0, 0.0), Some(ed_render::Color(0xFF0000FF)));
    assert_eq!(at(1000.0, 720.0), Some(ed_render::Color(0x0000FFFF)));
    let mid = at(640.0, 360.0).unwrap().0;
    assert!((mid >> 24).abs_diff(128) < 3 && ((mid >> 8) & 255).abs_diff(128) < 3);
    assert!(e.undo());
    assert_eq!(drawn(&mut e).len(), 1);
}

#[test]
fn shapes_get_gradients_dashes_and_shadows() {
    let mut e = editor();
    let id = add(&mut e, NewShape::Ellipse, 100.0, 100.0);
    let plain = drawn(&mut e).len();
    let g = FillDetail::gradient(Color::Rgb(0), Color::Rgb(0xFFFFFF), GradientShape::Circle);
    e.fill_with(g).unwrap();
    let filled = drawn(&mut e);
    assert_eq!(filled.len(), plain);
    assert!(filled.iter().any(|i| matches!(i, Item::Gradient { .. })));
    assert!(e.undo());
    e.set_shadow(Some(Shadow::default())).unwrap();
    // The soft edge is six copies, drawn before the shape.
    assert_eq!(drawn(&mut e).len(), plain + 6);
    e.set_shadow(None).unwrap();
    assert_eq!(drawn(&mut e).len(), plain);
    e.set_outline_width(38_100).unwrap();
    e.set_outline_dash("dash").unwrap();
    let o = e
        .presentation()
        .shape(e.current_slide().unwrap(), id)
        .unwrap()
        .outline
        .clone()
        .unwrap();
    assert_eq!((o.width, o.dash.as_deref()), (Some(38_100), Some("dash")));
    assert!(o.fill.is_some());
}

#[test]
fn a_group_draws_the_same_and_its_shapes_can_be_edited() {
    let mut e = editor();
    let a = add(&mut e, NewShape::Rect, 100.0, 100.0);
    let b = add(&mut e, NewShape::Ellipse, 300.0, 200.0);
    let before = drawn(&mut e);
    e.select_shapes(vec![a, b]);
    assert!(e.can_group() && !e.can_ungroup());
    e.group().unwrap();
    assert_eq!(drawn(&mut e), before);
    let group = e.selected_shapes()[0];
    assert_eq!(frame(&mut e, group), (100.0, 100.0, 300.0, 160.0));
    let scene = e.scene(0).unwrap();
    let hit = scene.shape_at(Point::new(150.0, 130.0), 1.0).unwrap();
    assert_eq!((hit.id, hit.kind), (group, BoxKind::Group));
    let inner = scene.inside_at(group, Point::new(150.0, 130.0), 1.0);
    assert_eq!(inner.unwrap().id, a);
    // Between the two there is nothing to hit.
    assert!(scene.shape_at(Point::new(120.0, 240.0), 1.0).is_none());

    // One shape moves 10 px left; the other stays and the group grows.
    e.select_shapes(vec![a]);
    e.move_shapes(-95_250, 0, false).unwrap();
    assert_eq!(e.selected_shapes(), [a]);
    assert_eq!(frame(&mut e, a), (90.0, 100.0, 100.0, 60.0));
    assert_eq!(frame(&mut e, b), (300.0, 200.0, 100.0, 60.0));
    assert_eq!(frame(&mut e, group), (90.0, 100.0, 310.0, 160.0));

    e.select_shapes(vec![group]);
    e.ungroup().unwrap();
    assert_eq!(e.selected_shapes(), [a, b]);
    assert!(e.undo() && e.undo() && e.undo());
    assert_eq!(drawn(&mut e), before);
}

#[test]
fn one_shape_lines_up_with_the_slide_and_several_with_each_other() {
    let mut e = editor();
    let a = add(&mut e, NewShape::Rect, 100.0, 100.0);
    e.align_selected(AlignShapes::Center).unwrap();
    assert_eq!(frame(&mut e, a).0, 590.0);
    let b = add(&mut e, NewShape::Rect, 10.0, 300.0);
    e.select_shapes(vec![a, b]);
    e.align_selected(AlignShapes::Left).unwrap();
    assert_eq!((frame(&mut e, a).0, frame(&mut e, b).0), (10.0, 10.0));
}

#[test]
fn a_theme_recolours_shapes_in_one_undo_step() {
    let mut e = editor();
    let id = add(&mut e, NewShape::Rect, 100.0, 100.0);
    let slide = e.current_slide().unwrap();
    let fill = |e: &SlideEditor<FakeShaper>| e.presentation().shape_fill(slide, id);
    let old = fill(&e);
    let before = drawn(&mut e);
    e.set_color_theme(2).unwrap();
    assert_eq!(fill(&e), Paint::Solid(0x2F855A));
    // The picture kept for the slide is not used for the new colours.
    assert_ne!(drawn(&mut e), before);
    e.set_font_theme(3).unwrap();
    let fonts = |e: &SlideEditor<FakeShaper>| {
        let m = e.presentation().masters.values().next().unwrap();
        (m.theme.minor.latin.clone(), m.theme.minor.scripts.clone())
    };
    assert_eq!(fonts(&e).0, "Georgia");
    // The Devanagari font of the theme stays.
    assert_eq!(fonts(&e).1.get("Deva").unwrap(), "Nirmala UI");
    assert!(e.undo() && e.undo());
    assert_eq!(fill(&e), old);
    assert_eq!(drawn(&mut e), before);
}

#[test]
fn typing_notes_is_one_undo_step() {
    let mut e = editor();
    for t in ["न", "नम", "नमस्ते"] {
        e.set_notes(t).unwrap();
    }
    assert_eq!(e.notes(), "नमस्ते");
    assert!(e.undo());
    assert_eq!(e.notes(), "");
}

#[test]
fn an_edit_lays_out_only_its_slide() {
    let mut e = editor();
    let id = add(&mut e, NewShape::Rect, 100.0, 100.0);
    for _ in 1..200 {
        e.duplicate_slide().unwrap();
    }
    let start = std::time::Instant::now();
    for i in 0..200 {
        e.scene(i).unwrap();
    }
    println!("200 slides laid out: {:?}", start.elapsed());
    e.go_to(0);
    e.select_shapes(vec![id]);
    let before = e.renderer().laid_out();
    let start = std::time::Instant::now();
    for _ in 0..100 {
        e.move_shapes(9_525, 0, true).unwrap();
        // What is on the screen: the slide and a strip of thumbnails.
        for i in 0..8 {
            e.scene(i).unwrap();
        }
    }
    println!("one move and its frame: {:?}", start.elapsed() / 100);
    assert_eq!(e.renderer().laid_out() - before, 100);
}

#[test]
fn a_built_in_theme_is_one_step_and_is_known_again() {
    let mut e = editor();
    e.set_built_in(3).unwrap();
    let now = e.built_in();
    assert_eq!(
        (now.theme, now.colors, now.fonts),
        (Some(3), Some(3), Some(3))
    );
    let slide = e.current_slide().unwrap();
    let theme = e.presentation().colors(slide).unwrap().0;
    assert_eq!(
        (theme.colors[4], &*theme.major.latin),
        (0xD6453D, "Georgia")
    );
    // Other fonts with the same colors are no built-in theme.
    e.set_font_theme(1).unwrap();
    let now = e.built_in();
    assert_eq!((now.theme, now.colors, now.fonts), (None, Some(3), Some(1)));
    e.undo();
    e.undo();
    assert_ne!(e.built_in().theme, Some(3));
}
