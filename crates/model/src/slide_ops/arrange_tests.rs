//! Notes, fills, shadows, transitions, links, grouping and arranging.

use super::*;
use crate::doc::Color;
use crate::history::Document;
use crate::slides::tests::{Sample, sample};

const DEG: i32 = 60_000;

/// Applies `op` and checks that its inverse restores and redoing repeats.
fn exact(pres: &mut Presentation, op: &SlideOp) {
    let before = pres.clone();
    let inverse = pres.apply(op).unwrap();
    let after = pres.clone();
    let redo = pres.apply(&inverse).unwrap();
    assert_eq!(*pres, before, "{op:?}");
    pres.apply(&redo).unwrap();
    assert_eq!(*pres, after, "{op:?}");
}

fn add(pres: &mut Presentation, slide: SlideId, t: Transform) -> ShapeId {
    let id = pres.new_shape_id();
    let index = pres.slide(slide).unwrap().shapes.len();
    pres.apply(&SlideOp::InsertShape {
        slide,
        index,
        shape: Box::new(Shape::geometry(id, t, Geometry::Ellipse)),
    })
    .unwrap();
    id
}

/// Position, size and rotation in degrees.
type Place = (Emu, Emu, Emu, Emu, i32);

fn at(pres: &Presentation, slide: SlideId, shape: ShapeId) -> Place {
    let t = pres.shape(slide, shape).unwrap().transform.unwrap();
    (t.x, t.y, t.width, t.height, t.rotation / DEG)
}

#[test]
fn notes_transitions_and_links_have_inverses() {
    let Sample {
        mut pres,
        slide,
        title,
        ..
    } = sample();
    let notes = SlideOp::SetNotes {
        slide,
        notes: Some("Say hello\nनमस्ते भन्नुहोस्".into()),
    };
    assert_eq!(pres.targets(&notes), vec![SlideTarget::Slide(slide)]);
    exact(&mut pres, &notes);
    assert_eq!(
        pres.apply(&SlideOp::SetNotes {
            slide,
            notes: Some("a\u{1}".into())
        }),
        Err(SlideError::BadChar('\u{1}'))
    );
    exact(
        &mut pres,
        &SlideOp::SetTransition {
            slide,
            transition: Some(Transition {
                after: Some(5000),
                ..Transition::new(TransitionKind::Push(MoveDirection::Up))
            }),
        },
    );
    let link = |target| SlideOp::SetLink {
        slide,
        shape: title,
        link: Some(ShapeLink::new(target)),
    };
    let jump = link(LinkTarget::Slide(slide));
    assert_eq!(pres.targets(&jump), vec![SlideTarget::Shape(slide, title)]);
    exact(&mut pres, &jump);
    assert_eq!(
        pres.apply(&link(LinkTarget::Url(" ".into()))),
        Err(SlideError::BadLink)
    );
    // Text links carry the same targets.
    for t in [
        LinkTarget::Url("https://example.com/नेपाल".into()),
        LinkTarget::Slide(SlideId(42)),
        LinkTarget::NextSlide,
        LinkTarget::EndShow,
    ] {
        assert_eq!(LinkTarget::of_text(&t.text_link().unwrap()), Some(t));
    }
}

