//! Pictures, charts and shapes in files. `shapes.docx` was made by Word.

use super::*;
use crate::DocxFile;
use ed_model::slides::{Gradient, GradientShape, GradientStop, LineEnds, Shadow};
use ed_shapes::{Dash, EndKind, EndSize, LineEnd};

fn word_file() -> (Vec<u8>, Doc, DocxFile) {
    let bytes = data_file("shapes.docx");
    let (doc, file) = open(&bytes).unwrap();
    (bytes, doc, file)
}

/// The objects of the first paragraph with their places.
fn objects(doc: &Doc) -> Vec<(Pos, Inline)> {
    let id = doc.body()[0];
    let p = doc.paragraph(id).unwrap();
    let all = p.text.objects_at();
    all.map(|(at, o)| (Pos::new(id, at), o.clone())).collect()
}

fn picture(doc: &Doc, n: usize) -> (Pos, Image) {
    match objects(doc).swap_remove(n) {
        (at, Inline::Image(i)) => (at, i),
        other => panic!("{other:?}"),
    }
}

pub(super) fn shape(doc: &Doc, n: usize) -> (Pos, Shape) {
    match objects(doc).swap_remove(n) {
        (at, Inline::Shape(s)) => (at, s),
        other => panic!("{other:?}"),
    }
}

pub(super) fn swap(doc: &mut Doc, at: Pos, new: Inline) {
    for op in doc.replace_object(at, new).unwrap() {
        doc.apply(&op).unwrap();
    }
}

fn box_texts(doc: &Doc, id: BoxId) -> Vec<String> {
    let ids = doc.blocks_within(Container::Box(id)).into_iter();
    ids.filter_map(|b| Some(doc.paragraph(b)?.text.text.clone()))
        .collect()
}

/// Apart from the markup they came from.
fn bare(o: &Inline) -> Inline {
    let mut o = o.clone();
    match &mut o {
        Inline::Image(i) => i.origin = None,
        Inline::Shape(s) => s.origin = None,
        _ => {}
    }
    o
}

const PT: Emu = 12_700;

#[test]
fn reads_the_shapes_of_word() {
    let (bytes, doc, file) = word_file();
    let all = objects(&doc);
    assert_eq!(all.len(), 4);
    let (_, pic) = picture(&doc, 0);
    // 72 points wide, of which 18 were cut off the left at Word's own scale.
    assert_eq!((pic.width, pic.height), (274_320, 72 * PT));
    assert_eq!(
        pic.crop,
        Crop {
            left: 70_000,
            ..Crop::default()
        }
    );
    let p = pic.placement.unwrap();
    assert_eq!((p.wrap, p.side), (Wrap::Tight, WrapSide::Both));
    assert_eq!((p.from_x, p.x), (FromX::Margin, Place::Center));
    assert_eq!((p.from_y, p.y), (FromY::Paragraph, Place::At(150 * PT)));
    assert_eq!(p.distance, [114_300, 0, 114_300, 0]);

    let (_, line) = shape(&doc, 1);
    assert_eq!(line.form, "line");
    assert_eq!(line.flip, [false, true]);
    assert_eq!(line.fill, ShapeFill::None);
    let red = ShapeLine {
        color: Color::Rgb(0xFF_0000),
        width: 3 * PT,
        ..ShapeLine::default()
    };
    assert_eq!(line.line, Some(red));
    assert_eq!(line.text, None);
    assert_eq!(line.placement.unwrap().wrap, Wrap::Front);

    let (_, round) = shape(&doc, 2);
    assert_eq!(round.form, "roundRect");
    assert_eq!((round.width, round.height), (120 * PT, 50 * PT));
    assert_eq!(round.rotation, 30 * 60_000);
    assert_eq!(round.placement.unwrap().wrap, Wrap::Behind);
    let theme = |color, shade| Color::Theme {
        color,
        tint: None,
        shade,
    };
    assert_eq!(
        round.fill,
        ShapeFill::Solid(theme(ThemeColor::Accent1, None))
    );
    // Darkened to 15 %. Word wrote only `<a:lnRef idx="2">`: the second line
    // of the theme, which is one point thick.
    let edge = ShapeLine {
        color: theme(ThemeColor::Accent1, Some(38)),
        width: PT,
        themed: Some(2),
        ..ShapeLine::default()
    };
    assert_eq!(round.line, Some(edge));
    assert_eq!(round.text_color, Some(theme(ThemeColor::Light1, None)));
    assert_eq!(round.text_place, Place::Center);
    assert_eq!(box_texts(&doc, round.text.unwrap()), ["round"]);

    let (_, text) = shape(&doc, 3);
    assert_eq!(text.description, "a box");
    assert_eq!(text.fill, ShapeFill::None);
    assert_eq!(text.insets, [91_440, 45_720, 91_440, 45_720]);
    let boxed = text.text.unwrap();
    assert_eq!(box_texts(&doc, boxed), ["in a box बाकस", "second"]);
    assert_eq!(doc.body().len(), 1, "the text of shapes is not in the body");
    let saved = file.save(&doc).unwrap();
    assert!(changed_parts(&bytes, &saved).is_empty());
}

