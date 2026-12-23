use super::*;
use crate::history::Document;
use crate::slides::tests::{Sample, sample};

fn changes(ours: &Presentation, theirs: &Presentation) -> Vec<(ChangeKind, bool)> {
    let mut out = Vec::new();
    for c in compare(ours, theirs) {
        match c {
            SlideChange::Changed { changes, more, .. } => {
                assert!(!more);
                out.extend(changes.iter().map(|c| (c.kind, c.alone)));
            }
            other => panic!("{other:?}"),
        }
    }
    out
}

/// Takes all there is, and says that nothing is left.
fn take_all(ours: &mut Presentation, theirs: &Presentation) {
    for c in compare(ours, theirs) {
        if let SlideChange::Changed {
            ours: a,
            theirs: b,
            changes,
            ..
        } = c
        {
            for c in &changes {
                for op in ours.take_change(theirs, (a, b), c) {
                    ours.apply(&op).unwrap();
                }
            }
        }
    }
    assert_eq!(compare(ours, theirs), []);
    let slides = ours.slide_ids().iter().map(|id| ours.slide(*id).unwrap());
    for s in slides.flat_map(|s| &s.shapes) {
        s.check().unwrap();
    }
}

#[test]
fn the_same_presentation_has_no_differences() {
    let s = sample();
    assert_eq!(compare(&s.pres, &s.pres), []);
}

#[test]
fn text_place_and_look_are_told_apart_and_taken() {
    let Sample {
        pres: mut ours,
        slide,
        title,
        text_box,
        picture,
        table,
        ..
    } = sample();
    let mut theirs = ours.clone();
    let body = theirs.shape(slide, title).unwrap().text().cloned();
    let mut body = body.unwrap();
    body.paragraphs[0] = SlidePara::new("नयाँ title");
    let place = Transform::new(1, 2, 300, 400);
    for op in [
        SlideOp::SetText {
            loc: TextLoc::shape(slide, title),
            body: Some(Box::new(body)),
        },
        SlideOp::SetTransform {
            slide,
            shape: picture,
            transform: Some(place),
        },
        SlideOp::SetFill {
            slide,
            shape: text_box,
            fill: Some(Fill::Solid(Color::Rgb(0x12_3456))),
        },
        SlideOp::DeleteShape {
            slide,
            shape: table,
        },
        SlideOp::SetNotes {
            slide,
            notes: Some("Say this".into()),
        },
    ] {
        theirs.apply(&op).unwrap();
    }
    assert_eq!(
        changes(&ours, &theirs),
        [
            (ChangeKind::Text, true),
            (ChangeKind::Look, true),
            (ChangeKind::Place, true),
            (ChangeKind::Deleted, true),
            (ChangeKind::Notes, true),
        ]
    );
    take_all(&mut ours, &theirs);
    assert_eq!(
        ours.slide(slide).unwrap().title().as_deref(),
        Some("नयाँ title")
    );
    assert_eq!(ours.shape(slide, picture).unwrap().transform, Some(place));
    assert!(ours.shape(slide, table).is_none());
}

#[test]
fn a_picture_of_another_file_brings_its_bytes() {
    let Sample {
        pres: mut ours,
        slide,
        picture,
        ..
    } = sample();
    let mut theirs = ours.clone();
    // Another picture under the name of ours.
    let key = "/ppt/media/image1.png".to_string();
    theirs.media.get_mut(&key).unwrap().bytes = Arc::from(&b"other"[..]);
    assert_eq!(changes(&ours, &theirs), [(ChangeKind::Look, true)]);
    take_all(&mut ours, &theirs);
    let shape = ours.shape(slide, picture).unwrap();
    let now = &ours.media[shape.media()[0]];
    assert_eq!(&now.bytes[..], b"other");
    assert_eq!(&ours.media[&key].bytes[..], b"png");
}

#[test]
fn slides_are_paired_when_some_are_new_gone_or_moved() {
    let Sample {
        pres: mut ours,
        slide,
        layout,
        ..
    } = sample();
    let titled = |p: &mut Presentation, title: &str| {
        let op = p.add_slide(layout, p.slide_ids().len()).unwrap();
        p.apply(&op).unwrap();
        let id = *p.slide_ids().last().unwrap();
        let shape = p.slide(id).unwrap().shapes[0].id;
        let loc = TextLoc::shape(id, shape);
        let body = Some(Box::new(TextBody::plain(title)));
        p.apply(&SlideOp::SetText { loc, body }).unwrap();
        id
    };
    let one = titled(&mut ours, "One");
    let two = titled(&mut ours, "Two");
    let three = titled(&mut ours, "Three");
    let mut theirs = ours.clone();
    let new = titled(&mut theirs, "New");
    theirs.apply(&SlideOp::DeleteSlide { id: two }).unwrap();
    let op = theirs.move_slide_op(three, 0).unwrap();
    theirs.apply(&op).unwrap();
    assert_eq!(
        compare(&ours, &theirs),
        [
            SlideChange::Moved {
                ours: three,
                theirs: three
            },
            SlideChange::Added { theirs: new },
            SlideChange::Deleted { ours: two },
        ]
    );
    assert_eq!(slide_before(&ours, &theirs, new), Some(one));
    assert_eq!(slide_before(&ours, &theirs, three), None);
    assert_eq!(slide_before(&ours, &theirs, slide), Some(three));
}

#[test]
fn a_slide_with_another_title_is_still_the_same() {
    let Sample {
        pres: ours,
        slide,
        title,
        ..
    } = sample();
    let mut theirs = ours.clone();
    let body = Some(Box::new(TextBody::plain("Something else")));
    let loc = TextLoc::shape(slide, title);
    theirs.apply(&SlideOp::SetText { loc, body }).unwrap();
    let all = compare(&ours, &theirs);
    assert!(
        matches!(&all[..], [SlideChange::Changed { ours, .. }] if *ours == slide),
        "{all:?}"
    );
}

#[test]
fn languages_and_markup_are_no_difference() {
    let Sample {
        pres: ours,
        slide,
        title,
        ..
    } = sample();
    let mut theirs = ours.clone();
    let loc = TextLoc::shape(slide, title);
    let mut body = theirs.text(loc).unwrap().clone();
    for s in &mut body.paragraphs[0].text.spans {
        s.format.language = Some("ne-NP".into());
    }
    body.paragraphs[0].format.origin = Some("<a:pPr/>".into());
    let body = Some(Box::new(body));
    theirs.apply(&SlideOp::SetText { loc, body }).unwrap();
    assert_eq!(compare(&ours, &theirs), []);
}