#[test]
fn gradients_pictures_and_shadows() {
    let Sample {
        mut pres,
        slide,
        text_box,
        chart,
        ..
    } = sample();
    let gradient = FillDetail::gradient(
        Color::Rgb(0xFF0000),
        Color::Rgb(0x0000FF),
        GradientShape::Linear { angle: 90 * DEG },
    );
    let picture = FillDetail::picture("/ppt/media/image1.png");
    exact(
        &mut pres,
        &SlideOp::fill_shape(slide, text_box, gradient.clone()),
    );
    assert_eq!(pres.shape_fill_detail(slide, text_box), Some(&gradient));
    // Setting a colour drops the gradient, and undo brings it back.
    exact(
        &mut pres,
        &SlideOp::SetFill {
            slide,
            shape: text_box,
            fill: Some(Fill::Solid(Color::Rgb(1))),
        },
    );
    assert_eq!(pres.shape_fill_detail(slide, text_box), None);
    exact(&mut pres, &SlideOp::fill_background(slide, picture.clone()));
    assert_eq!(pres.background_detail(slide), Some(&picture));
    exact(
        &mut pres,
        &SlideOp::SetBackground {
            slide,
            background: Background::Inherit,
        },
    );
    assert_eq!(pres.background_detail(slide), None);
    // From the layout, then the master.
    let layout = pres.slide(slide).unwrap().layout;
    let master = pres.layouts[&layout].master;
    let m = pres.masters.get_mut(&master).unwrap();
    m.background = Background::Other("<p:bg/>".into());
    m.background_detail = Some(gradient.clone());
    assert_eq!(pres.background_detail(slide), Some(&gradient));
    pres.layouts.get_mut(&layout).unwrap().background = Background::Other("<p:bg/>".into());
    pres.layout_backgrounds.insert(layout, picture.clone());
    assert_eq!(pres.background_detail(slide), Some(&picture));

    let before = pres.clone();
    let bad = [
        SlideOp::fill_shape(slide, text_box, FillDetail::picture("/none.png")),
        SlideOp::fill_shape(slide, chart, picture),
        SlideOp::fill_background(
            slide,
            FillDetail::Gradient(Gradient {
                stops: vec![GradientStop::new(0, Color::Rgb(0))],
                shape: GradientShape::Circle,
            }),
        ),
        SlideOp::SetFillDetail {
            slide,
            shape: text_box,
            fill: Some(Fill::None),
            detail: Some(gradient),
        },
    ];
    for op in &bad {
        assert!(pres.apply(op).is_err(), "{op:?}");
    }
    assert_eq!(pres, before);

    let on = ShadowSetting::On(Shadow::default());
    for shadow in [Some(on), Some(ShadowSetting::Off), None] {
        exact(
            &mut pres,
            &SlideOp::SetShadow {
                slide,
                shape: text_box,
                shadow: shadow.clone(),
            },
        );
        let shown = matches!(shadow, Some(ShadowSetting::On(_)));
        assert_eq!(pres.shape_shadow(slide, text_box).is_some(), shown);
    }
}

#[test]
fn grouping_keeps_places_and_order() {
    let Sample {
        mut pres,
        slide,
        title,
        table,
        text_box,
        picture,
        ..
    } = sample();
    let a = add(&mut pres, slide, Transform::new(1000, 1000, 200, 100));
    let b = add(&mut pres, slide, Transform::new(1400, 1300, 100, 300));
    let before = pres.clone();
    // Picked out of order, with others between.
    let op = pres.group_shapes(slide, &[b, text_box, a]).unwrap();
    let targets = pres.targets(&op);
    assert!(targets.contains(&SlideTarget::ShapeOrder(slide)));
    assert!(targets.contains(&SlideTarget::Shape(slide, a)));
    exact(&mut pres, &op);
    let s = pres.slide(slide).unwrap();
    let group = s.shapes.last().unwrap();
    assert_eq!(
        group.transform,
        Some(Transform::new(100, 200, 3_000_000, 400_000))
    );
    let inside: Vec<ShapeId> = group
        .group
        .as_ref()
        .unwrap()
        .shapes
        .iter()
        .map(|x| x.id)
        .collect();
    assert_eq!(inside, [text_box, a, b]);
    // Text inside is still editable.
    let group = group.id;
    exact(
        &mut pres,
        &SlideOp::InsertText {
            at: TextLoc::shape(slide, text_box).at(0, 0),
            text: RichText::plain("नयाँ ", CharFormat::default()),
        },
    );
    let op = pres.ungroup_shape(slide, group).unwrap();
    exact(&mut pres, &op);
    for id in [a, b, text_box, picture] {
        assert_eq!(
            pres.shape(slide, id).unwrap().transform,
            before.shape(slide, id).unwrap().transform
        );
    }
    assert_eq!(
        pres.group_shapes(slide, &[title, a]),
        Err(SlideError::NotEditable(title))
    );
    assert_eq!(
        pres.group_shapes(slide, &[table, a]),
        Err(SlideError::NotEditable(table))
    );
    assert_eq!(
        pres.group_shapes(slide, &[a, a]),
        Err(SlideError::TooFew(1))
    );
    assert_eq!(
        pres.ungroup_shape(slide, a),
        Err(SlideError::NotEditable(a))
    );
}

