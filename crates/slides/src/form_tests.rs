use ed_model::slide_ops::SlideOp;
use ed_model::slides::{Fill, Geometry, ShapeId, ShapeKind, Transform};
use ed_render::{Item, Point, Rect};
use ed_shapes::EndKind;

use ed_text::FakeShaper;

use crate::shapes::NewShape;
use crate::{BoxKind, SlideEditor};

fn editor() -> SlideEditor<FakeShaper> {
    SlideEditor::new(FakeShaper, ed_pptx::blank().unwrap().0)
}

fn form(preset: &'static str) -> NewShape {
    NewShape::Form {
        preset,
        arrows: [false; 2],
    }
}

fn boxed(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::new(x, y, w, h)
}

#[test]
fn shapes_change_their_form_and_keep_the_rest() {
    let mut e = editor();
    let id = e
        .insert_shape(form("rightArrow"), boxed(100.0, 100.0, 200.0, 100.0))
        .unwrap();
    let slide = e.current_slide().unwrap();
    let before = e.presentation().shape(slide, id).unwrap().clone();
    e.select_shapes(vec![id]);
    e.change_form("star5").unwrap();
    let now = e.presentation().shape(slide, id).unwrap();
    let ShapeKind::Auto(a) = &now.kind else {
        panic!("not a shape")
    };
    assert_eq!(a.geometry, Geometry::Preset("star5".into()));
    assert_eq!(
        (now.text(), now.transform),
        (before.text(), before.transform)
    );
    e.undo();
    assert_eq!(e.presentation().shape(slide, id), Some(&before));
}

#[test]
fn a_handle_follows_the_mouse_and_is_one_step() {
    let mut e = editor();
    let id = e
        .insert_shape(form("roundRect"), boxed(100.0, 100.0, 200.0, 100.0))
        .unwrap();
    // A sixth of the shorter side is the corner of a new one.
    let at = e.form_handles(id);
    assert_eq!(at.len(), 1);
    assert!((at[0].x - 116.667).abs() < 0.1 && (at[0].y - 100.0).abs() < 0.1);
    e.end_merge();
    for x in [120.0, 130.0, 140.0] {
        e.drag_form(id, 0, Point::new(x, 100.0)).unwrap();
    }
    e.end_merge();
    let slide = e.current_slide().unwrap();
    let adjusts = |e: &SlideEditor<FakeShaper>| {
        let s = e.presentation().shape(slide, id).unwrap();
        s.form.adjusts.clone()
    };
    // 40 of 100 pixels, in hundred-thousandths.
    assert_eq!(adjusts(&e), [("adj".to_string(), 40_000)]);
    e.undo();
    assert!(adjusts(&e).is_empty());
}

#[test]
fn a_handle_is_on_its_shape_inside_a_group_too() {
    let mut e = editor();
    let mut put = |x| e.insert_shape(form("roundRect"), boxed(x, 100.0, 200.0, 100.0));
    let ids = vec![put(100.0).unwrap(), put(400.0).unwrap()];
    e.select_shapes(ids.clone());
    e.group().unwrap();
    // The group moves, its shapes keep their places in it.
    e.move_shapes(285_750, 476_250, false).unwrap();
    let at = e.form_handles(ids[1])[0];
    assert!((at.x - 446.667).abs() < 0.1 && (at.y - 150.0).abs() < 0.1);
    e.drag_form(ids[1], 0, Point::new(470.0, 150.0)).unwrap();
    let at = e.form_handles(ids[1])[0];
    assert!((at.x - 470.0).abs() < 0.1);
}

