//! Pictures, shapes and text boxes.

use super::*;

/// Applies the operations and checks that their inverses undo them.
fn run(doc: &mut Doc, ops: &[DocOp]) {
    let before = doc.clone();
    let mut after = doc.clone();
    let inverses: Vec<DocOp> = ops.iter().map(|op| after.apply(op).unwrap()).collect();
    *doc = after.clone();
    for i in inverses.iter().rev() {
        after.apply(i).unwrap();
    }
    assert_eq!(after, before);
}

fn one_line() -> (Doc, BlockId) {
    let mut doc = Doc::default();
    let id = doc.append(Container::Body, para("नमस्ते world")).unwrap();
    (doc, id)
}

#[test]
fn a_picture_leaves_the_line_and_comes_back() {
    let (mut doc, id) = one_line();
    doc.media.insert(
        "m".into(),
        Media {
            content_type: "image/png".into(),
            bytes: Arc::from(&b"png"[..]),
        },
    );
    let at = Pos::new(id, "नमस्ते".len());
    let format = CharFormat {
        bold: Some(true),
        ..CharFormat::default()
    };
    let mut text = RichText::default();
    text.push_object(image("m"), format.clone());
    run(&mut doc, &[DocOp::InsertText { at, text }]);
    let inline = doc.clone();
    let Some(Inline::Image(picture)) = doc.object_at(at).cloned() else {
        panic!("no picture");
    };
    let moved = Inline::Image(Image {
        crop: Crop {
            left: 25_000,
            ..Crop::default()
        },
        placement: Some(Placement {
            wrap: Wrap::Behind,
            x: Place::Center,
            ..Placement::default()
        }),
        width: 100,
        ..picture.clone()
    });
    let ops = doc.replace_object(at, moved.clone()).unwrap();
    run(&mut doc, &ops);
    assert_eq!(doc.object_at(at), Some(&moved));
    assert_eq!(
        doc.object_at(at).unwrap().placement().unwrap().wrap,
        Wrap::Behind
    );
    let p = doc.paragraph(id).unwrap();
    assert_eq!(p.text.text, format!("नमस्ते{OBJECT} world"));
    assert_eq!(p.text.format_at(at.offset), Some(&format));
    assert!(doc.replace_object(at, moved).unwrap().is_empty());
    let ops = doc.replace_object(at, Inline::Image(picture)).unwrap();
    run(&mut doc, &ops);
    assert_eq!(doc, inline);
    assert_eq!(
        doc.replace_object(Pos::new(id, 0), image("m")),
        Err(DocError::NoObject(Pos::new(id, 0)))
    );
}

#[test]
fn a_text_box_is_a_story_of_its_own() {
    let (mut doc, id) = one_line();
    let plain = doc.clone();
    let at = Pos::new(id, 0);
    let (boxed, ops) = doc
        .insert_shape(at, Shape::default(), Some("एक\ntwo"))
        .unwrap();
    let boxed = boxed.unwrap();
    run(&mut doc, &ops);
    let inside = doc.children(Container::Box(boxed)).unwrap().to_vec();
    assert_eq!(inside.len(), 2);
    assert_eq!(text_of(&doc, inside[1]), "two");
    assert_eq!(doc.story(inside[0]), Some(Container::Box(boxed)));
    assert_eq!(doc.body(), [id]);
    assert_eq!(doc.box_shapes()[&boxed], at);
    assert!(doc.stories().contains(&Container::Box(boxed)));

    // Its text is edited like any other.
    let there = Pos::new(inside[0], 0);
    let text = RichText::plain("x", CharFormat::default());
    run(&mut doc, &[DocOp::InsertText { at: there, text }]);
    assert_eq!(text_of(&doc, inside[0]), "xएक");
    // There are no shapes in shapes.
    assert_eq!(
        doc.insert_shape(there, Shape::default(), None),
        Err(DocError::NoAnchorHere(inside[0]))
    );

    // A second one has a container of its own; a plain shape has none.
    let (second, ops) = doc.insert_shape(at, Shape::default(), Some("b")).unwrap();
    run(&mut doc, &ops);
    assert_ne!(second.unwrap(), boxed);
    let (none, ops) = doc.insert_shape(at, Shape::default(), None).unwrap();
    assert_eq!(none, None);
    run(&mut doc, &ops);
    for _ in 0..3 {
        let ops = doc.delete_object(at).unwrap();
        run(&mut doc, &ops);
    }
    assert_eq!(doc, plain);
}

#[test]
fn a_copied_text_box_has_text_of_its_own() {
    let (mut doc, id) = one_line();
    let at = Pos::new(id, 0);
    let (boxed, ops) = doc
        .insert_shape(at, Shape::default(), Some("original"))
        .unwrap();
    run(&mut doc, &ops);
    let boxed = boxed.unwrap();
    let cell = doc.new_cell_id();
    let row = Row {
        cells: vec![Cell::new(cell)],
        ..Row::default()
    };
    let table = Table {
        grid: vec![2000],
        rows: vec![row],
        ..Table::default()
    };
    doc.append(Container::Box(boxed), Block::Table(table))
        .unwrap();
    doc.append(Container::Cell(cell), para("in a cell"))
        .unwrap();
    let (copy, op) = doc.copy_box(boxed).unwrap();
    run(&mut doc, &[op]);
    assert_ne!(copy, boxed);
    let texts = |doc: &Doc, b: BoxId| -> Vec<String> {
        let ids = doc.blocks_within(Container::Box(b)).into_iter();
        ids.filter_map(|b| Some(doc.paragraph(b)?.text.text.clone()))
            .collect()
    };
    assert_eq!(texts(&doc, copy), ["original", "in a cell"]);
    let first = doc.children(Container::Box(copy)).unwrap()[0];
    let text = RichText::plain("a copy of the ", CharFormat::default());
    let at = Pos::new(first, 0);
    run(&mut doc, &[DocOp::InsertText { at, text }]);
    assert_eq!(texts(&doc, copy)[0], "a copy of the original");
    assert_eq!(texts(&doc, boxed)[0], "original");
    assert!(doc.copy_box(BoxId(99)).is_none());
}