/// Worked out by hand from the group's box 1000,1000 200x100, with one
/// child filling its left half.
#[test]
fn ungrouping_turned_flipped_and_stretched_groups() {
    let cases: [(Transform, Transform, Place, (bool, bool)); 6] = [
        // A quarter turn clockwise: the left half becomes the top half.
        (
            Transform {
                rotation: 90 * DEG,
                ..Transform::new(1000, 1000, 200, 100)
            },
            Transform::new(0, 0, 100, 100),
            (1050, 950, 100, 100, 90),
            (false, false),
        ),
        // Flipped, the left half is the right one, and turns run backwards.
        (
            Transform {
                flip_h: true,
                ..Transform::new(1000, 1000, 200, 100)
            },
            Transform {
                rotation: 30 * DEG,
                ..Transform::new(0, 0, 100, 100)
            },
            (1100, 1000, 100, 100, 330),
            (true, false),
        ),
        (
            Transform {
                flip_h: true,
                flip_v: true,
                ..Transform::new(1000, 1000, 200, 100)
            },
            Transform {
                rotation: 30 * DEG,
                ..Transform::new(0, 0, 100, 100)
            },
            (1100, 1000, 100, 100, 30),
            (true, true),
        ),
        // Twice as wide and three times as high.
        (
            Transform::new(1000, 1000, 400, 300),
            Transform::new(0, 0, 100, 100),
            (1000, 1000, 200, 300, 0),
            (false, false),
        ),
        // On its side, the child's width runs along the group's height. Its
        // box 0,25 100x50 shows as 25,0 50x100, which stretches to 50,0
        // 100x300; upright about the same centre that is -50,100 300x100.
        (
            Transform::new(1000, 1000, 400, 300),
            Transform {
                rotation: 90 * DEG,
                ..Transform::new(0, 25, 100, 50)
            },
            (950, 1100, 300, 100, 90),
            (false, false),
        ),
        // A turned child in a turned group.
        (
            Transform {
                rotation: 180 * DEG,
                ..Transform::new(1000, 1000, 200, 100)
            },
            Transform {
                rotation: 270 * DEG,
                ..Transform::new(0, 0, 100, 100)
            },
            (1100, 1000, 100, 100, 90),
            (false, false),
        ),
    ];
    for (outer, child, want, flips) in cases {
        let Sample {
            mut pres, slide, ..
        } = sample();
        let a = add(&mut pres, slide, child);
        let b = add(&mut pres, slide, Transform::new(100, 0, 100, 100));
        let op = pres.group_shapes(slide, &[a, b]).unwrap();
        pres.apply(&op).unwrap();
        let s = &pres.slide(slide).unwrap().shapes;
        let group = s.last().unwrap().id;
        let mut grouped = s.last().unwrap().clone();
        let g = grouped.group.as_mut().unwrap();
        (g.x, g.y, g.width, g.height) = (0, 0, 200, 100);
        grouped.transform = Some(outer);
        let op = SlideOp::ReplaceShapes {
            slide,
            remove: vec![group],
            insert: vec![(0, grouped)],
        };
        exact(&mut pres, &op);
        let op = pres.ungroup_shape(slide, group).unwrap();
        exact(&mut pres, &op);
        assert_eq!(at(&pres, slide, a), want, "{outer:?} {child:?}");
        let t = pres.shape(slide, a).unwrap().transform.unwrap();
        assert_eq!((t.flip_h, t.flip_v), flips);
    }
}

