//! Layout against values read from the test files' own XML.

use ed_model::history::Document;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{Geometry, Presentation, Shape, ShapeKind, SlideId, TextLoc, Transform};
use ed_render::{Item, Point};
use ed_text::{FakeShaper, TextShaper};

use crate::{BoxKind, Renderer};

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../pptx/tests/data/");

fn open(name: &str) -> Presentation {
    let bytes = std::fs::read(format!("{DATA}{name}")).unwrap();
    ed_pptx::open(&bytes).unwrap().0
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn slide(p: &Presentation, i: usize) -> SlideId {
    p.slide_ids()[i]
}

#[test]
fn placeholders_take_the_masters_place() {
    // Slide 2's title and body set no position; its layout sets none
    // either, so they sit where the master's placeholders are:
    // title off (838200, 365125) ext (10515600, 1325563),
    // body off (838200, 1825625) ext (10515600, 4351338).
    let p = open("powerpoint.pptx");
    let mut r = Renderer::new(FakeShaper);
    let scene = r.scene(&p, slide(&p, 1)).unwrap();
    assert!(near(scene.width, 1280.0) && near(scene.height, 720.0));
    let title = &scene.shapes[0];
    let f = title.frame;
    assert!(near(f.x, 88.0) && near(f.y, 38.333_33), "{f:?}");
    assert!(near(f.w, 1104.0) && near(f.h, 139.166_9), "{f:?}");
    let body = &scene.shapes[1];
    let f = body.frame;
    assert!(near(f.x, 88.0) && near(f.y, 191.666_67), "{f:?}");
    assert!(near(f.w, 1104.0) && near(f.h, 456.833_5), "{f:?}");
}

#[test]
fn text_is_inset_indented_and_bulleted_by_level() {
    // Insets are 91440 EMU (9.6 px) left and 45720 EMU (4.8 px) top.
    // Level 1: marL 228600 indent -228600, so the bullet at 0 px and the
    // text at 24 px; level 2: marL 685800, so the bullet at 48 px and the
    // text at 72 px.
    let p = open("powerpoint.pptx");
    let mut r = Renderer::new(TextShaper::bundled().unwrap());
    let scene = r.scene(&p, slide(&p, 1)).unwrap();
    let tb = scene.shapes[1].text.as_ref().unwrap();
    assert!(near(tb.inner.x, 97.6) && near(tb.inner.y, 196.466_67));
    let first = &tb.paras[0];
    let second = &tb.paras[1];
    assert!(near(
        first.x + first.layout.line_x(&first.text, 0, 0),
        121.6
    ));
    assert!(near(first.x + first.layout.label_x(), 97.6));
    assert!(near(
        second.x + second.layout.line_x(&second.text, 0, 0),
        169.6
    ));
    assert!(near(second.x + second.layout.label_x(), 145.6));
    // Top anchored: the first line starts at the top inset.
    assert!(near(first.y, tb.inner.y));
    // 28 pt and 24 pt text at 90% spacing; the second paragraph has 5 pt
    // (6.67 px) before it.
    let gap = second.y + second.layout.lines[0].top - (first.y + first.layout.height);
    assert!(near(gap, 5.0 * 96.0 / 72.0), "{gap}");
    assert_eq!(
        first.layout.label.as_ref().map(|l| l.shaped.glyphs.len()),
        Some(1)
    );
    // Text size: 28 pt is 37.33 px.
    assert!(
        first.layout.lines[0]
            .glyphs
            .iter()
            .all(|g| near(g.size, 28.0 * 96.0 / 72.0))
    );
}

#[test]
fn titles_are_anchored_in_the_middle() {
    let p = open("powerpoint.pptx");
    let mut r = Renderer::new(TextShaper::bundled().unwrap());
    let scene = r.scene(&p, slide(&p, 1)).unwrap();
    let tb = scene.shapes[0].text.as_ref().unwrap();
    let mid = tb.paras[0].y + tb.height / 2.0;
    assert!(near(mid, tb.inner.y + tb.inner.h / 2.0), "{mid}");
}

#[test]
fn shapes_pictures_and_tables_are_drawn() {
    // Slide 3: a rectangle at (508000, 508000) 1270000 square, an ellipse
    // at (6350000, 508000), a picture and a table.
    let p = open("powerpoint.pptx");
    let mut r = Renderer::new(FakeShaper);
    let s = slide(&p, 2);
    let scene = r.scene(&p, s).unwrap();
    let kinds: Vec<BoxKind> = scene.shapes.iter().map(|b| b.kind).collect();
    assert!(kinds.contains(&BoxKind::Picture), "{kinds:?}");
    assert!(kinds.contains(&BoxKind::Table), "{kinds:?}");
    let rect = scene
        .shapes
        .iter()
        .find(|b| near(b.frame.x, 53.333_33) && near(b.frame.y, 53.333_33))
        .unwrap();
    assert!(near(rect.frame.w, 133.333_33));
    let pictures = scene
        .items
        .iter()
        .filter(|i| matches!(i, Item::ClippedImage { .. }))
        .count();
    assert_eq!(pictures, 1);
    let table = scene
        .shapes
        .iter()
        .find(|b| b.kind == BoxKind::Table)
        .unwrap();
    assert!(!table.cells.is_empty());
    let texts: Vec<&str> = table
        .cells
        .iter()
        .flat_map(|c| c.paras.iter().map(|p| p.text.as_str()))
        .collect();
    assert!(texts.contains(&"a1"), "{texts:?}");
    // The ellipse is a filled path.
    assert!(
        scene
            .items
            .iter()
            .any(|i| matches!(i, Item::Path { stroke: None, .. }))
    );
}

#[test]
fn every_slide_of_both_files_lays_out() {
    for name in ["powerpoint.pptx", "python-pptx.pptx"] {
        let p = open(name);
        let mut r = Renderer::new(TextShaper::bundled().unwrap());
        for &id in p.slide_ids() {
            let scene = r.scene(&p, id).unwrap();
            assert!(!scene.items.is_empty(), "{name}");
            for b in &scene.shapes {
                assert!(b.frame.w.is_finite() && b.frame.h.is_finite());
            }
        }
    }
}

#[test]
fn only_the_changed_slide_is_laid_out_again() {
    let mut p = open("powerpoint.pptx");
    let mut r = Renderer::new(FakeShaper);
    for &id in p.slide_ids() {
        r.scene(&p, id);
    }
    let n = p.slide_ids().len() as u64;
    assert_eq!(r.laid_out(), n);
    for &id in p.slide_ids() {
        r.scene(&p, id);
    }
    assert_eq!(r.laid_out(), n, "nothing changed");
    let s = slide(&p, 1);
    let shape = p.slide(s).unwrap().shapes[0].id;
    p.apply(&SlideOp::InsertText {
        at: TextLoc::shape(s, shape).at(0, 0),
        text: ed_model::doc::RichText::plain("New ", Default::default()),
    })
    .unwrap();
    for &id in p.slide_ids() {
        r.scene(&p, id);
    }
    assert_eq!(r.laid_out(), n + 1);
    let scene = r.scene(&p, s).unwrap();
    assert!(
        scene.shapes[0].text.as_ref().unwrap().paras[0]
            .text
            .starts_with("New ")
    );
}

#[test]
fn display_lists_scale_and_move() {
    let p = open("powerpoint.pptx");
    let mut r = Renderer::new(FakeShaper);
    let s = slide(&p, 0);
    let list = r.display_list(&p, s, 0.25, Point::new(10.0, 20.0), false, None);
    let Item::Rect { rect, .. } = &list.items[0] else {
        panic!("the background comes first")
    };
    assert!(near(rect.x, 10.0) && near(rect.y, 20.0));
    assert!(near(rect.w, 320.0) && near(rect.h, 180.0));
}

#[test]
fn empty_placeholders_prompt_only_while_editing() {
    let (mut p, _) = ed_pptx::blank().unwrap();
    let layout = *p.layouts.keys().next().unwrap();
    let op = p.add_slide(layout, 1).unwrap();
    p.apply(&op).unwrap();
    let s = slide(&p, 1);
    let mut r = Renderer::new(TextShaper::bundled().unwrap());
    let scene = r.scene(&p, s).unwrap();
    assert!(scene.shapes.iter().any(|b| b.empty_placeholder));
    assert!(!scene.prompts.is_empty());
    let bare = r.display_list(&p, s, 1.0, Point::default(), false, None);
    let editing = r.display_list(&p, s, 1.0, Point::default(), true, None);
    assert!(editing.items.len() > bare.items.len());
}

#[test]
fn turned_shapes_turn_their_drawing() {
    let (mut p, _) = ed_pptx::blank().unwrap();
    let s = slide(&p, 0);
    let id = p.new_shape_id();
    let mut shape = Shape::geometry(
        id,
        Transform {
            rotation: 90 * 60_000,
            ..Transform::new(952_500, 952_500, 1_905_000, 952_500)
        },
        Geometry::Ellipse,
    );
    shape.fill = Some(ed_model::slides::Fill::Solid(ed_model::doc::Color::Rgb(
        0xFF0000,
    )));
    p.apply(&SlideOp::InsertShape {
        slide: s,
        index: 0,
        shape: Box::new(shape),
    })
    .unwrap();
    let mut r = Renderer::new(FakeShaper);
    let scene = r.scene(&p, s).unwrap();
    let turned = scene.items.iter().find_map(|i| match i {
        Item::Rotated {
            degrees, center, ..
        } => Some((*degrees, *center)),
        _ => None,
    });
    // 100 x 200 px... the box is 200 x 100 px at (100, 100).
    assert_eq!(turned, Some((90.0, Point::new(200.0, 150.0))));
    let b = scene.shape(id).unwrap();
    // Turned upright, the box covers 150..250 across and 50..250 down.
    assert!(b.hit(Point::new(200.0, 60.0), 0.0));
    assert!(!b.hit(Point::new(110.0, 150.0), 0.0));
}

#[test]
fn pictures_are_cropped() {
    let (mut p, _) = ed_pptx::blank().unwrap();
    let s = slide(&p, 0);
    p.media.insert(
        "m".into(),
        ed_model::doc::Media {
            content_type: "image/png".into(),
            bytes: std::sync::Arc::from(&b"x"[..]),
        },
    );
    let id = p.new_shape_id();
    let mut shape = Shape::new(
        id,
        "Picture",
        ShapeKind::Picture(ed_model::slides::Picture {
            media: "m".into(),
            crop: ed_model::slides::Crop {
                left: 25_000,
                top: 0,
                right: 25_000,
                bottom: 50_000,
            },
            clip: None,
        }),
    );
    shape.transform = Some(Transform::new(0, 0, 952_500, 952_500));
    p.apply(&SlideOp::InsertShape {
        slide: s,
        index: 0,
        shape: Box::new(shape),
    })
    .unwrap();
    let mut r = Renderer::new(FakeShaper);
    let scene = r.scene(&p, s).unwrap();
    let (clip, image) = scene
        .items
        .iter()
        .find_map(|i| match i {
            Item::ClippedImage { clip, image, .. } => Some((*clip, *image)),
            _ => None,
        })
        .unwrap();
    // Half the width and half the height show in a 100 px box, so the
    // whole picture is 200 by 200, starting a quarter of it to the left.
    assert_eq!(clip, ed_render::Rect::new(0.0, 0.0, 100.0, 100.0));
    assert_eq!(image, ed_render::Rect::new(-50.0, 0.0, 200.0, 200.0));
}

#[test]
fn two_hundred_slides_lay_out_quickly() {
    let (mut p, _) = ed_pptx::blank().unwrap();
    let layout = *p.layouts.keys().nth(1).unwrap();
    for i in 0..199 {
        let op = p.add_slide(layout, p.slide_ids().len()).unwrap();
        p.apply(&op).unwrap();
        let s = *p.slide_ids().last().unwrap();
        for shape in p.slide(s).unwrap().shapes.clone() {
            p.apply(&SlideOp::InsertText {
                at: TextLoc::shape(s, shape.id).at(0, 0),
                text: ed_model::doc::RichText::plain(
                    &format!("Slide {i} text with some words नमस्ते"),
                    Default::default(),
                ),
            })
            .unwrap();
        }
    }
    assert_eq!(p.slide_ids().len(), 200);
    let mut r = Renderer::new(TextShaper::bundled().unwrap());
    let start = std::time::Instant::now();
    for &id in p.slide_ids() {
        r.display_list(&p, id, 0.15, Point::default(), false, None);
    }
    let first = start.elapsed();
    let start = std::time::Instant::now();
    for &id in p.slide_ids() {
        r.display_list(&p, id, 0.15, Point::default(), false, None);
    }
    let again = start.elapsed();
    // Unoptimised test builds; the app is several times faster.
    assert!(first.as_secs_f64() < 20.0, "{first:?}");
    assert!(again.as_secs_f64() < 2.0, "{again:?}");
    eprintln!("200 slides: {first:?} first, {again:?} from the cache");
}
