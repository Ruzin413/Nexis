//! Shapes, tables and the look of slides, against known places and values.

use std::sync::Arc;

use ed_ai_tools::SlideTools;
use ed_model::doc::{Color, Media, Theme};
use ed_model::history::{Document, History};
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    AutoShape, Background, Geometry, Layout, Master, Placeholder, PlaceholderKind, Presentation,
    Shape, ShapeId, ShapeKind, Slide, SlideId, SlideSize, TextBody, TextLoc, Transform,
    TransitionKind,
};
use ed_model::suggest::Suggestions;
use serde_json::{Value, json};

const WIDTH: i64 = 12_192_000;
const HEIGHT: i64 = 6_858_000;

fn place(kind: PlaceholderKind, index: u32, t: Transform) -> Shape {
    let mut s = Shape::new(
        ShapeId(500 + u64::from(index)),
        "",
        ShapeKind::Auto(AutoShape {
            geometry: Geometry::Rect,
            text: Some(TextBody::default()),
            text_box: false,
            connector: false,
        }),
    );
    s.placeholder = Some(Placeholder { kind, index });
    s.transform = Some(t);
    s
}

/// Three slides with a title across the top and an empty place below it.
fn deck() -> (Presentation, Vec<SlideId>) {
    let mut pres = Presentation::new(SlideSize::WIDESCREEN);
    let master = pres.add_master(Master::new(Theme::default()));
    let layout = pres
        .add_layout(Layout {
            name: "Title and Content".into(),
            kind: None,
            master,
            background: Background::Inherit,
            shapes: vec![
                place(
                    PlaceholderKind::Title,
                    0,
                    Transform::new(838_200, 300_000, 10_515_600, 1_000_000),
                ),
                place(
                    PlaceholderKind::Body,
                    1,
                    Transform::new(838_200, 1_825_625, 10_515_600, 4_351_338),
                ),
            ],
            show_master_shapes: true,
            color_map: None,
            source: None,
        })
        .unwrap();
    // A picture of 4 by 1 dots.
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend([0, 0, 0, 4, 0, 0, 0, 1]);
    let picture = Media {
        content_type: "image/png".into(),
        bytes: Arc::from(png),
    };
    pres.media.insert("/ppt/media/logo.png".into(), picture);
    let mut ids = Vec::new();
    for title in ["One", "दुई", "Three"] {
        let op = pres.add_slide(layout, ids.len()).unwrap();
        let SlideOp::InsertSlide { id, slide, .. } = &op else {
            panic!()
        };
        let (id, shape) = (*id, slide.shapes[0].id);
        pres.apply(&op).unwrap();
        pres.apply(&SlideOp::SetText {
            loc: TextLoc::shape(id, shape),
            body: Some(Box::new(TextBody::plain(title))),
        })
        .unwrap();
        ids.push(id);
    }
    (pres, ids)
}

/// Runs calls, and checks accepting and undoing.
fn run(pres: &Presentation, calls: &[(&str, Value)]) -> (Presentation, Vec<Value>) {
    let mut list = Suggestions::new();
    let mut tools = SlideTools::new(pres.clone(), &mut list, "AI");
    let answers = calls
        .iter()
        .map(|(name, args)| match tools.call(name, &args.to_string()) {
            Ok(v) => v,
            Err(e) => panic!("{name} {args}: {e}"),
        })
        .collect();
    let shown = tools.scratch().clone();
    let mut real = pres.clone();
    let mut history = History::new();
    list.accept_all(&mut real, &mut history).unwrap();
    assert_eq!(real, shown);
    history.undo(&mut real).unwrap();
    assert_eq!(&real, pres);
    (shown, answers)
}

fn refused(pres: &Presentation, name: &str, args: Value) -> String {
    let mut list = Suggestions::new();
    let mut tools = SlideTools::new(pres.clone(), &mut list, "AI");
    let error = tools.call(name, &args.to_string()).unwrap_err();
    assert_eq!(tools.scratch(), pres);
    error
}

fn box_of(pres: &Presentation, slide: SlideId, shape: &Shape) -> Transform {
    pres.shape_transform(slide, shape.id).unwrap()
}