#[test]
fn copied_and_nested_groups() {
    let Sample {
        mut pres, slide, ..
    } = sample();
    let a = add(&mut pres, slide, Transform::new(0, 0, 100, 100));
    let b = add(&mut pres, slide, Transform::new(300, 0, 100, 100));
    let c = add(&mut pres, slide, Transform::new(600, 0, 100, 100));
    let op = pres.group_shapes(slide, &[a, b]).unwrap();
    pres.apply(&op).unwrap();
    let inner = pres.slide(slide).unwrap().shapes.iter().rev().nth(1);
    let inner = inner.unwrap().clone();
    assert!(inner.group.is_some());
    let op = pres.group_shapes(slide, &[c, inner.id]).unwrap();
    pres.apply(&op).unwrap();
    let outer = pres.slide(slide).unwrap().shapes.last().unwrap().clone();
    let flat: Vec<(ShapeId, Emu)> = outer
        .flattened()
        .iter()
        .map(|s| (s.id, s.transform.unwrap().x))
        .collect();
    assert_eq!(flat, [(a, 0), (b, 300), (c, 600)]);
    // A copy that kept the inner ids comes apart with new ones.
    let mut copy = outer.clone();
    copy.id = pres.new_shape_id();
    let index = pres.slide(slide).unwrap().shapes.len();
    let copy_id = copy.id;
    pres.apply(&SlideOp::InsertShape {
        slide,
        index,
        shape: Box::new(copy),
    })
    .unwrap();
    for id in [outer.id, copy_id] {
        let op = pres.ungroup_shape(slide, id).unwrap();
        exact(&mut pres, &op);
    }
    // A duplicated slide shares no ids with the original.
    let op = pres.duplicate_slide(slide).unwrap();
    pres.apply(&op).unwrap();
    let ids = |s: SlideId| {
        let mut v = Vec::new();
        for x in &pres.slide(s).unwrap().shapes {
            x.visit(&mut |y| v.push(y.id));
        }
        v
    };
    let copy = ids(pres.slide_ids()[1]);
    assert!(ids(slide).iter().all(|x| !copy.contains(x)));
}

#[test]
fn aligning_and_distributing() {
    let Sample {
        mut pres, slide, ..
    } = sample();
    let a = add(&mut pres, slide, Transform::new(100, 0, 100, 100));
    let b = add(&mut pres, slide, Transform::new(250, 40, 50, 20));
    // Turned a quarter: it shows as 650,-50 100x200.
    let c = add(
        &mut pres,
        slide,
        Transform {
            rotation: 90 * DEG,
            ..Transform::new(600, 0, 200, 100)
        },
    );
    let all = [c, a, b];
    let xy = |ops: Vec<SlideOp>| -> Vec<(ShapeId, Emu, Emu)> {
        let mut p = pres.clone();
        for op in &ops {
            exact(&mut p, op);
        }
        [a, b, c]
            .iter()
            .map(|id| (*id, at(&p, slide, *id).0, at(&p, slide, *id).1))
            .collect()
    };
    let align = |how, within| xy(pres.align_shapes(slide, &all, how, within).unwrap());
    use AlignShapes::*;
    use ArrangeIn::*;
    assert_eq!(
        align(Left, Selection),
        [(a, 100, 0), (b, 100, 40), (c, 50, 0)]
    );
    assert_eq!(
        align(Right, Selection),
        [(a, 650, 0), (b, 700, 40), (c, 600, 0)]
    );
    assert_eq!(
        align(Middle, Selection),
        [(a, 100, 0), (b, 250, 40), (c, 600, 0)]
    );
    assert_eq!(
        align(Bottom, Selection),
        [(a, 100, 50), (b, 250, 130), (c, 600, 0)]
    );
    assert_eq!(
        align(Center, Slide),
        [(a, 6_095_950, 0), (b, 6_095_975, 40), (c, 6_095_900, 0)]
    );
    // 650 wide less 100 + 50 + 100 leaves two gaps of 200.
    let ops = pres
        .distribute_shapes(slide, &all, Axis::Horizontal, Selection)
        .unwrap();
    assert_eq!(xy(ops), [(a, 100, 0), (b, 400, 40), (c, 600, 0)]);
    let ops = pres
        .distribute_shapes(slide, &[a, b], Axis::Vertical, Slide)
        .unwrap();
    assert_eq!(xy(ops), [(a, 100, 0), (b, 250, 6_857_980), (c, 600, 0)]);
    assert_eq!(
        pres.distribute_shapes(slide, &[a, b, a], Axis::Vertical, Selection),
        Err(SlideError::TooFew(2))
    );
}

