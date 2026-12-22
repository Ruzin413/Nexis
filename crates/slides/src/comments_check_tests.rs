use ed_model::doc::{Media, Theme};
use ed_model::slides::{
    Crop, Fill, Layout, Master, Picture, Slide, SlideCell, SlideRow, SlideSize, SlideTable,
};
use ed_text::FakeShaper;

use super::*;

/// One empty slide, white, without a title.
fn editor() -> (SlideEditor<FakeShaper>, SlideId) {
    let mut p = Presentation::new(SlideSize::WIDESCREEN);
    let master = p.add_master(Master::new(Theme::default()));
    let layout = Layout {
        name: "Blank".into(),
        kind: None,
        master,
        background: Background::Inherit,
        shapes: Vec::new(),
        show_master_shapes: true,
        color_map: None,
        source: None,
    };
    let layout = p.add_layout(layout).unwrap();
    let slide = p.push_slide(Slide::new(layout)).unwrap();
    (SlideEditor::new(FakeShaper, p), slide)
}

fn put(
    e: &mut SlideEditor<FakeShaper>,
    slide: SlideId,
    y: i64,
    shape: impl FnOnce(ShapeId, Transform) -> Shape,
) -> ShapeId {
    let id = e.deck.pres.new_shape_id();
    let t = Transform::new(914_400, y * 914_400, 1_828_800, 457_200);
    let index = e.presentation().slide(slide).unwrap().shapes.len();
    let op = SlideOp::InsertShape {
        slide,
        index,
        shape: Box::new(shape(id, t)),
    };
    e.edit("put", None, vec![op], |_, v| v.clone()).unwrap();
    id
}

fn titled(e: &mut SlideEditor<FakeShaper>, slide: SlideId, text: &str) -> ShapeId {
    put(e, slide, 0, |id, t| {
        let mut s = Shape::text_box(id, t, text);
        s.placeholder = Some(Placeholder {
            kind: PlaceholderKind::Title,
            index: 0,
        });
        s
    })
}

fn kinds(e: &SlideEditor<FakeShaper>) -> Vec<IssueKind> {
    check(e.presentation())
        .into_iter()
        .map(|i| i.kind)
        .collect()
}

/// Puts every issue right and says how many there were.
fn fix_all(e: &mut SlideEditor<FakeShaper>) -> usize {
    let all = check(e.presentation());
    for i in &all {
        e.fix_issue(i).unwrap();
    }
    all.len()
}

#[test]
fn contrast_is_that_of_wcag() {
    // Published ratios: black on white 21, #767676 the lightest grey that
    // passes on white (4.54), #777777 just fails (4.48).
    assert!((contrast(0, 0xFFFFFF) - 21.0).abs() < 0.01);
    assert!((contrast(0x767676, 0xFFFFFF) - 4.54).abs() < 0.01);
    assert!((contrast(0xFFFFFF, 0x777777) - 4.48).abs() < 0.01);
    assert_eq!(contrast(0x123456, 0x123456), 1.0);
}

#[test]
fn a_missing_title_is_added_and_typed() {
    let (mut e, slide) = editor();
    let issues = check(e.presentation());
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].kind, IssueKind::NoTitle);
    e.fix_issue(&issues[0]).unwrap();
    e.type_text("Plan").unwrap();
    assert_eq!(
        e.presentation().slide(slide).unwrap().title().unwrap(),
        "Plan"
    );
    assert!(kinds(&e).is_empty());
    // Emptied again, the same place is used.
    e.select_all_text();
    e.delete_text_selection("Delete").unwrap();
    let issues = check(e.presentation());
    e.fix_issue(&issues[0]).unwrap();
    e.type_text("योजना").unwrap();
    assert_eq!(e.presentation().slide(slide).unwrap().shapes.len(), 1);
    assert!(kinds(&e).is_empty());
}

#[test]
fn titles_used_twice_get_numbers() {
    let (mut e, slide) = editor();
    titled(&mut e, slide, "Sales");
    e.duplicate_slide().unwrap();
    e.duplicate_slide().unwrap();
    assert_eq!(kinds(&e), vec![IssueKind::SameTitle("Sales".into()); 2]);
    assert_eq!(fix_all(&mut e), 2);
    let p = e.presentation();
    let titles: Vec<_> = p
        .slide_ids()
        .iter()
        .map(|s| p.slide(*s).unwrap().title().unwrap())
        .collect();
    assert_eq!(titles, ["Sales", "Sales (2)", "Sales (3)"]);
    assert!(kinds(&e).is_empty());
}