/// Every shape on the slide and none over another.
fn tidy(pres: &Presentation, slide: SlideId) {
    let shapes: &Vec<Shape> = &pres.slide(slide).unwrap().shapes;
    let boxes: Vec<Transform> = shapes.iter().map(|s| box_of(pres, slide, s)).collect();
    for (i, a) in boxes.iter().enumerate() {
        assert!(a.x >= 0 && a.y >= 0, "{a:?}");
        assert!(a.x + a.width <= WIDTH && a.y + a.height <= HEIGHT, "{a:?}");
        for b in &boxes[i + 1..] {
            let apart = a.x + a.width <= b.x
                || b.x + b.width <= a.x
                || a.y + a.height <= b.y
                || b.y + b.height <= a.y;
            assert!(apart, "{a:?} and {b:?}");
        }
    }
}

fn slide(pres: &Presentation, id: SlideId) -> &Slide {
    pres.slide(id).unwrap()
}

#[test]
fn shapes_share_the_free_space() {
    let (pres, ids) = deck();
    for count in [1usize, 2, 3, 4, 6, 8] {
        let one = json!({"kind": "rounded", "paragraphs": ["Plan", "नमस्ते"]});
        let args = json!({"slide": ids[0].0, "shapes": vec![one; count]});
        let (new, answers) = run(&pres, &[("add_shapes", args)]);
        tidy(&new, ids[0]);
        let shapes = &slide(&new, ids[0]).shapes;
        // The title stays; the empty place makes room.
        assert_eq!(shapes.len(), count + 1);
        assert_eq!(shapes[0].text().unwrap().to_plain(), "One");
        assert_eq!(shapes[1].text().unwrap().to_plain(), "Plan\nनमस्ते");
        let first = box_of(&new, ids[0], &shapes[1]);
        for s in &shapes[1..] {
            let t = box_of(&new, ids[0], s);
            assert!((t.width - first.width).abs() <= 1 && (t.height - first.height).abs() <= 1);
        }
        let made = answers[0]["shapes"].as_array().map_or(0, Vec::len);
        assert_eq!(made, count);
    }
}

#[test]
fn an_area_is_kept_free_of_overlaps() {
    let (pres, ids) = deck();
    let add = |areas: &[(&str, &str)]| {
        let shapes: Vec<Value> = areas
            .iter()
            .map(|(c, r)| json!({"kind": "rectangle", "area": {"columns": c, "rows": r}}))
            .collect();
        json!({"slide": ids[1].0, "shapes": shapes})
    };
    let (new, _) = run(
        &pres,
        &[("add_shapes", add(&[("1-6", "4-12"), ("7-12", "4-12")]))],
    );
    tidy(&new, ids[1]);
    let on_title = refused(&pres, "add_shapes", add(&[("1-6", "1-5")]));
    assert!(on_title.contains("cover the title"), "{on_title}");
    assert!(on_title.contains("largest free area"), "{on_title}");
    let twice = refused(
        &pres,
        "add_shapes",
        add(&[("1-6", "4-12"), ("6-12", "4-12")]),
    );
    assert!(twice.contains("cover shape 1 of this call"), "{twice}");
    let outside = refused(&pres, "add_shapes", add(&[("1-13", "4-12")]));
    assert!(outside.contains("from 1 to 12"), "{outside}");
    let many = json!({"slide": ids[0].0, "shapes": vec![json!({"kind": "rectangle"}); 30]});
    let full = refused(&pres, "add_shapes", many);
    assert!(full.contains("no room for 30"), "{full}");
}

#[test]
fn text_gets_a_size_that_fits() {
    let (pres, ids) = deck();
    let size = |words: usize| {
        let text = "word ".repeat(words);
        let args = json!({"slide": ids[0].0, "shapes": [
            {"kind": "text", "paragraphs": [text], "area": {"columns": "1-4", "rows": "4-6"}},
        ]});
        let (new, _) = run(&pres, &[("add_shapes", args)]);
        let shape = slide(&new, ids[0]).shapes.last().unwrap().clone();
        shape.text().unwrap().paragraphs[0].end.size.unwrap()
    };
    // Half points: 18 points for a few words, less for more.
    assert_eq!(size(5), 36);
    assert!(size(35) < 36);
    let long = json!({"slide": ids[0].0, "shapes": [
        {"kind": "text", "paragraphs": ["word ".repeat(400)], "area": {"columns": "1-4", "rows": "4-6"}},
    ]});
    let error = refused(&pres, "add_shapes", long);
    assert!(error.contains("does not fit"), "{error}");
}