/// Two ellipses in a group: (100, 100, 200, 100) and (500, 300, 100, 200).
fn grouped() -> (Presentation, SlideId, ShapeId, ShapeId, ShapeId) {
    let Sample {
        mut pres, slide, ..
    } = sample();
    let a = add(&mut pres, slide, Transform::new(100, 100, 200, 100));
    let b = add(&mut pres, slide, Transform::new(500, 300, 100, 200));
    let op = pres.group_shapes(slide, &[a, b]).unwrap();
    pres.apply(&op).unwrap();
    let group = pres.slide(slide).unwrap().outermost(a).unwrap().id;
    (pres, slide, group, a, b)
}

#[test]
fn a_shape_in_a_group_is_moved_where_asked_and_the_group_fits_it() {
    let (mut pres, slide, group, a, b) = grouped();
    let to = Transform::new(0, 100, 200, 100);
    let ops = pres.place_shapes(slide, &[(a, to)]).unwrap();
    assert_eq!(ops.len(), 1);
    exact(&mut pres, &ops[0]);
    assert_eq!(pres.placed_transform(slide, a), Some(to));
    assert_eq!(
        pres.placed_transform(slide, b),
        Some(Transform::new(500, 300, 100, 200))
    );
    assert_eq!(at(&pres, slide, group), (0, 100, 600, 400, 0));
}

#[test]
fn moving_inside_a_turned_mirrored_and_stretched_group_keeps_the_others() {
    let (mut pres, slide, group, a, b) = grouped();
    // Big numbers, so rounding to whole units does not show.
    let turned = Transform {
        rotation: 90 * DEG,
        flip_h: true,
        ..Transform::new(1_000_000, 2_000_000, 4_000_000, 1_000_000)
    };
    pres.apply(&SlideOp::SetTransform {
        slide,
        shape: group,
        transform: Some(turned),
    })
    .unwrap();
    let before = pres.placed_transform(slide, b).unwrap();
    let mut to = pres.placed_transform(slide, a).unwrap();
    to.x += 700_000;
    to.y -= 300_000;
    let ops = pres.place_shapes(slide, &[(a, to)]).unwrap();
    exact(&mut pres, &ops[0]);
    // A unit of the group's own space is up to 8,000 on the slide.
    let close = |p: Transform, q: Transform| {
        [p.x - q.x, p.y - q.y, p.width - q.width, p.height - q.height]
            .iter()
            .all(|d| d.abs() <= 16_000)
            && (p.rotation, p.flip_h, p.flip_v) == (q.rotation, q.flip_h, q.flip_v)
    };
    let a_now = pres.placed_transform(slide, a).unwrap();
    let b_now = pres.placed_transform(slide, b).unwrap();
    assert!(close(a_now, to), "{a_now:?} {to:?}");
    assert!(close(b_now, before), "{b_now:?} {before:?}");
}

#[test]
fn deleting_from_a_group_leaves_the_rest_in_place() {
    let (mut pres, slide, group, a, b) = grouped();
    let ops = pres.delete_shapes(slide, &[a]).unwrap();
    exact(&mut pres, &ops[0]);
    // One shape is left, so there is no group any more.
    assert!(pres.shape(slide, group).is_none());
    assert_eq!(at(&pres, slide, b), (500, 300, 100, 200, 0));
    assert!(pres.slide(slide).unwrap().shape(b).is_some());

    let (mut pres, slide, group, a, b) = grouped();
    for op in pres.delete_shapes(slide, &[a, b]).unwrap() {
        exact(&mut pres, &op);
    }
    assert!(pres.shape(slide, group).is_none() && pres.shape(slide, b).is_none());
}