#[test]
fn an_edit_in_a_box_changes_nothing_else() {
    let (bytes, mut doc, file) = word_file();
    let (_, s) = shape(&doc, 3);
    let id = Container::Box(s.text.unwrap());
    let second = doc.children(id).unwrap()[1];
    doc.apply(&DocOp::InsertText {
        at: Pos::new(second, 6),
        text: RichText::plain(" लाइन", CharFormat::default()),
    })
    .unwrap();
    let saved = file.save(&doc).unwrap();
    assert_eq!(changed_parts(&bytes, &saved), ["/word/document.xml"]);
    let (before, after) = (
        part_text(&bytes, "/word/document.xml"),
        part_text(&saved, "/word/document.xml"),
    );
    // The old form of this one is gone, since it has the old text.
    assert_eq!(before.matches("<mc:Fallback>").count(), 3);
    assert_eq!(after.matches("<mc:Fallback>").count(), 2);
    assert_eq!(after.matches("second").count(), 1);
    let first = |x: &str| {
        let at = x.find("in a box").unwrap();
        let p = x[..at].rfind("<w:p ").unwrap();
        x[p..at + x[at..].find("</w:p>").unwrap()].to_string()
    };
    assert_eq!(first(&before), first(&after));
    let (again, _) = open(&saved).unwrap();
    let (_, s) = shape(&again, 3);
    let texts = box_texts(&again, s.text.unwrap());
    assert_eq!(texts, ["in a box बाकस", "second लाइन"]);
    let kept: Vec<Inline> = objects(&again).iter().map(|o| bare(&o.1)).collect();
    let was: Vec<Inline> = objects(&doc).iter().map(|o| bare(&o.1)).collect();
    assert_eq!(kept, was);
}