#[test]
fn pictures_need_a_description() {
    let (mut e, slide) = editor();
    titled(&mut e, slide, "Map");
    let key = "/ppt/media/a.png";
    e.deck.pres.media.insert(
        key.into(),
        Media {
            content_type: "image/png".into(),
            bytes: vec![0u8].into(),
        },
    );
    let picture = |id, t| {
        let kind = ShapeKind::Picture(Picture {
            media: key.into(),
            crop: Crop::default(),
            clip: None,
        });
        let mut s = Shape::new(id, "Picture", kind);
        s.transform = Some(t);
        s
    };
    let id = put(&mut e, slide, 2, picture);
    let decorative = put(&mut e, slide, 4, |id, t| Shape {
        origin: Some(r#"<p:pic><adec:decorative xmlns:adec="x" val="1"/></p:pic>"#.into()),
        ..picture(id, t)
    });
    let issues = check(e.presentation());
    assert_eq!(issues.len(), 1, "{issues:?} {decorative:?}");
    assert_eq!(
        (issues[0].shape, &issues[0].kind),
        (Some(id), &IssueKind::NoDescription)
    );
    e.show_issue(&issues[0]);
    assert_eq!(e.description(), Some(""));
    e.describe("  नेपालको नक्सा ").unwrap();
    assert_eq!(e.description(), Some("नेपालको नक्सा"));
    assert!(kinds(&e).is_empty());
}

#[test]
fn text_that_is_hard_to_read_gets_another_colour() {
    let (mut e, slide) = editor();
    titled(&mut e, slide, "Title");
    let colored = |ink: u32| {
        move |id, t| {
            let mut s = Shape::text_box(id, t, "words");
            if let ShapeKind::Auto(a) = &mut s.kind {
                let p = &mut a.text.as_mut().unwrap().paragraphs[0];
                p.text.spans[0].format.color = Some(Color::Rgb(ink));
            }
            s
        }
    };
    // Grey on white, on the slide itself.
    let grey = put(&mut e, slide, 1, colored(0xBBBBBB));
    // Navy on dark blue, by the shape's own fill.
    let navy = put(&mut e, slide, 2, |id, t| Shape {
        fill: Some(Fill::Solid(Color::Rgb(0x1F3864))),
        ..colored(0x000040)(id, t)
    });
    // White on a dark box below it does well.
    put(&mut e, slide, 3, |id, t| Shape {
        fill: Some(Fill::Solid(Color::Rgb(0))),
        ..Shape::geometry(id, t, ed_model::slides::Geometry::Rect)
    });
    put(&mut e, slide, 3, colored(0xFFFFFF));
    let issues = check(e.presentation());
    let shapes: Vec<_> = issues.iter().map(|i| i.shape.unwrap()).collect();
    assert_eq!(shapes, [grey, navy], "{issues:?}");
    fix_all(&mut e);
    assert!(kinds(&e).is_empty());
    let ink = |id| {
        let at = TextLoc::shape(slide, id).at(0, 1);
        e.presentation().char_format(at).unwrap().color
    };
    assert_eq!((ink(grey), ink(navy)), (Some(0), Some(0xFFFFFF)));
}

#[test]
fn the_reading_order_goes_down_the_slide() {
    let (mut e, slide) = editor();
    let text = |id, t| Shape::text_box(id, t, "text");
    let low = put(&mut e, slide, 5, text);
    let high = put(&mut e, slide, 2, text);
    let title = titled(&mut e, slide, "Title");
    // On top of `low`: it must stay after it.
    let label = put(&mut e, slide, 5, text);
    assert_eq!(kinds(&e), [IssueKind::ReadingOrder]);
    fix_all(&mut e);
    let ids: Vec<_> = e
        .presentation()
        .slide(slide)
        .unwrap()
        .shapes
        .iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(ids, [title, high, low, label]);
    assert!(kinds(&e).is_empty());
}

#[test]
fn tables_need_a_header_row() {
    let (mut e, slide) = editor();
    titled(&mut e, slide, "Title");
    put(&mut e, slide, 2, |id, t| {
        let cell = SlideCell::new("");
        let row = SlideRow {
            height: 457_200,
            cells: vec![cell],
        };
        let table = SlideTable {
            columns: vec![1_828_800],
            rows: vec![row.clone(), row],
            style: None,
            options: Vec::new(),
        };
        let mut s = Shape::new(id, "Table", ShapeKind::Table(table));
        s.transform = Some(t);
        s
    });
    assert_eq!(kinds(&e), [IssueKind::NoHeaderRow]);
    fix_all(&mut e);
    assert!(kinds(&e).is_empty());
}

/// The time for 200 slides; run with `--include-ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn speed_of_200_slides() {
    let (mut e, slide) = editor();
    titled(&mut e, slide, "Title");
    for i in 0..19 {
        put(&mut e, slide, i % 6, |id, t| {
            Shape::text_box(id, t, "some words\nin two lines")
        });
    }
    for _ in 1..200 {
        e.duplicate_slide().unwrap();
    }
    let start = std::time::Instant::now();
    let n = check(e.presentation()).len();
    println!(
        "200 slides of 20 shapes: {n} issues in {:?}",
        start.elapsed()
    );
}