#[test]
fn a_table_fits_the_slide() {
    let (pres, ids) = deck();
    let rows = json!([
        ["City", "Shops", "Rent"],
        ["Kathmandu", 3, 1200],
        ["पोखरा", 1, null]
    ]);
    let args = json!({"slide": ids[0].0, "shapes": {"kind": "table", "rows": rows}});
    let (new, answers) = run(&pres, &[("add_shapes", args)]);
    tidy(&new, ids[0]);
    let shape = &slide(&new, ids[0]).shapes[1];
    let table = shape.table().unwrap();
    let text = |r: usize, c: usize| table.cell(r, c).unwrap().text.to_plain();
    assert_eq!((table.rows.len(), table.columns.len()), (3, 3));
    assert_eq!((text(0, 0), text(1, 1)), ("City".into(), "3".into()));
    assert_eq!((text(2, 0), text(2, 2)), ("पोखरा".into(), String::new()));
    let t = shape.transform.unwrap();
    assert_eq!(table.columns.iter().sum::<i64>(), t.width);
    assert_eq!(table.rows.iter().map(|r| r.height).sum::<i64>(), t.height);

    let id = answers[0]["shapes"][0]["shape"].as_u64().unwrap();
    let more: Vec<Value> = (0..8).map(|i| json!([format!("Row {i}"), i])).collect();
    let args = json!({"slide": ids[0].0, "shape": id, "table_rows": more});
    let (new, _) = run(&new, &[("change_shapes", args)]);
    tidy(&new, ids[0]);
    let table = slide(&new, ids[0]).shapes[1].table().unwrap();
    assert_eq!((table.rows.len(), table.columns.len()), (8, 2));
    assert_eq!(table.cell(7, 0).unwrap().text.to_plain(), "Row 7");
    let long = vec![json!(["a"]); 21];
    let args = json!({"slide": ids[1].0, "shapes": {"kind": "table", "rows": long}});
    let error = refused(&pres, "add_shapes", args);
    assert!(error.contains("1 to 20 rows"), "{error}");
}

#[test]
fn pictures_of_the_file_keep_their_shape() {
    let (pres, ids) = deck();
    let args =
        |name: &str| json!({"slide": ids[0].0, "shapes": {"kind": "picture", "picture": name}});
    let (new, _) = run(&pres, &[("add_shapes", args("/ppt/media/logo.png"))]);
    tidy(&new, ids[0]);
    let t = slide(&new, ids[0]).shapes[1].transform.unwrap();
    // Four times as wide as high.
    assert!((t.width - 4 * t.height).abs() <= 4, "{t:?}");
    let error = refused(&pres, "add_shapes", args("cat.jpg"));
    assert!(error.contains("/ppt/media/logo.png"), "{error}");
}