#[test]
fn a_picture_gets_another_size_and_place() {
    let (_, mut doc, file) = word_file();
    let (at, mut pic) = picture(&doc, 0);
    pic.width = 100 * PT;
    pic.crop = Crop {
        right: 10_000,
        ..Crop::default()
    };
    pic.rotation = -90 * 60_000;
    pic.description = "घर \"A\" & B".into();
    let p = pic.placement.as_mut().unwrap();
    p.wrap = Wrap::TopAndBottom;
    p.y = Place::At(0);
    swap(&mut doc, at, Inline::Image(pic.clone()));
    let saved = file.save(&doc).unwrap();
    let xml = part_text(&saved, "/word/document.xml");
    assert!(xml.contains("useLocalDpi"), "what is not known stays");
    assert!(xml.contains(r#"<wp:align>center</wp:align>"#));
    let (mut doc, file) = open(&saved).unwrap();
    let (at, now) = picture(&doc, 0);
    assert_eq!(bare(&Inline::Image(now.clone())), bare(&Inline::Image(pic)));

    // Into the line, and out again.
    let mut inline = now.clone();
    inline.placement = None;
    swap(&mut doc, at, Inline::Image(inline.clone()));
    let saved = file.save(&doc).unwrap();
    let xml = part_text(&saved, "/word/document.xml");
    assert_eq!(xml.matches("<wp:inline ").count(), 1);
    let (mut doc, file) = open(&saved).unwrap();
    let (at, read) = picture(&doc, 0);
    assert_eq!(
        bare(&Inline::Image(read.clone())),
        bare(&Inline::Image(inline))
    );
    let out = Image {
        placement: Some(Placement {
            wrap: Wrap::Square,
            side: WrapSide::Largest,
            from_x: FromX::Page,
            x: Place::At(914_400),
            from_y: FromY::Margin,
            y: Place::End,
            distance: [1, 2, 3, 4],
            order: 7,
        }),
        ..read
    };
    swap(&mut doc, at, Inline::Image(out.clone()));
    let (doc, _) = open(&file.save(&doc).unwrap()).unwrap();
    assert_eq!(
        bare(&Inline::Image(picture(&doc, 0).1)),
        bare(&Inline::Image(out))
    );
}

#[test]
fn a_shape_gets_another_look() {
    let (_, mut doc, file) = word_file();
    let (at, mut s) = shape(&doc, 2);
    s.form = "cloud".into();
    s.fill = ShapeFill::Solid(Color::Theme {
        color: ThemeColor::Accent2,
        tint: Some(102),
        shade: None,
    });
    s.line = Some(ShapeLine {
        color: Color::Rgb(0x12_3456),
        width: 2 * PT,
        ..ShapeLine::default()
    });
    s.rotation = 0;
    s.flip = [true, false];
    s.text_color = Some(Color::Rgb(0));
    s.text_place = Place::End;
    s.grow = true;
    s.insets[3] = 0;
    s.warp = Some(ed_model::slides::Warp::new("textArchUp"));
    s.width = 200 * PT;
    swap(&mut doc, at, Inline::Shape(s.clone()));
    // The line loses its colour, the box its text.
    let (at, mut line) = shape(&doc, 1);
    line.line = None;
    line.fill = ShapeFill::Solid(Color::Rgb(0xFF));
    swap(&mut doc, at, Inline::Shape(line.clone()));
    let (at, mut text) = shape(&doc, 3);
    text.text = None;
    swap(&mut doc, at, Inline::Shape(text.clone()));
    let saved = file.save(&doc).unwrap();
    let (again, _) = open(&saved).unwrap();
    let bare = |s: &Shape| Shape {
        origin: None,
        text: None,
        ..s.clone()
    };
    assert_eq!(bare(&shape(&again, 2).1), bare(&s));
    assert_eq!(bare(&shape(&again, 1).1), bare(&line));
    assert_eq!(shape(&again, 3).1.text, None);
    assert_eq!(
        box_texts(&again, shape(&again, 2).1.text.unwrap()),
        ["round"]
    );
}

fn placed(wrap: Wrap, x: Emu, y: Emu) -> Option<Placement> {
    Some(Placement {
        wrap,
        x: Place::At(x),
        y: Place::At(y),
        ..Placement::default()
    })
}

/// A new document with a floating picture, a text box, an arrow and a shape
/// in the header.
pub(super) fn made_here() -> Doc {
    let mut doc = blank();
    let body = doc.body()[0];
    let words = "Text runs around what is here. यो पाठ चित्रको वरिपरि जान्छ। ".repeat(12);
    let mut p = RichText::plain(&words, CharFormat::default());
    let image = Image {
        media: "dot".into(),
        width: 72 * PT,
        height: 36 * PT,
        crop: Crop {
            bottom: 50_000,
            ..Crop::default()
        },
        placement: placed(Wrap::Square, 200 * PT, 10 * PT),
        description: "a dot".into(),
        ..Image::default()
    };
    p.push_object(Inline::Image(image), CharFormat::default());
    let media = Media {
        content_type: "image/png".into(),
        bytes: Arc::from(PNG),
    };
    doc.media.insert("dot".into(), media);
    let start = Pos::new(body, 0);
    doc.apply(&DocOp::InsertText { at: start, text: p })
        .unwrap();
    let boxed = Shape {
        placement: placed(Wrap::Square, 0, 80 * PT),
        description: "note".into(),
        grow: true,
        ..Shape::default()
    };
    let (_, ops) = doc
        .insert_shape(start, boxed, Some("बाकस one\ntwo & <three>"))
        .unwrap();
    ops.iter().for_each(|op| drop(doc.apply(op).unwrap()));
    let arrow = Shape {
        form: "rightArrow".into(),
        fill: ShapeFill::Solid(Color::Rgb(0x00_B0F0)),
        line: None,
        placement: placed(Wrap::Behind, 300 * PT, 100 * PT),
        rotation: 45 * 60_000,
        text_color: Some(Color::Rgb(0xFF_FFFF)),
        text_place: Place::Center,
        warp: Some(ed_model::slides::Warp {
            name: "textWave1".into(),
            adjusts: vec![("adj1".into(), 20_000), ("adj2".into(), 0)],
        }),
        ..Shape::default()
    };
    let (_, ops) = doc.insert_shape(start, arrow, Some("arrow")).unwrap();
    ops.iter().for_each(|op| drop(doc.apply(op).unwrap()));
    let header = HeaderPlace::new(Section::Last, HeaderKind::Header, HeaderPages::Default);
    let text = Block::Paragraph(Paragraph::new("header", ParaFormat::default()));
    let id = doc.append(Container::Header(header), text).unwrap();
    let plain = Shape {
        form: "no such form".into(),
        placement: None,
        width: 20 * PT,
        height: 10 * PT,
        ..Shape::default()
    };
    let (_, ops) = doc.insert_shape(Pos::new(id, 0), plain, None).unwrap();
    ops.iter().for_each(|op| drop(doc.apply(op).unwrap()));
    doc
}

#[test]
fn new_shapes_are_read_back() {
    let doc = made_here();
    let saved = save_new(&doc).unwrap();
    let (again, file) = open(&saved).unwrap();
    let was = objects(&doc);
    let now = objects(&again);
    assert_eq!((was.len(), now.len()), (3, 3));
    for ((a, x), (b, y)) in was.iter().zip(&now) {
        assert_eq!(a.offset, b.offset);
        match (x, y) {
            (Inline::Shape(x), Inline::Shape(y)) => {
                assert!(!y.name.is_empty());
                let bare = |s: &Shape| Shape {
                    origin: None,
                    text: None,
                    name: String::new(),
                    ..s.clone()
                };
                assert_eq!(bare(x), bare(y));
                assert_eq!(
                    box_texts(&doc, x.text.unwrap()),
                    box_texts(&again, y.text.unwrap())
                );
            }
            (Inline::Image(x), Inline::Image(y)) => {
                assert_eq!(doc.media[&x.media], again.media[&y.media]);
                assert!(y.name.starts_with("Picture "));
                let x = Image {
                    media: y.media.clone(),
                    name: y.name.clone(),
                    ..x.clone()
                };
                assert_eq!(
                    x,
                    *match &bare(&Inline::Image(y.clone())) {
                        Inline::Image(y) => y,
                        _ => unreachable!(),
                    }
                );
            }
            other => panic!("{other:?}"),
        }
    }
    let header = part_text(&saved, "/word/header1.xml");
    assert!(header.contains(r#"prst="rect""#) && !header.contains("no such form"));
    let same = file.save(&again).unwrap();
    assert!(changed_parts(&saved, &same).is_empty());
}

/// Everything a picture and a shape can be given.
fn dressed(image: &mut Image, shape: &mut Shape) {
    let accent = Color::Theme {
        color: ThemeColor::Accent2,
        tint: Some(102),
        shade: None,
    };
    let arrow = LineEnd {
        kind: EndKind::Stealth,
        width: EndSize::Large,
        length: EndSize::Small,
    };
    let shadow = Shadow {
        color: accent.clone(),
        alpha: 60_000,
        blur: 5 * PT,
        distance: 4 * PT,
        direction: 45 * 60_000,
    };
    image.name = "The \"dot\"".into();
    image.decorative = true;
    image.line = Some(ShapeLine {
        color: accent.clone(),
        width: 3 * PT,
        dash: Dash::SysDash,
        ..ShapeLine::default()
    });
    image.form = Some("ellipse".into());
    image.tone = Tone {
        bright: 20_000,
        contrast: -30_000,
        gray: true,
    };
    image.shadow = Some(shadow.clone());
    shape.name = "यो बाकस".into();
    shape.description = "a sign".into();
    shape.decorative = true;
    shape.hidden = true;
    shape.form = "rightArrow".into();
    shape.adjusts = vec![("adj1".into(), 30_000), ("adj2".into(), 70_000)];
    let stop = |position, color, alpha| GradientStop {
        position,
        color,
        alpha,
    };
    shape.fill = ShapeFill::Gradient(Gradient {
        stops: vec![
            stop(0, accent, 100_000),
            stop(100_000, Color::Rgb(0xFF), 50_000),
        ],
        shape: GradientShape::Linear { angle: 5_400_000 },
    });
    shape.line = Some(ShapeLine {
        dash: Dash::LongDashDot,
        ends: LineEnds {
            start: arrow,
            end: LineEnd::default(),
        },
        ..ShapeLine::default()
    });
    shape.shadow = Some(shadow);
}

/// The first picture and the first shape.
fn pair(doc: &Doc) -> [(Pos, Inline); 2] {
    let all = objects(doc);
    let first = |f: fn(&Inline) -> bool| all.iter().find(|o| f(&o.1)).unwrap().clone();
    [
        first(|o| matches!(o, Inline::Image(_))),
        first(|o| matches!(o, Inline::Shape(_))),
    ]
}

#[test]
fn looks_are_written_kept_and_taken_away() {
    let (_, word, kept) = word_file();
    let new = made_here();
    let made = open(&save_new(&new).unwrap()).unwrap();
    // In a file of Word and in one made here.
    for (mut doc, file) in [(word, kept), made] {
        let [(at, a), (to, b)] = pair(&doc);
        let (Inline::Image(image), Inline::Shape(shape)) = (&a, &b) else {
            panic!()
        };
        let (mut i, mut s) = (image.clone(), shape.clone());
        dressed(&mut i, &mut s);
        swap(&mut doc, at, Inline::Image(i.clone()));
        swap(&mut doc, to, Inline::Shape(s.clone()));
        let saved = file.save(&doc).unwrap();
        let (mut again, file) = open(&saved).unwrap();
        let [x, y] = pair(&again).map(|o| bare(&o.1));
        assert_eq!(x, bare(&Inline::Image(i)));
        let boxed = |o: &Inline| match o {
            Inline::Shape(s) => Shape {
                text: None,
                origin: None,
                ..s.clone()
            },
            other => panic!("{other:?}"),
        };
        assert_eq!(boxed(&y), boxed(&Inline::Shape(s)));
        let xml = part_text(&saved, "/word/document.xml");
        assert_eq!(
            xml.matches("C183D7F6-B498-43B3-948B-1728B52AA6E4").count(),
            2
        );
        // Saved again without a change, nothing changes.
        assert!(changed_parts(&saved, &file.save(&again).unwrap()).is_empty());
        // And back to what it was.
        let [(_, x), (_, y)] = pair(&again);
        swap(&mut again, at, with_origin(&a, &x));
        swap(&mut again, to, with_origin(&b, &y));
        let saved = file.save(&again).unwrap();
        let (last, _) = open(&saved).unwrap();
        let [x, y] = pair(&last).map(|o| bare(&o.1));
        assert_eq!(x, bare(&a));
        assert_eq!(boxed(&y), boxed(&b));
        let xml = part_text(&saved, "/word/document.xml");
        assert!(!xml.contains("C183D7F6") && !xml.contains("a:lum "));
    }
}

/// `like`, as it is after it was read from the file that `now` is in.
fn with_origin(like: &Inline, now: &Inline) -> Inline {
    match (like.clone(), now.clone()) {
        (Inline::Image(a), Inline::Image(b)) => Inline::Image(Image {
            origin: b.origin,
            media: b.media,
            ..a
        }),
        (Inline::Shape(a), Inline::Shape(b)) => Inline::Shape(Shape {
            origin: b.origin,
            text: b.text,
            ..a
        }),
        other => panic!("{other:?}"),
    }
}

/// For a look at them in Word.
pub(super) fn looks() -> Vec<u8> {
    let (doc, file) = open(&save_new(&made_here()).unwrap()).unwrap();
    let mut doc = doc;
    let [(at, a), (to, b)] = pair(&doc);
    let (Inline::Image(mut i), Inline::Shape(mut s)) = (a, b) else {
        panic!()
    };
    dressed(&mut i, &mut s);
    s.hidden = false;
    swap(&mut doc, at, Inline::Image(i));
    swap(&mut doc, to, Inline::Shape(s));
    file.save(&doc).unwrap()
}

/// A bar chart, as small as Word takes it.
const CHART: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><c:chart><c:autoTitleDeleted val="1"/><c:plotArea><c:layout/><c:barChart><c:barDir val="col"/><c:grouping val="clustered"/><c:varyColors val="0"/><c:ser><c:idx val="0"/><c:order val="0"/><c:cat><c:strLit><c:ptCount val="2"/><c:pt idx="0"><c:v>क</c:v></c:pt><c:pt idx="1"><c:v>b</c:v></c:pt></c:strLit></c:cat><c:val><c:numLit><c:formatCode>General</c:formatCode><c:ptCount val="2"/><c:pt idx="0"><c:v>3</c:v></c:pt><c:pt idx="1"><c:v>5</c:v></c:pt></c:numLit></c:val></c:ser><c:axId val="1"/><c:axId val="2"/></c:barChart><c:catAx><c:axId val="1"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="b"/><c:crossAx val="2"/></c:catAx><c:valAx><c:axId val="2"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="l"/><c:crossAx val="1"/></c:valAx></c:plotArea><c:plotVisOnly val="1"/></c:chart></c:chartSpace>"#;

fn chart(text: &str) -> Media {
    Media {
        content_type: CHART_TYPE.into(),
        bytes: Arc::from(text.as_bytes()),
    }
}

pub(super) fn with_chart() -> Doc {
    let mut doc = blank();
    doc.media.insert("new chart".into(), chart(CHART));
    let mut text = RichText::plain("chart ", CharFormat::default());
    let image = Image {
        media: "new chart".into(),
        width: 300 * PT,
        height: 200 * PT,
        ..Image::default()
    };
    text.push_object(Inline::Image(image), CharFormat::default());
    let at = Pos::new(doc.body()[0], 0);
    doc.apply(&DocOp::InsertText { at, text }).unwrap();
    doc
}

#[test]
fn charts_are_kept_changed_and_made() {
    let saved = save_new(&with_chart()).unwrap();
    assert_eq!(part_text(&saved, "/word/charts/chart1.xml"), CHART);
    // Give it a workbook, as Word does.
    let mut p = Package::open(&saved).unwrap();
    let part = "/word/charts/chart1.xml";
    p.set_part("/word/embeddings/b.xlsx", "application/x", b"book".to_vec())
        .unwrap();
    p.add_relationship(Some(part), rel("rId1", "package", "../embeddings/b.xlsx"))
        .unwrap();
    let bytes = p.save().unwrap();
    let (mut doc, file) = open(&bytes).unwrap();
    let (at, c) = picture(&doc, 0);
    assert_eq!(c.media, part);
    assert!(doc.media[&c.media].is_chart());
    assert_eq!((c.width, c.height), (300 * PT, 200 * PT));
    let same = file.save(&doc).unwrap();
    assert!(changed_parts(&bytes, &same).is_empty());

    // Other data: the workbook goes with the new part.
    let new = CHART.replace("<c:v>5</c:v>", "<c:v>9</c:v>");
    doc.media.insert("edited".into(), chart(&new));
    let c = Image {
        media: "edited".into(),
        height: 100 * PT,
        ..c
    };
    swap(&mut doc, at, Inline::Image(c));
    let saved = file.save(&doc).unwrap();
    let p = Package::open(&saved).unwrap();
    let part = "/word/charts/chart2.xml";
    assert_eq!(p.part(part), Some(new.as_bytes()));
    let rels = p.relationships(Some(part)).unwrap();
    assert_eq!(rels.len(), 1);
    assert_eq!(
        ed_opc::resolve_target(Some(part), &rels[0].target).unwrap(),
        "/word/embeddings/b.xlsx"
    );
    let (again, _) = open(&saved).unwrap();
    let (_, c) = picture(&again, 0);
    assert_eq!((c.media.as_str(), c.height), (part, 100 * PT));
}

#[test]
fn the_workbook_of_a_chart_is_in_the_file() {
    let book = |bytes: &[u8]| Media {
        content_type: BOOK_TYPE.into(),
        bytes: Arc::from(bytes),
    };
    let mut doc = with_chart();
    let key = workbook_key("new chart");
    doc.media.insert(key, book(b"PK first"));
    let saved = save_new(&doc).unwrap();
    let part = "/word/charts/chart1.xml";
    let at = "/word/embeddings/Microsoft_Excel_Worksheet.xlsx";
    let p = Package::open(&saved).unwrap();
    assert_eq!(p.part(at), Some(&b"PK first"[..]));
    assert_eq!(p.content_type(at), Some(BOOK_TYPE));
    let rels = p.relationships(Some(part)).unwrap();
    let named = format!("r:id=\"{}\"><c:autoUpdate val=\"0\"/>", rels[0].id);
    assert!(part_text(&saved, part).contains(&named));

    let (mut doc, file) = open(&saved).unwrap();
    assert_eq!(doc.media[&workbook_key(part)], book(b"PK first"));
    assert!(changed_parts(&saved, &file.save(&doc).unwrap()).is_empty());

    // Other numbers: nothing of the old ones stays in the file.
    let (at, c) = picture(&doc, 0);
    let mut new = doc.media[part].clone();
    let text = std::str::from_utf8(&new.bytes).unwrap();
    new.bytes = Arc::from(text.replace("<c:v>5</c:v>", "<c:v>9</c:v>").as_bytes());
    doc.media.insert("edited".into(), new.clone());
    doc.media.insert(workbook_key("edited"), book(b"PK second"));
    let media = "edited".into();
    swap(&mut doc, at, Inline::Image(Image { media, ..c }));
    let saved = file.save(&doc).unwrap();
    let p = Package::open(&saved).unwrap();
    let has = |word: &str| -> Vec<&[u8]> {
        let names = p.part_names();
        let names = names.into_iter().filter(|n| n.contains(word));
        names
            .filter(|n| !n.ends_with(".rels"))
            .filter_map(|n| p.part(n))
            .collect()
    };
    assert_eq!(has("/charts/"), [&new.bytes[..]]);
    assert_eq!(has("/embeddings/"), [b"PK second"]);
    let (again, _) = open(&saved).unwrap();
    let (_, c) = picture(&again, 0);
    assert_eq!(again.media[&workbook_key(&c.media)], book(b"PK second"));
}

#[test]
fn odd_shapes_survive() {
    let (bytes, _, _) = word_file();
    let xml = part_text(&bytes, "/word/document.xml");
    let with = |xml: String| {
        let mut p = Package::open(&bytes).unwrap();
        let name = "/word/document.xml";
        let kind = p.content_type(name).unwrap().to_string();
        p.set_part(name, &kind, xml.into_bytes()).unwrap();
        let bytes = p.save().unwrap();
        let (doc, file) = open(&bytes).unwrap();
        let saved = file.save(&doc).unwrap();
        assert!(changed_parts(&bytes, &saved).is_empty());
        (doc, file)
    };
    // A box in a box, a field that is open around a box, a box without a
    // paragraph, and an empty `spPr` that everything goes into.
    let start = xml.find("<mc:AlternateContent>").unwrap();
    let end = xml.rfind("</mc:AlternateContent>").unwrap() + "</mc:AlternateContent>".len();
    let all = &xml[start..end];
    let nested = xml.replace("<w:t>round</w:t>", &format!("{all}<w:t>round</w:t>"));
    let (doc, _) = with(nested);
    let round = shape(&doc, 2).1.text.unwrap();
    let id = doc.children(Container::Box(round)).unwrap()[0];
    let inner = &doc.paragraph(id).unwrap().text;
    // The line has no text, but is a shape in a shape all the same.
    assert!(inner.objects.iter().all(|o| matches!(o, Inline::Opaque(_))));

    let field = xml.replacen(
        "<w:r><w:rPr><w:noProof/></w:rPr><mc:AlternateContent>",
        r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:rPr><w:noProof/></w:rPr><mc:AlternateContent>"#,
        1,
    );
    assert_ne!(field, xml);
    let (mut doc, file) = with(field);
    let first = doc.body()[0];
    let text = RichText::plain("x", CharFormat::default());
    let at = Pos::new(first, 0);
    doc.apply(&DocOp::InsertText { at, text }).unwrap();
    open(&file.save(&doc).unwrap()).unwrap();

    let from = xml.find("<w:txbxContent>").unwrap();
    let to = xml.find("</w:txbxContent>").unwrap();
    let (doc, _) = with(format!("{}{}", &xml[..from + 15], &xml[to..]));
    assert_eq!(shape(&doc, 2).1.text, None);

    let from = xml.find("<wps:spPr>").unwrap();
    let to = xml.find("</wps:spPr>").unwrap() + "</wps:spPr>".len();
    let (mut doc, file) = with(format!("{}<wps:spPr/>{}", &xml[..from], &xml[to..]));
    let (at, s) = shape(&doc, 1);
    let new = Shape {
        form: "ellipse".into(),
        fill: ShapeFill::Solid(Color::Rgb(1)),
        line: None,
        ..s
    };
    swap(&mut doc, at, Inline::Shape(new.clone()));
    let (doc, _) = open(&file.save(&doc).unwrap()).unwrap();
    assert_eq!(
        bare(&Inline::Shape(shape(&doc, 1).1)),
        bare(&Inline::Shape(new))
    );
}

/// Word's file with its picture in the line, and one shape with
/// another look and text.
pub(super) fn edited() -> Vec<u8> {
    let (_, mut doc, file) = word_file();
    let (at, mut pic) = picture(&doc, 0);
    pic.placement = None;
    swap(&mut doc, at, Inline::Image(pic));
    let (at, mut s) = shape(&doc, 2);
    s.form = "cloud".into();
    s.fill = ShapeFill::Solid(Color::Rgb(0xFF_FF00));
    s.text_color = Some(Color::Rgb(0));
    s.rotation = 0;
    s.width = 200 * PT;
    let p = s.placement.as_mut().unwrap();
    (p.wrap, p.y) = (Wrap::TopAndBottom, Place::At(100 * PT));
    let id = Container::Box(s.text.unwrap());
    swap(&mut doc, at, Inline::Shape(s));
    let first = doc.children(id).unwrap()[0];
    let text = RichText::plain("not ", CharFormat::default());
    let at = Pos::new(first, 0);
    doc.apply(&DocOp::InsertText { at, text }).unwrap();
    file.save(&doc).unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(150))]

    /// Whatever the markup of a drawing says, reading it and writing changes
    /// of it end in a file or an error.
    #[test]
    fn corrupted_drawings_never_panic(
        cut in 0..4usize,
        offset in any::<usize>(),
        junk in "[a-zA-Z0-9<>/=\" -]{0,12}",
    ) {
        let bytes = data_file("shapes.docx");
        let mut p = Package::open(&bytes).unwrap();
        let name = "/word/document.xml";
        let xml = part_text(&bytes, name);
        let from = xml.find("<w:body>").unwrap();
        let mut at = from + offset % (xml.len() - from);
        while !xml.is_char_boundary(at) {
            at -= 1;
        }
        let mut end = (at + cut * 7).min(xml.len());
        while !xml.is_char_boundary(end) {
            end += 1;
        }
        let new = format!("{}{junk}{}", &xml[..at], &xml[end..]);
        let kind = p.content_type(name).unwrap().to_string();
        p.set_part(name, &kind, new.into_bytes()).unwrap();
        if let Ok((mut doc, file)) = open(&p.save().unwrap()) {
            for id in doc.body().to_vec() {
                let Some(p) = doc.paragraph(id).cloned() else { continue };
                for (at, o) in p.text.objects_at() {
                    let mut o = o.clone();
                    match &mut o {
                        Inline::Image(i) => {
                            i.width /= 2;
                            i.crop.top = 5;
                            i.placement = i.placement.is_none().then(Placement::default);
                        }
                        Inline::Shape(s) => *s = Shape {
                            text: s.text,
                            origin: s.origin.clone(),
                            grow: !s.grow,
                            ..Shape::default()
                        },
                        _ => {}
                    }
                    swap(&mut doc, Pos::new(id, at), o);
                }
            }
            if let Ok(saved) = file.save(&doc) {
                prop_assert!(open(&saved).is_ok());
            }
        }
    }
}
