//! Groups, and shapes with an outline of their own. `groups.docx` was saved
//! by Word.

use super::*;
use ed_model::slides::CustomForm;

const MAIN: &str = "/word/document.xml";

fn group(doc: &Doc) -> (Pos, Shape) {
    let id = doc.body()[0];
    let p = doc.paragraph(id).unwrap();
    let found = p.text.objects_at().find_map(|(at, o)| match o {
        Inline::Shape(s) if s.group.is_some() => Some((Pos::new(id, at), s.clone())),
        _ => None,
    });
    found.expect("a group")
}

fn swap(doc: &mut Doc, at: Pos, new: Shape) {
    for op in doc.replace_object(at, Inline::Shape(new)).unwrap() {
        doc.apply(&op).unwrap();
    }
}

/// The names of all parts, with the text in them.
fn parts(doc: &Doc, s: &Shape) -> Vec<(String, String)> {
    let mut out = Vec::new();
    s.each_part(&mut |o| {
        let (name, id) = match o {
            Inline::Shape(s) => (s.name.clone(), s.text),
            Inline::Image(i) => (i.name.clone(), None),
            _ => return,
        };
        let blocks = id.map(|id| doc.blocks_within(Container::Box(id)));
        let text = blocks
            .into_iter()
            .flatten()
            .filter_map(|b| doc.paragraph(b));
        out.push((name, text.map(|p| p.text.text.clone()).collect()));
    });
    out
}

/// Without the numbers of the texts and the markup it came from.
fn bare(s: &Shape) -> Shape {
    let mut s = Shape {
        origin: None,
        ..s.clone()
    };
    s.each_part_mut(&mut |o| {
        if let Inline::Shape(s) = o {
            s.text = s.text.map(|_| BoxId(0));
        }
    });
    s
}

fn names(s: &Shape) -> Vec<&str> {
    let parts = &s.group.as_ref().unwrap().parts;
    parts
        .iter()
        .map(|p| match &p.object {
            Inline::Shape(s) => s.name.as_str(),
            Inline::Image(i) => i.name.as_str(),
            _ => "",
        })
        .collect()
}

#[test]
fn reads_the_groups_of_word() {
    let (doc, _) = open(&data_file("groups.docx")).unwrap();
    let (_, s) = group(&doc);
    assert_eq!(
        (s.name.as_str(), s.width, s.height),
        ("Outer", 3_600_000, 1_800_000)
    );
    assert_eq!(names(&s), ["First", "Own", "Inner", "Flipped"]);
    let all = parts(&doc, &s);
    let texts: Vec<(&str, &str)> = all.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let expected = [
        ("First", "First text"),
        ("Own", ""),
        ("Inner", ""),
        ("Left", "Left"),
        ("Right", ""),
        ("Flipped", "Flipped"),
    ];
    assert_eq!(texts, expected);
    let g = s.group.as_ref().unwrap();
    let Inline::Shape(own) = &g.parts[1].object else {
        panic!();
    };
    assert_eq!((g.parts[1].x, g.parts[1].y), (0, 1_000_000));
    assert_eq!(own.form, CUSTOM_FORM);
    let custom = own.custom.as_ref().unwrap();
    assert!(custom.raw.starts_with("<a:custGeom>"), "{}", custom.raw);
    let Inline::Shape(inner) = &g.parts[2].object else {
        panic!();
    };
    assert_eq!((inner.rotation, inner.width), (1_800_000, 1_800_000));
    let space = inner.group.as_ref().unwrap().space;
    assert_eq!(space, [0, 0, 3_600_000, 1_800_000]);
    let Inline::Shape(flipped) = &g.parts[3].object else {
        panic!();
    };
    assert_eq!(flipped.flip, [false, true]);
    assert_eq!(doc.box_shapes().len(), 3);
}