#[test]
fn lines_get_heads_and_icons_fill() {
    let mut e = editor();
    let arrow = NewShape::Form {
        preset: "line",
        arrows: [false, true],
    };
    let slide = e.current_slide().unwrap();
    let id = e
        .insert_shape(arrow, boxed(50.0, 50.0, 100.0, 0.0))
        .unwrap();
    let ends = |e: &SlideEditor<FakeShaper>, id: ShapeId| {
        let o = e.presentation().shape(slide, id).unwrap().outline.clone();
        o.unwrap().ends
    };
    assert_eq!(ends(&e, id).end.kind, EndKind::Triangle);
    assert_eq!(ends(&e, id).start.kind, EndKind::None);
    e.set_line_ends(Some(EndKind::Oval), None).unwrap();
    assert_eq!(ends(&e, id).start.kind, EndKind::Oval);
    assert_eq!(ends(&e, id).end.kind, EndKind::Triangle);

    let icon = e
        .insert_shape(NewShape::Icon("heart"), boxed(200.0, 200.0, 96.0, 60.0))
        .unwrap();
    let s = e.presentation().shape(slide, icon).unwrap();
    assert_eq!(s.description, "Heart");
    let t = s.transform.unwrap();
    assert_eq!((t.width, t.height), (60 * 9525, 60 * 9525));
    assert!(matches!(s.fill, Some(Fill::Solid(_))));
    assert!(s.form.custom.as_ref().unwrap().raw.contains("<a:path "));
}

#[test]
fn a_cube_has_a_light_top_and_a_dark_side() {
    let mut e = editor();
    let slide = e.current_slide().unwrap();
    let id = e
        .insert_shape(form("cube"), boxed(100.0, 100.0, 100.0, 100.0))
        .unwrap();
    let fill = Some(Fill::Solid(ed_model::doc::Color::Rgb(0x64C832)));
    let op = SlideOp::SetFill {
        slide,
        shape: id,
        fill,
    };
    let keep = e.keep_selection();
    e.edit("Fill", None, vec![op], keep).unwrap();
    let scene = e.scene(0).unwrap();
    let face = |rgb: u32| {
        let found = scene.items.iter().find_map(|i| match i {
            Item::Path {
                cmds,
                color,
                stroke: None,
            } if color.0 >> 8 == rgb => ed_render::path_bounds(cmds),
            _ => None,
        });
        let b = found.unwrap_or_else(|| panic!("nothing is {rgb:06X}"));
        [b.x, b.y, b.w, b.h].map(f32::round)
    };
    // A quarter deep: the front, the top a fifth nearer white, and the side a
    // fifth darker.
    assert_eq!(face(0x64C832), [100.0, 125.0, 75.0, 75.0]);
    assert_eq!(face(0x83D35B), [100.0, 100.0, 100.0, 25.0]);
    assert_eq!(face(0x50A028), [175.0, 100.0, 25.0, 100.0]);
}

/// As a triangle flipped upside down shows in PowerPoint: its letters stand on
/// their heads in the wide part, now at the top.
#[test]
fn text_turns_with_a_shape_flipped_upside_down() {
    let mut e = editor();
    let slide = e.current_slide().unwrap();
    let id = e
        .insert_shape(form("triangle"), boxed(100.0, 100.0, 200.0, 100.0))
        .unwrap();
    let old = e
        .presentation()
        .shape(slide, id)
        .unwrap()
        .transform
        .unwrap();
    let transform = Some(Transform {
        flip_v: true,
        ..old
    });
    let op = SlideOp::SetTransform {
        slide,
        shape: id,
        transform,
    };
    let keep = e.keep_selection();
    e.edit("Flip", None, vec![op], keep).unwrap();
    let scene = e.scene(0).unwrap();
    let b = scene.shape(id).unwrap();
    let top = b.text_affine().apply(Point::new(110.0, 120.0));
    assert!((top.x - 290.0).abs() < 0.01 && (top.y - 180.0).abs() < 0.01);
    let area = b.text.as_ref().unwrap().frame;
    // The text of a triangle is in its lower half.
    let middle = Point::new(area.x + area.w / 2.0, area.y + area.h / 2.0);
    let shown = b.text_affine().apply(middle);
    assert!(shown.y < 150.0, "{shown:?}");
}

#[test]
fn an_elbow_line_is_hit_along_its_way() {
    let mut e = editor();
    let id = e
        .insert_shape(form("bentConnector3"), boxed(100.0, 100.0, 200.0, 100.0))
        .unwrap();
    let scene = e.scene(0).unwrap();
    let b = scene.shape(id).unwrap();
    assert!(b.kind == BoxKind::Line);
    // Right to the middle, down, and on to the right.
    for (x, y, on) in [
        (150.0, 100.0, true),
        (200.0, 150.0, true),
        (250.0, 200.0, true),
        (150.0, 125.0, false),
    ] {
        assert_eq!(b.hit(Point::new(x, y), 3.0), on, "{x} {y}");
    }
}
