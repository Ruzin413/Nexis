//! Behaviour tests. Files in `tests/data` come from python-pptx and from
//! PowerPoint; the fixture with what those cannot easily make (sections,
//! animations, transitions, groups, video, comments) is built here, part
//! by part, from markup written the way PowerPoint writes it.

use ed_model::doc::*;
use ed_model::slides::*;
use ed_model::slides::{Crop, Shape};

use crate::open;

pub(crate) fn data_file(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name);
    std::fs::read(path).unwrap()
}

fn theme(color: ThemeColor) -> Color {
    Color::Theme {
        color,
        tint: None,
        shade: None,
    }
}

/// Shapes of a slide by name.
fn named<'a>(p: &'a Presentation, slide: SlideId, name: &str) -> &'a Shape {
    p.slide(slide)
        .unwrap()
        .shapes
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("no shape {name}"))
}

/// `python-pptx.pptx` was made by `tests/check_with_python_pptx.py make`.
#[test]
fn a_file_from_python_pptx_reads() {
    let (p, _) = open(&data_file("python-pptx.pptx")).unwrap();
    assert_eq!(p.size, SlideSize::STANDARD);
    let ids = p.slide_ids().to_vec();
    assert_eq!(ids.len(), 4);
    assert_eq!(p.masters.len(), 1);
    assert_eq!(p.layouts.len(), 11);

    // Slide 1: title and subtitle placed by the layout, notes.
    let s1 = p.slide(ids[0]).unwrap();
    assert_eq!(s1.title().as_deref(), Some("शीर्षक Title"));
    assert_eq!(p.layouts[&s1.layout].name, "Title Slide");
    assert_eq!(s1.notes.as_deref(), Some("notes one\nnotes two"));
    let title = s1.shapes[0].id;
    assert_eq!(s1.shapes[0].transform, None);
    assert_eq!(
        p.shape_transform(ids[0], title),
        Some(Transform::new(685_800, 2_130_425, 7_772_400, 1_470_025))
    );
    let c = p
        .char_format(TextLoc::shape(ids[0], title).at(0, 0))
        .unwrap();
    assert_eq!(c.size, 88);
    assert_eq!(c.font, "Calibri");
    assert_eq!(c.color, Some(0x000000));
    assert!(!s1.hidden);

    // Slide 2: a bullet at level two, bold red, a link.
    let s2 = p.slide(ids[1]).unwrap();
    let body = &s2.shapes[1];
    let t = body.text().unwrap();
    assert_eq!(t.to_plain(), "level one\nlevel two क्ष\nbold red link");
    assert_eq!(t.paragraphs[1].format.level, Some(1));
    let loc = TextLoc::shape(ids[1], body.id);
    assert_eq!(p.para_format(loc, 1).unwrap().level, 1);
    assert_eq!(p.char_format(loc.at(1, 0)).unwrap().size, 56);
    let red = p.char_format(loc.at(2, 0)).unwrap();
    assert!(red.bold);
    assert_eq!(red.color, Some(0xC00000));
    let link = p.char_format(loc.at(2, "bold red ".len())).unwrap();
    assert_eq!(
        link.link.and_then(|l| l.url).as_deref(),
        Some("https://example.com/")
    );

    // Slide 3: hidden; a text box, shapes, a line and a cropped picture.
    let s3 = p.slide(ids[2]).unwrap();
    assert!(s3.hidden);
    let tb = named(&p, ids[2], "TextBox 1");
    let tloc = TextLoc::shape(ids[2], tb.id);
    let big = p.char_format(tloc.at(0, 0)).unwrap();
    assert_eq!(big.size, 64);
    assert!(big.italic);
    assert_eq!(
        tb.text().unwrap().paragraphs[0].text.spans[0].format.color,
        Some(Color::Theme {
            color: ThemeColor::Accent1,
            tint: None,
            shade: Some(191),
        })
    );
    // The 2007 theme's "Accent 1, Darker 25%".
    assert_eq!(big.color, Some(0x376092));
    assert_eq!(p.para_format(tloc, 0).unwrap().align, Align::Center);
    assert_eq!(p.body_props(ids[2], tb.id).autofit, Some(Autofit::Resize));
    let rect = named(&p, ids[2], "Rectangle 2");
    assert_eq!(rect.fill, Some(Fill::Solid(Color::Rgb(0x123456))));
    assert_eq!(
        rect.outline,
        Some(Outline {
            width: Some(25_400),
            fill: Some(Fill::Solid(Color::Rgb(0xFF0000))),
            ..Outline::default()
        })
    );
    assert_eq!(rect.transform.unwrap().rotation, 1_800_000);
    assert_eq!(rect.style.as_ref().unwrap().fill_ref, 3);
    // Text in a styled shape is the style's lt1: white.
    let rloc = TextLoc::shape(ids[2], rect.id);
    assert_eq!(p.char_format(rloc.at(0, 0)).unwrap().color, Some(0xFFFFFF));
    let geometry = |name: &str| match &named(&p, ids[2], name).kind {
        ShapeKind::Auto(a) => (a.geometry.clone(), a.connector),
        other => panic!("{other:?}"),
    };
    assert_eq!(geometry("Oval 3"), (Geometry::Ellipse, false));
    assert_eq!(
        geometry("Rounded Rectangle 4"),
        (Geometry::RoundRect, false)
    );
    assert_eq!(geometry("Connector 5"), (Geometry::Line, true));
    let pic = named(&p, ids[2], "Picture 6");
    let ShapeKind::Picture(pi) = &pic.kind else {
        panic!("{:?}", pic.kind)
    };
    assert_eq!(pi.media, "/ppt/media/image1.png");
    assert_eq!(pi.crop.left, 10_000);
    assert_eq!(pic.description, "dot.png");
    assert_eq!(p.media[&pi.media].content_type, "image/png");
    assert!(p.media[&pi.media].bytes.starts_with(b"\x89PNG"));

    // Slide 4: a table with merged cells, and a chart.
    let table = named(&p, ids[3], "Table 2").table().unwrap();
    assert_eq!(table.columns.len(), 3);
    assert_eq!(table.rows.len(), 2);
    assert_eq!(table.cell(0, 2).unwrap().text.to_plain(), "r0c2 क्ष");
    assert_eq!(table.cell(1, 0).unwrap().grid_span, 2);
    assert!(table.cell(1, 1).unwrap().h_merge);
    assert!(table.options.contains(&"firstRow".to_string()));
    let chart = named(&p, ids[3], "Chart 3");
    match &chart.kind {
        ShapeKind::Opaque(o) => assert_eq!(o.kind, "chart"),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        chart.transform,
        Some(Transform::new(500_000, 3_000_000, 4_000_000, 3_000_000))
    );
    let _ = theme(ThemeColor::Text1);
}

