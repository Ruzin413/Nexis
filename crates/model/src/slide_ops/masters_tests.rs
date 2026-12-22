use super::*;
use crate::doc::{Align, Color, Emu, RichText};
use crate::history::Document;
use crate::slides::tests::{Sample, sample};

const TWO: [(PlaceholderKind, u32, [Emu; 4]); 3] = [
    (PlaceholderKind::Title, 0, [10, 10, 800, 100]),
    (PlaceholderKind::Object, 1, [10, 200, 390, 400]),
    (PlaceholderKind::Object, 2, [410, 200, 390, 400]),
];

fn holder(id: ShapeId, kind: PlaceholderKind, index: u32, text: &str) -> Shape {
    let mut s = Shape::text_box(id, Transform::default(), text);
    s.transform = None;
    s.name = format!("{} {index}", kind.name());
    s.placeholder = Some(Placeholder { kind, index });
    s
}

fn layout(p: &mut Presentation, all: &[(PlaceholderKind, u32, [Emu; 4])]) -> LayoutId {
    let master = *p.masters.keys().next().unwrap();
    let mut shapes = Vec::new();
    for (kind, index, [x, y, w, h]) in all {
        let id = p.new_shape_id();
        let mut s = holder(id, kind.clone(), *index, "Click");
        s.transform = Some(Transform::new(*x, *y, *w, *h));
        shapes.push(s);
    }
    p.add_layout(Layout {
        name: "Test".into(),
        kind: None,
        master,
        background: Background::Inherit,
        shapes,
        show_master_shapes: true,
        color_map: None,
        source: None,
    })
    .unwrap()
}

/// A slide with "Head", "left" and "right" on the layout [`TWO`].
fn two() -> (Presentation, SlideId, LayoutId) {
    let Sample { mut pres, .. } = sample();
    let two = layout(&mut pres, &TWO);
    let op = pres.add_slide(two, 0).unwrap();
    let SlideOp::InsertSlide { id, .. } = op else {
        unreachable!()
    };
    pres.apply(&op).unwrap();
    for (i, t) in ["Head", "left", "right"].into_iter().enumerate() {
        let shape = pres.slide(id).unwrap().shapes[i].id;
        pres.apply(&SlideOp::SetText {
            loc: TextLoc::shape(id, shape),
            body: Some(Box::new(TextBody::plain(t))),
        })
        .unwrap();
    }
    (pres, id, two)
}

/// Applies the operations; undoing them must bring everything back.
fn run(p: &mut Presentation, ops: Vec<SlideOp>) {
    let before = p.clone();
    let undo: Vec<SlideOp> = ops.iter().map(|op| p.apply(op).unwrap()).collect();
    let after = p.clone();
    for op in undo.iter().rev() {
        p.apply(op).unwrap();
    }
    assert_eq!(*p, before);
    for op in &ops {
        p.apply(op).unwrap();
    }
    assert_eq!(*p, after);
}

fn change(p: &mut Presentation, slide: SlideId, to: LayoutId) {
    let ops = p.layout_ops(slide, to).unwrap();
    run(p, ops);
    assert_eq!(p.slide(slide).unwrap().layout, to);
}

/// Kind, number, text and x of every shape.
fn shown(p: &Presentation, slide: SlideId) -> Vec<String> {
    let shapes = p.slide(slide).unwrap().shapes.iter();
    let one = |s: &Shape| {
        let ph = s.placeholder.as_ref().unwrap();
        let text = s.text().map(TextBody::to_plain).unwrap_or_default();
        let x = p.shape_transform(slide, s.id).map_or(-1, |t| t.x);
        format!("{}{} {text:?} at {x}", ph.kind.name(), ph.index)
    };
    shapes.map(one).collect()
}

#[test]
fn content_goes_to_the_places_of_the_new_layout() {
    let (mut p, slide, two) = two();
    let left = p.slide(slide).unwrap().shapes[1].id;
    p.apply(&SlideOp::SetTransform {
        slide,
        shape: left,
        transform: Some(Transform::new(333, 333, 50, 50)),
    })
    .unwrap();
    // As PowerPoint: a centered title, and a subtitle for the first text.
    let title = layout(
        &mut p,
        &[
            (PlaceholderKind::CenteredTitle, 0, [1, 1, 500, 100]),
            (PlaceholderKind::Subtitle, 1, [2, 200, 500, 100]),
        ],
    );
    change(&mut p, slide, title);
    let want = [
        "ctrTitle0 \"Head\" at 1",
        "subTitle1 \"left\" at 2",
        "obj2 \"right\" at 410",
    ];
    assert_eq!(shown(&p, slide), want);
    // And back, each in its place.
    change(&mut p, slide, two);
    let want = [
        "title0 \"Head\" at 10",
        "obj1 \"left\" at 10",
        "obj2 \"right\" at 410",
    ];
    assert_eq!(shown(&p, slide), want);
    assert_eq!(p.slide(slide).unwrap().shapes[1].transform, None);
}