#[test]
fn shapes_move_change_colour_and_go() {
    let (pres, ids) = deck();
    let two = json!({"slide": ids[0].0, "shapes": [
        {"kind": "rectangle", "paragraphs": ["Dark"], "fill_color": "#102030"},
        {"kind": "rectangle", "paragraphs": ["Pale"], "fill_color": "#FFEECC"},
    ]});
    let (new, answers) = run(&pres, &[("add_shapes", two)]);
    let id = |i: usize| answers[0]["shapes"][i]["shape"].as_u64().unwrap();
    let ink = |i: usize| {
        let shape = new.shape(ids[0], ShapeId(id(i))).unwrap();
        let format = &shape.text().unwrap().paragraphs[0].end;
        new.rgb(ids[0], format.color.as_ref().unwrap())
    };
    // White on dark, black on pale.
    assert_eq!((ink(0), ink(1)), (0xFFFFFF, 0x000000));

    let over =
        json!({"slide": ids[0].0, "shape": id(0), "area": {"columns": "7-12", "rows": "4-8"}});
    let error = refused(&new, "change_shapes", over);
    assert!(error.contains("would cover the shape"), "{error}");
    let changes = json!({"changes": [
        {"slide": ids[0].0, "shape": id(1), "delete": true},
        {"slide": ids[0].0, "shape": id(0), "area": {"columns": "1-12", "rows": "4-6"}, "fill_color": "accent2"},
    ]});
    let format = json!({"slide": ids[0].0, "shape": id(0), "find": "Da", "bold": true, "size": 20, "align": "right"});
    let (last, _) = run(&new, &[("change_shapes", changes), ("format_text", format)]);
    tidy(&last, ids[0]);
    let shapes = &slide(&last, ids[0]).shapes;
    assert_eq!(shapes.len(), 2);
    // Accent 2 of the Office theme is orange.
    let ed_model::slides::Paint::Solid(color) = last.shape_fill(ids[0], shapes[1].id) else {
        panic!("no fill");
    };
    assert_eq!(color, 0xED7D31);
    let text = &shapes[1].text().unwrap().paragraphs[0];
    let spans: Vec<(usize, Option<bool>)> = (text.text.spans.iter())
        .map(|s| (s.len, s.format.bold))
        .collect();
    assert_eq!(spans, [(2, Some(true)), (2, None)]);
    assert_eq!(text.format.align, Some(ed_model::doc::Align::Right));
}

#[test]
fn slides_get_a_look_and_an_order() {
    let (pres, ids) = deck();
    let all = json!({"transition": "fade"});
    let one = json!({"slides": [ids[1].0], "hidden": true, "notes": "Pause here.\nThen go on."});
    let pale = json!({"slide": ids[0].0, "fill": "#FFF8E7"});
    let blue = json!({"slide": ids[1].0, "fill": ["#000080", "#0000FF"]});
    let order = json!({"slides": [ids[2].0, ids[0].0], "after": 0});
    let (new, answers) = run(
        &pres,
        &[
            ("edit_slides", all),
            ("edit_slides", one),
            ("move_slides", order),
            ("set_background", pale),
            ("set_background", blue),
        ],
    );
    assert_eq!(new.slide_ids(), [ids[2], ids[0], ids[1]]);
    assert_eq!(
        answers[2]["slides_in_order"],
        json!([ids[2].0, ids[0].0, ids[1].0])
    );
    let (first, second) = (slide(&new, ids[0]), slide(&new, ids[1]));
    assert_eq!(first.background, Background::Solid(Color::Rgb(0xFFF8E7)));
    assert!(second.background_detail.is_some() && second.hidden && !first.hidden);
    assert_eq!(second.notes.as_deref(), Some("Pause here.\nThen go on."));
    for id in &ids {
        let kind = slide(&new, *id).transition.as_ref().map(|t| &t.kind);
        assert!(matches!(kind, Some(TransitionKind::Fade { .. })));
    }
    let (moved, _) = run(
        &pres,
        &[(
            "move_slides",
            json!({"slides": [ids[0].0], "after": ids[2].0}),
        )],
    );
    assert_eq!(moved.slide_ids(), [ids[1], ids[2], ids[0]]);
    let notes = refused(&pres, "edit_slides", json!({"notes": "Hi"}));
    assert!(notes.contains("one slide"), "{notes}");
}

#[test]
fn a_theme_changes_every_slide() {
    let (pres, _) = deck();
    let args =
        json!({"accents": ["#1B5E20", "teal"], "dark": "#222222", "heading_font": "Georgia"});
    let (new, _) = run(&pres, &[("set_theme", args)]);
    let theme = &new.masters.values().next().unwrap().theme;
    assert_eq!(theme.colors[4..6], [0x1B5E20, 0x008080]);
    assert_eq!((theme.colors[0], theme.colors[6]), (0x222222, 0xA5A5A5));
    assert_eq!(
        (theme.major.latin.as_str(), theme.minor.latin.as_str()),
        ("Georgia", "Calibri")
    );
    let pale = refused(&pres, "set_theme", json!({"dark": "#EEEEEE"}));
    assert!(pale.contains("too alike"), "{pale}");
}