// ---------------------------------------------------------------------------
// Saving

use std::collections::BTreeMap;

use ed_model::history::Document;
use ed_model::slide_ops::SlideOp;
use ed_opc::Package;
use proptest::prelude::*;

/// Parts by name with their bytes.
fn part_map(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let p = Package::open(bytes).unwrap();
    p.part_names()
        .into_iter()
        .map(|n| (n.to_string(), p.part(n).unwrap().to_vec()))
        .collect()
}

/// Parts added, removed or changed between two packages.
fn changed_parts(a: &[u8], b: &[u8]) -> Vec<String> {
    let (a, b) = (part_map(a), part_map(b));
    let mut out: Vec<String> = a
        .iter()
        .filter(|(k, v)| b.get(*k) != Some(*v))
        .map(|(k, _)| k.clone())
        .collect();
    out.extend(b.keys().filter(|k| !a.contains_key(*k)).cloned());
    out.sort();
    out
}

fn part_text(bytes: &[u8], name: &str) -> String {
    String::from_utf8(part_map(bytes)[name].clone()).unwrap()
}

/// The markup of every shape element of a slide part.
fn shape_markup(xml: &str) -> Vec<String> {
    let tree = crate::xml::Tree::parse(xml, 0..xml.len(), "").unwrap();
    let sp_tree = tree.nodes.iter().position(|n| n.local == "spTree").unwrap();
    tree.children(sp_tree)
        .filter(|n| !matches!(n.local.as_str(), "nvGrpSpPr" | "grpSpPr" | "extLst"))
        .map(|n| n.text(xml).to_string())
        .collect()
}

fn titles(p: &Presentation) -> Vec<Option<String>> {
    p.slide_ids()
        .iter()
        .map(|id| p.slide(*id).unwrap().title())
        .collect()
}

#[test]
fn unchanged_files_keep_every_part() {
    for name in ["python-pptx.pptx", "powerpoint.pptx"] {
        let bytes = data_file(name);
        let (p, file) = open(&bytes).unwrap();
        let saved = file.save(&p).unwrap();
        assert!(changed_parts(&bytes, &saved).is_empty(), "{name}");
        // Reading what was saved gives the same model.
        let (again, _) = open(&saved).unwrap();
        assert_eq!(again.slide_ids().len(), p.slide_ids().len());
    }
}