#[test]
fn content_prefers_places_of_its_kind() {
    let (mut p, slide, _) = two();
    let comparison = layout(
        &mut p,
        &[
            (PlaceholderKind::Title, 0, [1, 0, 9, 9]),
            (PlaceholderKind::Body, 1, [2, 0, 9, 9]),
            (PlaceholderKind::Object, 2, [3, 0, 9, 9]),
            (PlaceholderKind::Body, 3, [4, 0, 9, 9]),
            (PlaceholderKind::Object, 4, [5, 0, 9, 9]),
        ],
    );
    change(&mut p, slide, comparison);
    let want = [
        "title0 \"Head\" at 1",
        "obj2 \"left\" at 3",
        "obj4 \"right\" at 5",
        "body1 \"\" at 2",
        "body3 \"\" at 4",
    ];
    assert_eq!(shown(&p, slide), want);
}

#[test]
fn empty_placeholders_go_and_content_without_a_place_stays() {
    let (mut p, slide, two) = two();
    let head = p.slide(slide).unwrap().shapes[0].id;
    p.apply(&SlideOp::SetText {
        loc: TextLoc::shape(slide, head),
        body: Some(Box::default()),
    })
    .unwrap();
    let picture = layout(&mut p, &[(PlaceholderKind::Picture, 1, [7, 7, 70, 70])]);
    change(&mut p, slide, picture);
    // The numbers that the layout uses are not theirs any more.
    let want = [
        "obj3 \"left\" at 10",
        "obj2 \"right\" at 410",
        "pic1 \"\" at 7",
    ];
    assert_eq!(shown(&p, slide), want);
    change(&mut p, slide, two);
    let texts: Vec<String> = shown(&p, slide);
    assert_eq!(texts.len(), 3);
    assert!(
        texts.contains(&"title0 \"\" at 10".to_string()),
        "{texts:?}"
    );
    // Nothing to do a second time.
    assert_eq!(p.layout_ops(slide, two).unwrap(), vec![]);
}

#[test]
fn pictures_keep_their_proportions() {
    let (mut p, slide, _) = two();
    let mut pic = Shape::new(
        p.new_shape_id(),
        "Photo",
        ShapeKind::Picture(Picture {
            media: "/ppt/media/image1.png".into(),
            crop: Crop::default(),
            clip: None,
        }),
    );
    pic.transform = Some(Transform::new(0, 0, 200, 100));
    pic.placeholder = Some(Placeholder {
        kind: PlaceholderKind::Object,
        index: 1,
    });
    let old = p.slide(slide).unwrap().shapes[1].id;
    p.apply(&SlideOp::ReplaceShapes {
        slide,
        remove: vec![old],
        insert: vec![(1, pic)],
    })
    .unwrap();
    let to = layout(&mut p, &[(PlaceholderKind::Picture, 5, [0, 0, 400, 400])]);
    change(&mut p, slide, to);
    let t = p.slide(slide).unwrap().shapes[1].transform.unwrap();
    assert_eq!((t.x, t.y, t.width, t.height), (0, 100, 400, 200));
}

#[test]
fn reset_takes_the_formatting_off_and_brings_back_what_was_deleted() {
    let (mut p, slide, two) = two();
    let shapes = &p.slide(slide).unwrap().shapes;
    let (left, right) = (shapes[1].id, shapes[2].id);
    let format = CharFormat {
        bold: Some(true),
        size: Some(80),
        color: Some(Color::Rgb(0xFF0000)),
        ..CharFormat::default()
    };
    let mut body = TextBody::plain("");
    body.paragraphs[0].text = RichText::plain("ठूलो big", format);
    body.paragraphs[0].format = SlideParaFormat {
        align: Some(Align::Center),
        level: Some(1),
        ..SlideParaFormat::default()
    };
    for op in [
        SlideOp::SetText {
            loc: TextLoc::shape(slide, left),
            body: Some(Box::new(body)),
        },
        SlideOp::SetTransform {
            slide,
            shape: left,
            transform: Some(Transform::new(5, 5, 5, 5)),
        },
        SlideOp::SetFill {
            slide,
            shape: left,
            fill: Some(Fill::Solid(Color::Rgb(0x00FF00))),
        },
        SlideOp::DeleteShape {
            slide,
            shape: right,
        },
    ] {
        p.apply(&op).unwrap();
    }
    let free = p.new_shape_id();
    let mut circle = Shape::geometry(free, Transform::new(9, 9, 9, 9), Geometry::Ellipse);
    circle.fill = Some(Fill::None);
    p.apply(&SlideOp::InsertShape {
        slide,
        index: 0,
        shape: Box::new(circle.clone()),
    })
    .unwrap();

    let ops = p.reset_ops(slide).unwrap();
    run(&mut p, ops);
    let s = p.slide(slide).unwrap();
    assert_eq!((s.layout, s.shapes.len()), (two, 4));
    // Shapes that are no placeholders are not touched.
    assert_eq!(s.shapes[0], circle);
    let x = &s.shapes[2];
    assert_eq!((x.id, x.transform, &x.fill), (left, None, &None));
    let para = &x.text().unwrap().paragraphs[0];
    assert_eq!(para.text, RichText::plain("ठूलो big", CharFormat::default()));
    assert_eq!(
        (para.format.align.clone(), para.format.level),
        (None, Some(1))
    );
    let new = s.shapes[3].placeholder.as_ref().unwrap();
    assert_eq!((&new.kind, new.index), (&PlaceholderKind::Object, 2));
    assert_eq!(p.reset_ops(slide).unwrap(), vec![]);
}