#[test]
fn a_change_in_a_group_leaves_the_rest_as_word_wrote_it() {
    let bytes = data_file("groups.docx");
    let (mut doc, file) = open(&bytes).unwrap();
    assert_eq!(
        part_text(&file.save(&doc).unwrap(), MAIN),
        part_text(&bytes, MAIN)
    );

    let (at, mut s) = group(&doc);
    let g = s.group.as_mut().unwrap();
    g.parts[0].x = 100_000;
    let id = match &mut g.parts[0].object {
        Inline::Shape(first) => {
            first.fill = ShapeFill::Solid(Color::Rgb(0x11_22_33));
            first.rotation = 600_000;
            first.name = "Renamed".into();
            first.text.unwrap()
        }
        _ => panic!(),
    };
    s.width = 7_200_000;
    swap(&mut doc, at, s.clone());
    let block = doc.blocks_within(Container::Box(id))[0];
    let op = DocOp::InsertText {
        at: Pos::new(block, 0),
        text: RichText::plain("My ", CharFormat::default()),
    };
    doc.apply(&op).unwrap();

    let saved = file.save(&doc).unwrap();
    let main = part_text(&saved, MAIN);
    assert!(
        main.contains(r#"<a:ext cx="7200000" cy="1800000"/><a:chOff"#),
        "{main}"
    );
    let (again, _) = open(&saved).unwrap();
    let (_, now) = group(&again);
    assert_eq!(bare(&now), bare(&s));
    assert_eq!(
        parts(&again, &now)[0],
        ("Renamed".into(), "My First text".into())
    );
    // What Word wrote for the other parts is still there.
    let old = part_text(&bytes, MAIN);
    let inner = |xml: &str| {
        let from = xml.find("<wpg:grpSp>").unwrap();
        xml[from..xml.find("</wpg:grpSp>").unwrap()].to_string()
    };
    assert_eq!(inner(&main), inner(&old));
}

#[test]
fn a_group_with_fewer_and_other_parts_is_written_anew() {
    let (mut doc, file) = open(&data_file("groups.docx")).unwrap();
    let (at, mut s) = group(&doc);
    let png = Media {
        content_type: "image/png".into(),
        bytes: Arc::from(&b"not looked at"[..]),
    };
    doc.media.insert("new.png".into(), png);
    let g = s.group.as_mut().unwrap();
    g.parts.remove(0);
    let picture = Image {
        media: "new.png".into(),
        width: 500_000,
        height: 400_000,
        name: "A picture".into(),
        description: "What it \"shows\"".into(),
        ..Image::default()
    };
    g.parts.push(GroupPart {
        x: 10_000,
        y: 20_000,
        object: Inline::Image(picture),
    });
    swap(&mut doc, at, s.clone());
    let saved = file.save(&doc).unwrap();
    let (again, file) = open(&saved).unwrap();
    let (_, now) = group(&again);
    assert_eq!(names(&now), ["Own", "Inner", "Flipped", "A picture"]);
    let mut like = bare(&s);
    let Inline::Image(i) = &now.group.as_ref().unwrap().parts[3].object else {
        panic!();
    };
    assert_eq!(&*again.media[&i.media].bytes, b"not looked at");
    if let Inline::Image(l) = &mut like.group.as_mut().unwrap().parts[3].object {
        l.media = i.media.clone();
    }
    assert_eq!(bare(&now), like);
    assert_eq!(parts(&again, &now)[2], ("Left".into(), "Left".into()));
    // And the new markup is kept from then on.
    assert_eq!(
        part_text(&file.save(&again).unwrap(), MAIN),
        part_text(&saved, MAIN)
    );
}

#[test]
fn an_outline_of_its_own_is_written() {
    use ed_shapes::{Custom, CustomCmd, CustomPath, Fill, Value};
    let at = |x: f64, y: f64| [Value::Number(x), Value::Number(y)];
    let custom = Custom {
        paths: vec![CustomPath {
            w: 10.0,
            h: 10.0,
            fill: Fill::Normal,
            stroke: true,
            cmds: vec![
                CustomCmd::MoveTo(at(0.0, 0.0)),
                CustomCmd::LineTo(at(10.0, 5.0)),
                CustomCmd::LineTo(at(0.0, 10.0)),
                CustomCmd::Close,
            ],
        }],
        ..Custom::default()
    };
    let shape = Shape {
        form: CUSTOM_FORM.into(),
        custom: Some(CustomForm::new(&custom)),
        name: "Own".into(),
        ..Shape::default()
    };
    let mut doc = blank();
    let first = doc.body()[0];
    let (_, ops) = doc
        .insert_shape(Pos::new(first, 0), shape.clone(), None)
        .unwrap();
    for op in &ops {
        doc.apply(op).unwrap();
    }
    let (again, _) = open(&save_new(&doc).unwrap()).unwrap();
    let p = again.paragraph(again.body()[0]).unwrap();
    let Some(Inline::Shape(now)) = p.text.objects.first() else {
        panic!();
    };
    assert_eq!(now.custom, shape.custom);
    assert_eq!(now.form, CUSTOM_FORM);
}