/// `powerpoint.pptx` was made by `tests/powerpoint_check.ps1 make`.
#[test]
fn a_file_from_powerpoint_reads() {
    let (p, _) = open(&data_file("powerpoint.pptx")).unwrap();
    assert_eq!(p.size, SlideSize::WIDESCREEN);
    let ids = p.slide_ids().to_vec();
    assert_eq!(
        titles(&p),
        [
            Some("PowerPoint file शीर्षक".to_string()),
            Some("Bullets".into()),
            None,
            Some("End".into())
        ]
    );
    let sections: Vec<(String, std::ops::Range<usize>)> = p
        .sections()
        .into_iter()
        .map(|(s, r)| (s.name.clone(), r))
        .collect();
    assert_eq!(
        sections,
        [("Intro".to_string(), 0..2), ("Details".to_string(), 2..4)]
    );
    assert_eq!(
        p.slide(ids[0]).unwrap().notes.as_deref(),
        Some("speaker notes")
    );
    let body = &p.slide(ids[1]).unwrap().shapes[1];
    let t = body.text().unwrap();
    assert_eq!(t.to_plain(), "first point\nsecond क्ष\nthird");
    assert_eq!(t.paragraphs[1].format.level, Some(1));
    let loc = TextLoc::shape(ids[1], body.id);
    assert!(p.char_format(loc.at(2, 0)).unwrap().bold);
    let table = named(&p, ids[2], "Table 5").table().unwrap();
    assert_eq!(table.cell(1, 1).unwrap().text.to_plain(), "b2 क्ष");
    let animated = named(&p, ids[2], "Animated");
    // The default shape style: the theme's accent 1 fill, white text.
    assert_eq!(p.shape_fill(ids[2], animated.id), Paint::Solid(0x4472C4));
    let aloc = TextLoc::shape(ids[2], animated.id);
    assert_eq!(p.char_format(aloc.at(0, 0)).unwrap().color, Some(0xFFFFFF));
}

