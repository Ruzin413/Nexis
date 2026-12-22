//! Groups on the page. The places are measured in Word's PDF of
//! `groups.docx` of ed-docx, in points from the corner of the group.

use ed_model::doc::*;
use ed_render::Rect;

use super::objects_paint::each_drawn;

const PT: f32 = 0.75;

fn part(form: &str, at: [Emu; 2], size: [Emu; 2]) -> GroupPart {
    let shape = Shape {
        form: form.into(),
        width: size[0],
        height: size[1],
        placement: None,
        ..Shape::default()
    };
    GroupPart {
        x: at[0],
        y: at[1],
        object: Inline::Shape(shape),
    }
}

fn group(size: [Emu; 2], parts: Vec<GroupPart>) -> Shape {
    Shape {
        width: size[0],
        height: size[1],
        placement: None,
        group: Some(ShapeGroup {
            space: [0, 0, 3_600_000, 1_800_000],
            parts,
        }),
        ..Shape::default()
    }
}

/// The middles of the parts in points, and how they are turned.
fn middles(s: Shape, w: f32, h: f32) -> Vec<([f32; 2], f32, [bool; 2])> {
    let mut out = Vec::new();
    let frame = Rect::new(0.0, 0.0, w / PT, h / PT);
    let turn = (s.rotation as f32 / 60_000.0, s.flip);
    each_drawn(&Inline::Shape(s), frame, turn, &mut |_, f, t| {
        out.push(([(f.x + f.w / 2.0) * PT, (f.y + f.h / 2.0) * PT], t.0, t.1));
    });
    out
}

fn near(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).abs() < 0.2 && (a[1] - b[1]).abs() < 0.2
}

#[test]
fn parts_of_turned_groups_are_where_word_has_them() {
    let ellipse = part("ellipse", [0, 0], [1_600_000, 1_800_000]);
    let mut inner = group([1_800_000, 900_000], vec![ellipse]);
    inner.rotation = 1_800_000;
    let inner = GroupPart {
        x: 1_800_000,
        y: 0,
        object: Inline::Shape(inner),
    };
    let first = part("rect", [0, 0], [1_500_000, 800_000]);
    let outer = group([3_600_000, 1_800_000], vec![first, inner]);
    let found = middles(outer, 283.465, 141.732);
    // Word: the first from 0, 0 to 118.1, 62.9 and the ellipse between
    // 151.2, -15.0 and 205.8, 46.4.
    assert!(near(found[0].0, [59.05, 31.5]), "{found:?}");
    assert!(near(found[1].0, [178.5, 15.7]), "{found:?}");
    assert_eq!((found[0].1, found[1].1), (0.0, 30.0));
}

#[test]
fn a_mirrored_group_mirrors_places_and_parts() {
    let mut first = part("rightArrow", [0, 0], [1_200_000, 600_000]);
    if let Inline::Shape(s) = &mut first.object {
        s.rotation = 600_000;
    }
    let mut outer = group([3_600_000, 1_800_000], vec![first]);
    outer.flip = [true, false];
    let found = middles(outer, 300.0, 150.0);
    // A sixth of the way from the right now, turned the other way.
    assert!(near(found[0].0, [250.0, 25.0]), "{found:?}");
    assert_eq!((found[0].1, found[0].2), (-10.0, [true, false]));
}