#[test]
fn editing_one_shape_changes_only_its_markup() {
    let bytes = data_file("powerpoint.pptx");
    let (mut p, file) = open(&bytes).unwrap();
    let s2 = p.slide_ids()[1];
    let body = p.slide(s2).unwrap().shapes[1].id;
    let loc = TextLoc::shape(s2, body);
    let f = p.paragraph(loc, 0).unwrap().text.spans[0].format.clone();
    p.apply(&SlideOp::InsertText {
        at: loc.at(0, 0),
        text: RichText::plain("Very ", f),
    })
    .unwrap();
    p.apply(&SlideOp::FormatText {
        at: loc.at(1, 0),
        len: "second".len(),
        props: vec![CharProp::Italic(Some(true)), CharProp::Size(Some(40))],
    })
    .unwrap();
    let saved = file.save(&p).unwrap();
    assert_eq!(changed_parts(&bytes, &saved), ["/ppt/slides/slide2.xml"]);
    let (before, after) = (
        shape_markup(&part_text(&bytes, "/ppt/slides/slide2.xml")),
        shape_markup(&part_text(&saved, "/ppt/slides/slide2.xml")),
    );
    assert_eq!(before[0], after[0], "the title is untouched");
    assert_ne!(before[1], after[1]);
    // Unchanged paragraphs keep their markup; the edited run keeps its
    // language and gains only what changed.
    let third = "<a:p><a:r><a:rPr lang=\"en-US\" b=\"1\"";
    assert!(before[1].contains(third) && after[1].contains(third));
    assert!(
        after[1].contains(r#"<a:rPr lang="en-US" i="1" sz="2000"/><a:t>second</a:t>"#),
        "{}",
        after[1]
    );
    let (q, _) = open(&saved).unwrap();
    let t = q.slide(q.slide_ids()[1]).unwrap().shapes[1]
        .text()
        .unwrap()
        .to_plain();
    assert_eq!(t, "Very first point\nsecond क्ष\nthird");
    let c = q
        .char_format(
            TextLoc::shape(
                q.slide_ids()[1],
                q.slide(q.slide_ids()[1]).unwrap().shapes[1].id,
            )
            .at(1, 0),
        )
        .unwrap();
    assert!(c.italic);
    assert_eq!(c.size, 40);
}

#[test]
fn deleting_an_animated_shape_removes_its_animation() {
    let bytes = data_file("powerpoint.pptx");
    let original = part_text(&bytes, "/ppt/slides/slide3.xml");
    assert!(original.contains(r#"<p:spTgt spid="4"/>"#));
    let (p, file) = open(&bytes).unwrap();
    let s3 = p.slide_ids()[2];

    // A shape without animation: the timing stays as it was.
    let mut q = p.clone();
    let still = named(&q, s3, "Still").id;
    q.apply(&SlideOp::DeleteShape {
        slide: s3,
        shape: still,
    })
    .unwrap();
    let xml = part_text(&file.save(&q).unwrap(), "/ppt/slides/slide3.xml");
    let timing =
        |x: &str| x[x.find("<p:timing>").unwrap()..x.find("</p:timing>").unwrap()].to_string();
    assert_eq!(timing(&xml), timing(&original));
    assert!(!xml.contains(r#"name="Still""#));

    // The animated one: its only animation goes, and with it the timing.
    let mut q = p.clone();
    let animated = named(&q, s3, "Animated").id;
    q.apply(&SlideOp::DeleteShape {
        slide: s3,
        shape: animated,
    })
    .unwrap();
    let saved = file.save(&q).unwrap();
    assert_eq!(changed_parts(&bytes, &saved), ["/ppt/slides/slide3.xml"]);
    let xml = part_text(&saved, "/ppt/slides/slide3.xml");
    assert!(!xml.contains("spid=\"4\""));
    assert!(!xml.contains("<p:timing"));
    assert!(xml.contains(r#"name="Still""#));
    let (r, _) = open(&saved).unwrap();
    assert_eq!(r.slide(r.slide_ids()[2]).unwrap().shapes.len(), 3);
}

#[test]
fn duplicating_moving_and_deleting_slides() {
    let bytes = data_file("powerpoint.pptx");
    let (mut p, file) = open(&bytes).unwrap();
    let ids = p.slide_ids().to_vec();
    let op = p.duplicate_slide(ids[0]).unwrap();
    p.apply(&op).unwrap();
    let saved = file.save(&p).unwrap();
    let changed = changed_parts(&bytes, &saved);
    for part in [
        "/ppt/slides/slide5.xml",
        "/ppt/slides/_rels/slide5.xml.rels",
        "/ppt/notesSlides/notesSlide2.xml",
        "/ppt/notesSlides/_rels/notesSlide2.xml.rels",
        "/ppt/presentation.xml",
        "/ppt/_rels/presentation.xml.rels",
        "/[Content_Types].xml",
    ] {
        assert!(changed.contains(&part.to_string()), "{part} in {changed:?}");
    }
    assert_eq!(changed.len(), 7, "{changed:?}");
    // The copy's notes point back at the copy.
    let notes_rels = part_text(&saved, "/ppt/notesSlides/_rels/notesSlide2.xml.rels");
    assert!(notes_rels.contains("../slides/slide5.xml"), "{notes_rels}");
    assert!(part_text(&saved, "/[Content_Types].xml").contains("/ppt/slides/slide5.xml"));
    let (q, _) = open(&saved).unwrap();
    assert_eq!(q.slide_ids().len(), 5);
    let copy = q.slide(q.slide_ids()[1]).unwrap();
    assert_eq!(copy.title().as_deref(), Some("PowerPoint file शीर्षक"));
    assert_eq!(copy.notes.as_deref(), Some("speaker notes"));
    // The copy joins the first section; the transition came along.
    assert_eq!(q.sections()[0].1, 0..3);
    assert!(part_text(&saved, "/ppt/slides/slide5.xml").contains("<p:transition"));

    // Delete the slide with the picture and move the last to the front.
    let ids = p.slide_ids().to_vec();
    p.apply(&SlideOp::DeleteSlide { id: ids[3] }).unwrap();
    let op = p.move_slide_op(ids[4], 0).unwrap();
    p.apply(&op).unwrap();
    let saved = file.save(&p).unwrap();
    let names = part_map(&saved);
    assert!(!names.contains_key("/ppt/slides/slide3.xml"));
    assert!(!names.contains_key("/ppt/slides/_rels/slide3.xml.rels"));
    assert!(
        !names.contains_key("/ppt/media/image1.png"),
        "only the deleted slide used it"
    );
    assert!(!part_text(&saved, "/[Content_Types].xml").contains("slide3.xml"));
    let (q, _) = open(&saved).unwrap();
    assert_eq!(
        titles(&q),
        [
            Some("End".to_string()),
            Some("PowerPoint file शीर्षक".into()),
            Some("PowerPoint file शीर्षक".into()),
            Some("Bullets".into())
        ]
    );
    let sections: Vec<_> = q
        .sections()
        .into_iter()
        .map(|(s, r)| (s.name.clone(), r))
        .collect();
    assert_eq!(
        sections,
        [("Intro".to_string(), 0..4), ("Details".to_string(), 4..4)]
    );
}

#[test]
fn deleting_a_chart_slide_removes_its_parts() {
    let bytes = data_file("python-pptx.pptx");
    let (mut p, file) = open(&bytes).unwrap();
    let last = *p.slide_ids().last().unwrap();
    p.apply(&SlideOp::DeleteSlide { id: last }).unwrap();
    let saved = file.save(&p).unwrap();
    let names = part_map(&saved);
    for gone in [
        "/ppt/slides/slide4.xml",
        "/ppt/charts/chart1.xml",
        "/ppt/charts/_rels/chart1.xml.rels",
        "/ppt/embeddings/Microsoft_Excel_Sheet1.xlsx",
    ] {
        assert!(!names.contains_key(gone), "{gone}");
    }
    assert!(
        names.contains_key("/ppt/media/image1.png"),
        "slide 3 still uses it"
    );
    let ct = part_text(&saved, "/[Content_Types].xml");
    assert!(!ct.contains("chart1.xml") && !ct.contains("slide4.xml"));
    let pres = part_text(&saved, "/ppt/presentation.xml");
    assert_eq!(pres.matches("<p:sldId ").count(), 3);
    let (q, _) = open(&saved).unwrap();
    assert_eq!(q.slide_ids().len(), 3);
}

#[test]
fn duplicating_a_chart_slide_copies_the_chart() {
    let bytes = data_file("python-pptx.pptx");
    let (mut p, file) = open(&bytes).unwrap();
    let last = *p.slide_ids().last().unwrap();
    let op = p.duplicate_slide(last).unwrap();
    p.apply(&op).unwrap();
    let saved = file.save(&p).unwrap();
    let names = part_map(&saved);
    assert!(names.contains_key("/ppt/charts/chart2.xml"));
    assert!(names.contains_key("/ppt/embeddings/Microsoft_Excel_Sheet2.xlsx"));
    let rels = part_text(&saved, "/ppt/slides/_rels/slide5.xml.rels");
    assert!(rels.contains("../charts/chart2.xml"), "{rels}");
    let chart_rels = part_text(&saved, "/ppt/charts/_rels/chart2.xml.rels");
    assert!(
        chart_rels.contains("Microsoft_Excel_Sheet2.xlsx"),
        "{chart_rels}"
    );
}

#[test]
fn new_slides_and_shapes_are_written() {
    let bytes = data_file("python-pptx.pptx");
    let (mut p, file) = open(&bytes).unwrap();
    let layout = *p
        .layouts
        .iter()
        .find(|(_, l)| l.name == "Title and Content")
        .unwrap()
        .0;
    let op = p.add_slide(layout, 4).unwrap();
    p.apply(&op).unwrap();
    let s = p.slide_ids()[4];
    let title = p.slide(s).unwrap().shapes[0].id;
    p.apply(&SlideOp::InsertText {
        at: TextLoc::shape(s, title).at(0, 0),
        text: RichText::plain("नयाँ slide", CharFormat::default()),
    })
    .unwrap();
    let tb = p.new_shape_id();
    let mut text_box = Shape::text_box(
        tb,
        Transform::new(100_000, 200_000, 3_000_000, 500_000),
        "one\nदुई",
    );
    text_box.name = "Added text".into();
    p.apply(&SlideOp::InsertShape {
        slide: s,
        index: 2,
        shape: Box::new(text_box),
    })
    .unwrap();
    p.apply(&SlideOp::FormatText {
        at: TextLoc::shape(s, tb).at(1, 0),
        len: "दुई".len(),
        props: vec![
            CharProp::Bold(Some(true)),
            CharProp::Color(Some(Color::Theme {
                color: ThemeColor::Accent2,
                tint: Some(153),
                shade: None,
            })),
            CharProp::Font(Some(FontRef::Name("Noto Sans Devanagari".into()))),
        ],
    })
    .unwrap();
    let rect = p.new_shape_id();
    let mut r = Shape::geometry(
        rect,
        Transform {
            rotation: 2_700_000,
            ..Transform::new(0, 0, 1_000_000, 500_000)
        },
        Geometry::RoundRect,
    );
    r.fill = Some(Fill::Solid(Color::Rgb(0x00AA55)));
    r.outline = Some(Outline {
        width: Some(19_050),
        fill: Some(Fill::Solid(theme(ThemeColor::Accent1))),
        dash: Some("dash".into()),
        ..Outline::default()
    });
    p.apply(&SlideOp::InsertShape {
        slide: s,
        index: 3,
        shape: Box::new(r),
    })
    .unwrap();
    p.media.insert(
        "/ppt/media/added.png".into(),
        Media {
            content_type: "image/png".into(),
            bytes: std::sync::Arc::from(&data_file("python-pptx.pptx")[..0]),
        },
    );
    let png = part_map(&bytes)["/ppt/media/image1.png"].clone();
    p.media.insert(
        "/ppt/media/added.png".into(),
        Media {
            content_type: "image/png".into(),
            bytes: std::sync::Arc::from(png.as_slice()),
        },
    );
    let pic = p.new_shape_id();
    let mut picture = Shape::new(
        pic,
        "Added picture",
        ShapeKind::Picture(Picture {
            media: "/ppt/media/added.png".into(),
            crop: Crop {
                top: 5_000,
                ..Crop::default()
            },
            clip: None,
        }),
    );
    picture.transform = Some(Transform::new(5_000_000, 100, 400_000, 400_000));
    p.apply(&SlideOp::InsertShape {
        slide: s,
        index: 4,
        shape: Box::new(picture),
    })
    .unwrap();
    let table = p.new_shape_id();
    let mut t = Shape::new(
        table,
        "Added table",
        ShapeKind::Table(SlideTable {
            columns: vec![1_000_000, 1_500_000],
            rows: vec![SlideRow {
                height: 370_840,
                cells: vec![SlideCell::new("x"), SlideCell::new("य")],
            }],
            style: Some("{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}".into()),
            options: vec!["firstRow".into()],
        }),
    );
    t.transform = Some(Transform::new(0, 5_000_000, 2_500_000, 370_840));
    p.apply(&SlideOp::InsertShape {
        slide: s,
        index: 5,
        shape: Box::new(t),
    })
    .unwrap();
    p.apply(&SlideOp::SetBackground {
        slide: s,
        background: Background::Solid(Color::Rgb(0xFFF0E0)),
    })
    .unwrap();

    let saved = file.save(&p).unwrap();
    let (q, _) = open(&saved).unwrap();
    let qs = q.slide_ids()[4];
    let slide = q.slide(qs).unwrap();
    assert_eq!(slide.title().as_deref(), Some("नयाँ slide"));
    assert_eq!(q.layouts[&slide.layout].name, "Title and Content");
    assert_eq!(slide.background, Background::Solid(Color::Rgb(0xFFF0E0)));
    let tb = named(&q, qs, "Added text");
    assert_eq!(tb.text().unwrap().to_plain(), "one\nदुई");
    let c = q.char_format(TextLoc::shape(qs, tb.id).at(1, 0)).unwrap();
    assert!(c.bold);
    assert_eq!(c.font, "Noto Sans Devanagari");
    assert_eq!(
        tb.text().unwrap().paragraphs[1].text.spans[0].format.color,
        Some(Color::Theme {
            color: ThemeColor::Accent2,
            tint: Some(153),
            shade: None
        })
    );
    let r = q
        .slide(qs)
        .unwrap()
        .shapes
        .iter()
        .find(|x| matches!(&x.kind, ShapeKind::Auto(a) if a.geometry == Geometry::RoundRect))
        .unwrap();
    assert_eq!(r.fill, Some(Fill::Solid(Color::Rgb(0x00AA55))));
    assert_eq!(r.transform.unwrap().rotation, 2_700_000);
    assert_eq!(r.outline.as_ref().unwrap().dash.as_deref(), Some("dash"));
    let pic = named(&q, qs, "Added picture");
    match &pic.kind {
        ShapeKind::Picture(pi) => {
            assert_eq!(pi.media, "/ppt/media/added.png");
            assert_eq!(pi.crop.top, 5_000);
        }
        other => panic!("{other:?}"),
    }
    let t = named(&q, qs, "Added table").table().unwrap();
    assert_eq!(t.cell(0, 1).unwrap().text.to_plain(), "य");
    // Every shape on the slide has its own id.
    let xml = part_text(&saved, "/ppt/slides/slide5.xml");
    let ids: Vec<&str> = xml
        .match_indices("<p:cNvPr id=\"")
        .map(|(i, _)| &xml[i + 13..i + 15])
        .collect();
    let unique: std::collections::HashSet<_> = ids.iter().collect();
    assert_eq!(unique.len(), ids.len(), "{ids:?}");
}

#[test]
fn moving_hiding_and_recolouring_shapes() {
    let bytes = data_file("python-pptx.pptx");
    let (mut p, file) = open(&bytes).unwrap();
    let s3 = p.slide_ids()[2];
    let chart_slide = p.slide_ids()[3];
    let rect = named(&p, s3, "Rectangle 2").id;
    let chart = named(&p, chart_slide, "Chart 3").id;
    p.apply(&SlideOp::SetTransform {
        slide: s3,
        shape: rect,
        transform: Some(Transform::new(1, 2, 3, 4)),
    })
    .unwrap();
    p.apply(&SlideOp::SetFill {
        slide: s3,
        shape: rect,
        fill: Some(Fill::None),
    })
    .unwrap();
    p.apply(&SlideOp::SetOutline {
        slide: s3,
        shape: rect,
        outline: None,
    })
    .unwrap();
    p.apply(&SlideOp::SetHidden {
        slide: s3,
        hidden: false,
    })
    .unwrap();
    p.apply(&SlideOp::SetTransform {
        slide: chart_slide,
        shape: chart,
        transform: Some(Transform::new(10, 20, 30, 40)),
    })
    .unwrap();
    let saved = file.save(&p).unwrap();
    assert_eq!(
        changed_parts(&bytes, &saved),
        ["/ppt/slides/slide3.xml", "/ppt/slides/slide4.xml"]
    );
    let x = part_text(&saved, "/ppt/slides/slide3.xml");
    assert!(!x.contains("show=\"0\""));
    let (q, _) = open(&saved).unwrap();
    let r = named(&q, q.slide_ids()[2], "Rectangle 2");
    assert_eq!(r.transform, Some(Transform::new(1, 2, 3, 4)));
    assert_eq!(r.fill, Some(Fill::None));
    assert_eq!(r.outline, None);
    assert_eq!(r.style.as_ref().unwrap().fill_ref, 3, "the style stays");
    let c = named(&q, q.slide_ids()[3], "Chart 3");
    assert_eq!(c.transform, Some(Transform::new(10, 20, 30, 40)));
    assert!(matches!(&c.kind, ShapeKind::Opaque(o) if o.kind == "chart"));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Random bytes are refused without a panic.
    #[test]
    fn random_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..2000)) {
        let _ = open(&bytes);
    }

    /// A real file with bytes of one part damaged opens or fails cleanly,
    /// and what opens also saves.
    #[test]
    fn damaged_parts_never_panic(which in 0usize..60, at in any::<usize>(), junk in proptest::collection::vec(any::<u8>(), 1..8)) {
        let bytes = data_file("powerpoint.pptx");
        let mut pkg = Package::open(&bytes).unwrap();
        let names: Vec<String> = pkg.part_names().iter().map(|s| s.to_string()).collect();
        let name = &names[which % names.len()];
        let mut data = pkg.part(name).unwrap().to_vec();
        let i = at % data.len().max(1);
        data.splice(i..(i + junk.len()).min(data.len()), junk);
        let ct = pkg.content_type(name).unwrap_or("application/xml").to_string();
        if pkg.set_part(name, &ct, data).is_err() {
            return Ok(());
        }
        let damaged = pkg.save().unwrap();
        if let Ok((p, file)) = open(&damaged) {
            let _ = file.save(&p);
        }
    }

    /// Random text edits on one slide change that slide's part and nothing
    /// else.
    #[test]
    fn edits_change_only_their_slide(slide in 0usize..4, shape in 0usize..8, para in 0usize..4, text in "[a-z क्ष😀]{1,6}") {
        let bytes = data_file("powerpoint.pptx");
        let (mut p, file) = open(&bytes).unwrap();
        let id = p.slide_ids()[slide];
        let shapes = &p.slide(id).unwrap().shapes;
        let Some((sid, sname)) = shapes
            .iter()
            .cycle()
            .skip(shape)
            .take(shapes.len())
            .find(|s| s.text().is_some())
            .map(|s| (s.id, s.name.clone()))
        else {
            return Ok(());
        };
        let loc = TextLoc::shape(id, sid);
        let n = p.text(loc).unwrap().paragraphs.len();
        p.apply(&SlideOp::InsertText {
            at: loc.at(para % n, 0),
            text: RichText::plain(&text, CharFormat::default()),
        })
        .unwrap();
        let saved = file.save(&p).unwrap();
        let part = format!("/ppt/slides/slide{}.xml", slide + 1);
        prop_assert_eq!(changed_parts(&bytes, &saved), vec![part]);
        let (q, _) = open(&saved).unwrap();
        let qid = q.slide_ids()[slide];
        let qs = q.slide(qid).unwrap().shapes.iter().find(|x| x.name == sname).unwrap();
        let got = &qs.text().unwrap().paragraphs[para % n].text.text;
        prop_assert!(got.starts_with(&text), "{} does not start with {}", got, text);
    }
}

/// Writes sample files for `tests/check_with_python_pptx.py check` and
/// `tests/powerpoint_check.ps1 check` when `ED_PPTX_SAMPLES` names a folder.
/// Each `<name>.expect` lists what python-pptx must find.
#[test]
fn write_samples_for_external_check() {
    let Ok(dir) = std::env::var("ED_PPTX_SAMPLES") else {
        return;
    };
    let dir = std::path::Path::new(&dir);
    let write = |name: &str, bytes: Vec<u8>, expect: &str| {
        std::fs::write(dir.join(name), bytes).unwrap();
        std::fs::write(dir.join(format!("{name}.expect")), expect).unwrap();
    };
    let (mut p, _) = crate::blank().unwrap();
    let s = p.slide_ids()[0];
    let title = p.slide(s).unwrap().shapes[0].id;
    p.apply(&SlideOp::InsertText {
        at: TextLoc::shape(s, title).at(0, 0),
        text: RichText::plain("New नयाँ", CharFormat::default()),
    })
    .unwrap();
    for (i, l) in p
        .masters
        .values()
        .next()
        .unwrap()
        .layouts
        .clone()
        .into_iter()
        .enumerate()
    {
        let op = p.add_slide(l, i + 1).unwrap();
        p.apply(&op).unwrap();
    }
    write(
        "new.pptx",
        crate::save_new(&p).unwrap(),
        "slides 7\ntext 0 New नयाँ\n",
    );
    for name in ["python-pptx.pptx", "powerpoint.pptx"] {
        let bytes = data_file(name);
        let (p, file) = open(&bytes).unwrap();
        write(&format!("same-{name}"), file.save(&p).unwrap(), "");

        // Text edits, formatting, a moved shape, a deleted shape.
        let (mut p, file) = open(&bytes).unwrap();
        let ids = p.slide_ids().to_vec();
        let body = p.slide(ids[1]).unwrap().shapes[1].id;
        let loc = TextLoc::shape(ids[1], body);
        p.apply(&SlideOp::InsertText {
            at: loc.at(0, 0),
            text: RichText::plain("Edited ", CharFormat::default()),
        })
        .unwrap();
        p.apply(&SlideOp::SplitParagraph {
            at: loc.at(0, "Edited ".len()),
            format: None,
        })
        .unwrap();
        p.apply(&SlideOp::FormatText {
            at: loc.at(0, 0),
            len: "Edited".len(),
            props: vec![
                CharProp::Bold(Some(true)),
                CharProp::Color(Some(Color::Rgb(0x0070C0))),
            ],
        })
        .unwrap();
        let shapes: Vec<ShapeId> = p
            .slide(ids[2])
            .unwrap()
            .shapes
            .iter()
            .map(|s| s.id)
            .collect();
        p.apply(&SlideOp::SetTransform {
            slide: ids[2],
            shape: shapes[0],
            transform: Some(Transform::new(100_000, 100_000, 900_000, 900_000)),
        })
        .unwrap();
        p.apply(&SlideOp::DeleteShape {
            slide: ids[2],
            shape: shapes[1],
        })
        .unwrap();
        write(
            &format!("edited-{name}"),
            file.save(&p).unwrap(),
            "slides 4\ntext 1 Edited \n",
        );

        // Slides added, duplicated, moved and deleted.
        let (mut p, file) = open(&bytes).unwrap();
        let ids = p.slide_ids().to_vec();
        let op = p.duplicate_slide(ids[0]).unwrap();
        p.apply(&op).unwrap();
        let layout = p.slide(ids[1]).unwrap().layout;
        let op = p.add_slide(layout, 2).unwrap();
        p.apply(&op).unwrap();
        let added = p.slide_ids()[2];
        let title = p.slide(added).unwrap().shapes[0].id;
        p.apply(&SlideOp::InsertText {
            at: TextLoc::shape(added, title).at(0, 0),
            text: RichText::plain("Added नयाँ", CharFormat::default()),
        })
        .unwrap();
        p.apply(&SlideOp::DeleteSlide { id: ids[3] }).unwrap();
        let op = p.move_slide_op(ids[2], 0).unwrap();
        p.apply(&op).unwrap();
        let first_title = p.slide(ids[0]).unwrap().title().unwrap_or_default();
        write(
            &format!("slides-{name}"),
            file.save(&p).unwrap(),
            &format!(
                "slides 5\ntext 3 Added नयाँ\ntext 1 {first_title}\ntext 2 {first_title}\nnotes 1 {notes}\nnotes 2 {notes}\n",
                notes = p
                    .slide(ids[0])
                    .unwrap()
                    .notes
                    .clone()
                    .unwrap_or_default()
                    .replace('\n', "\\n")
            ),
        );
    }
}

// ---------------------------------------------------------------------------
// New presentations

#[test]
fn a_new_presentation_has_six_layouts_and_a_title_slide() {
    let (mut p, file) = crate::blank().unwrap();
    assert_eq!(p.size, SlideSize::WIDESCREEN);
    let names: Vec<&str> = p
        .masters
        .values()
        .next()
        .unwrap()
        .layouts
        .iter()
        .map(|l| p.layouts[l].name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "Title Slide",
            "Title and Content",
            "Section Header",
            "Two Content",
            "Title Only",
            "Blank"
        ]
    );
    let theme = &p.masters.values().next().unwrap().theme;
    assert_eq!(theme.minor.latin, "Calibri");
    assert_eq!(theme.major.latin, "Calibri Light");
    assert_eq!(theme.colors[4], 0x4472C4);
    let s = p.slide_ids()[0];
    let slide = p.slide(s).unwrap();
    assert_eq!(p.layouts[&slide.layout].name, "Title Slide");
    let kinds: Vec<&str> = slide
        .shapes
        .iter()
        .map(|x| x.placeholder.as_ref().unwrap().kind.name())
        .collect();
    assert_eq!(kinds, ["ctrTitle", "subTitle"]);
    let title = slide.shapes[0].id;
    // The centred title: 60 points, Calibri Light, placed by the layout.
    let loc = TextLoc::shape(s, title);
    let c = p.char_format(loc.at(0, 0)).unwrap();
    assert_eq!(
        (c.size, c.font.as_str(), c.color),
        (120, "Calibri Light", Some(0))
    );
    assert_eq!(p.para_format(loc, 0).unwrap().align, Align::Center);
    assert_eq!(p.shape_transform(s, title).unwrap().y, 1_122_363);
    // Content placeholders take their place from the master.
    let content = *p
        .layouts
        .iter()
        .find(|(_, l)| l.name == "Two Content")
        .unwrap()
        .0;
    let op = p.add_slide(content, 1).unwrap();
    p.apply(&op).unwrap();
    let s2 = p.slide_ids()[1];
    let shapes: Vec<ShapeId> = p.slide(s2).unwrap().shapes.iter().map(|x| x.id).collect();
    assert_eq!(shapes.len(), 3);
    assert_eq!(p.shape_transform(s2, shapes[0]).unwrap().x, 838_200);
    assert_eq!(p.shape_transform(s2, shapes[2]).unwrap().x, 6_172_200);
    let body = p
        .char_format(TextLoc::shape(s2, shapes[1]).at(0, 0))
        .unwrap();
    assert_eq!(body.size, 56);
    assert_eq!(
        p.para_format(TextLoc::shape(s2, shapes[1]), 0)
            .unwrap()
            .bullet,
        Some(Bullet::Char("•".into()))
    );
    p.apply(&SlideOp::InsertText {
        at: TextLoc::shape(s, title).at(0, 0),
        text: RichText::plain("नमस्ते Nexis", CharFormat::default()),
    })
    .unwrap();
    let bytes = file.save(&p).unwrap();
    assert_eq!(crate::save_new(&p).unwrap(), bytes);
    let (q, _) = open(&bytes).unwrap();
    assert_eq!(q.slide_ids().len(), 2);
    assert_eq!(
        q.slide(q.slide_ids()[0]).unwrap().title().as_deref(),
        Some("नमस्ते Nexis")
    );
    let ct = part_text(&bytes, "/[Content_Types].xml");
    assert!(ct.contains("/ppt/slides/slide1.xml") && ct.contains("/ppt/slides/slide2.xml"));
}
