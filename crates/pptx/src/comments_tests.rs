use ed_model::history::Document;
use ed_model::slide_ops::SlideOp;
use proptest::prelude::*;

use super::*;
use crate::look_tests::check_package;
use crate::tests::data_file;
use crate::{PptxFile, open};

/// Made by PowerPoint 365: two slides with a comment each, the first with a
/// reply.
fn sample() -> (Presentation, PptxFile) {
    open(&data_file("comments.pptx")).unwrap()
}

fn reopen(file: &PptxFile, p: &Presentation) -> (Presentation, PptxFile, Package) {
    let saved = file.save(p).unwrap();
    check_package(&saved);
    let (q, f) = open(&saved).unwrap();
    (q, f, Package::open(&saved).unwrap())
}

fn remark(text: &str) -> Remark {
    Remark {
        id: CommentId::random(),
        author: Arc::new(CommentAuthor::new("Sita Gurung")),
        created: 1_797_941_375_531,
        text: text.into(),
    }
}

/// What a comment says, without how its author is written in the file.
fn said(c: &Comment) -> Vec<(CommentId, String, String, i64)> {
    c.remarks()
        .map(|r| (r.id, r.author.name.clone(), r.text.clone(), r.created))
        .collect()
}

#[test]
fn the_comments_of_powerpoint() {
    let (p, _) = sample();
    let all: Vec<_> = p.comments().map(|(_, c)| c).collect();
    assert_eq!(all.len(), 2);
    let first = all[0];
    assert_eq!(first.first.text, "Please check the title");
    assert_eq!(first.first.author.name, "Asha Rai");
    assert_eq!(first.first.author.initials, "AR");
    // It was put at 12 by 24 points.
    assert_eq!(first.at, (152_400, 304_800));
    assert!(!first.resolved);
    assert_eq!(first.replies.len(), 1);
    assert_eq!(first.replies[0].text, "Done, thank you");
    assert_eq!(first.replies[0].author.name, "Bikash Lama");
    assert_eq!(all[1].first.text, "वार्षिक प्रतिवेदन हेर्नुहोस्");
    assert!(first.first.created > 1_797_000_000_000);
}

#[test]
fn times_and_ids_are_written_as_read() {
    // 2026-12-22T12:09:35Z is 1797941375 (`date -u -d`).
    let t = "2026-12-22T12:09:35.531";
    assert_eq!(read_time(t), Some(1_797_941_375_531));
    assert_eq!(write_time(1_797_941_375_531), t);
    assert_eq!(read_time("2010-05-03T10:12:33Z"), Some(1_272_881_553_000));
    for bad in [
        "",
        "2026-12-22",
        "2026-13-01T00:00:00",
        "x-1-1T1:1:1",
        "2026-00-10T00:00:00",
    ] {
        assert_eq!(read_time(bad), None, "{bad}");
    }
    let id = "{BD21B8F7-5E37-459D-A892-31E9A9C9C14A}";
    assert_eq!(guid(read_guid(id).unwrap()), id);
    assert_eq!(read_guid("{BD21B8F7-5E37-459D-A892-31E9A9C9C14}"), None);
}

#[test]
fn unchanged_comments_keep_their_bytes() {
    let (mut p, file) = sample();
    let slide = p.slide_ids()[1];
    p.apply(&SlideOp::SetNotes {
        slide,
        notes: Some("note".into()),
    })
    .unwrap();
    let before = Package::open(&data_file("comments.pptx")).unwrap();
    let (q, _, after) = reopen(&file, &p);
    for name in before.part_names() {
        if name.contains("omment") || name.ends_with("authors.xml") {
            assert_eq!(before.part(name), after.part(name), "{name}");
        }
    }
    assert_eq!(p.comments().count(), q.comments().count());
}

#[test]
fn comments_are_answered_changed_and_deleted() {
    let (mut p, file) = sample();
    let slide = p.slide_ids()[0];
    let old = p.slide(slide).unwrap().comments[0].clone();
    let kept = old.replies[0].id;
    let op = p.edit_comment(slide, old.id(), |c| {
        c.resolved = true;
        c.at = (5, 6);
        c.replies.push(remark("धन्यवाद <&>"));
    });
    p.apply(&op.unwrap()).unwrap();
    let new = Comment {
        first: remark("line one\nline two"),
        at: (70_000, 80_000),
        resolved: false,
        replies: vec![remark("answer")],
    };
    let op = p.add_comment(slide, new).unwrap();
    p.apply(&op).unwrap();
    let (mut q, file, package) = reopen(&file, &p);
    let (now, want) = (
        &q.slide(slide).unwrap().comments,
        &p.slide(slide).unwrap().comments,
    );
    assert_eq!(now.len(), 2);
    for (a, b) in now.iter().zip(want) {
        assert_eq!(said(a), said(b));
        assert_eq!((a.at, a.resolved), (b.at, b.resolved));
    }
    // One entry for the new author, however often they wrote.
    let authors = String::from_utf8(package.part("/ppt/authors.xml").unwrap().to_vec()).unwrap();
    assert_eq!(authors.matches("Sita Gurung").count(), 2, "{authors}");

    // Again, now with an author who is known; a reply goes, a text changes.
    let op = q.edit_comment(slide, old.id(), |c| {
        c.resolved = false;
        c.first.text = "Changed".into();
        c.replies.retain(|r| r.id != kept);
        c.replies.push(remark("more"));
    });
    q.apply(&op.unwrap()).unwrap();
    let (r, file, package) = reopen(&file, &q);
    let now = &r.slide(slide).unwrap().comments[0];
    assert_eq!(said(now), said(&q.slide(slide).unwrap().comments[0]));
    assert!(!now.resolved);
    let authors = String::from_utf8(package.part("/ppt/authors.xml").unwrap().to_vec()).unwrap();
    assert_eq!(authors.matches("Sita Gurung").count(), 2, "{authors}");

    // Without comments the slide has no part for them and does not name one.
    let mut r = r;
    r.apply(&SlideOp::SetComments {
        slide,
        comments: Vec::new(),
    })
    .unwrap();
    let (s, _, package) = reopen(&file, &r);
    assert!(s.slide(slide).unwrap().comments.is_empty());
    let markup = package.part("/ppt/slides/slide1.xml").unwrap();
    assert!(!String::from_utf8_lossy(markup).contains("commentRel"));
    let parts = package.part_names();
    assert_eq!(
        parts.iter().filter(|n| n.contains("modernComment")).count(),
        1
    );
}

#[test]
fn new_and_copied_slides_have_comments_of_their_own() {
    let (mut p, file) = sample();
    let slide = p.slide_ids()[0];
    let op = p.duplicate_slide(slide).unwrap();
    p.apply(&op).unwrap();
    let layout = p.slide(slide).unwrap().layout;
    let op = p.add_slide(layout, 3).unwrap();
    p.apply(&op).unwrap();
    let last = p.slide_ids()[3];
    let c = Comment {
        first: remark("on a new slide"),
        at: (1, 2),
        resolved: false,
        replies: Vec::new(),
    };
    let op = p.add_comment(last, c).unwrap();
    p.apply(&op).unwrap();
    let (q, _, package) = reopen(&file, &p);
    let counts: Vec<usize> = q
        .slide_ids()
        .iter()
        .map(|s| q.slide(*s).unwrap().comments.len())
        .collect();
    assert_eq!(counts, [1, 1, 1, 1]);
    let texts: Vec<_> = q.comments().map(|(_, c)| c.first.text.as_str()).collect();
    assert_eq!(texts[0], texts[1]);
    assert_eq!(texts[3], "on a new slide");
    // The new slide is named by its number in the presentation.
    let numbers = package.part_names();
    assert!(
        numbers
            .iter()
            .any(|n| n.starts_with("/ppt/comments/modernComment_103_")),
        "{numbers:?}"
    );
}

/// The same file as PowerPoint 2016 writes it, by the examples of
/// ECMA-376 (19.4) and [MS-PPTX] (`p15:threadingInfo`).
fn old_file() -> Vec<u8> {
    let mut p = Package::open(&data_file("comments.pptx")).unwrap();
    let rel = |p: &mut Package, from: &str, wanted: &str, target: &str| {
        for r in p.relationships(Some(from)).unwrap() {
            if r.rel_type.starts_with(REL) {
                p.remove_relationship(Some(from), &r.id).unwrap();
            }
        }
        let r = Relationship {
            id: "rId77".into(),
            rel_type: format!("{}{wanted}", crate::REL_BASE),
            target: target.into(),
            external: false,
        };
        p.add_relationship(Some(from), r).unwrap();
    };
    rel(
        &mut p,
        "/ppt/presentation.xml",
        "commentAuthors",
        "commentAuthors.xml",
    );
    rel(
        &mut p,
        "/ppt/slides/slide1.xml",
        "comments",
        "../comments/comment1.xml",
    );
    rel(
        &mut p,
        "/ppt/slides/slide2.xml",
        "comments",
        "../comments/comment2.xml",
    );
    let gone: Vec<String> = p.part_names().iter().map(|n| n.to_string()).collect();
    for n in gone {
        if n.contains("modernComment") || n.ends_with("/authors.xml") {
            p.remove_part(&n);
        }
    }
    for n in ["/ppt/slides/slide1.xml", "/ppt/slides/slide2.xml"] {
        let text = String::from_utf8(p.part(n).unwrap().to_vec()).unwrap();
        let text = with_rel(&text, n, None).unwrap();
        p.set_part(n, crate::write::SLIDE_CT, text).unwrap();
    }
    let ns = r#"xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;
    let ct = "application/vnd.openxmlformats-officedocument.presentationml.";
    p.set_part("/ppt/commentAuthors.xml", &format!("{ct}commentAuthors+xml"), format!(
        r#"{HEAD}<p:cmAuthorLst {ns}><p:cmAuthor id="1" name="Asha Rai" initials="AR" lastIdx="2" clrIdx="0"/><p:cmAuthor id="2" name="Bikash Lama" initials="BL" lastIdx="1" clrIdx="1"/></p:cmAuthorLst>"#
    )).unwrap();
    let threading = |parent: &str| {
        format!(
            r#"<p:extLst><p:ext uri="{{C676402C-5697-4E1C-873F-D02D1690AC5C}}"><p15:threadingInfo xmlns:p15="http://schemas.microsoft.com/office/powerpoint/2012/main" timeZoneBias="-345">{parent}</p15:threadingInfo></p:ext></p:extLst>"#
        )
    };
    let parent = r#"<p15:parentCm authorId="1" idx="1"/>"#;
    p.set_part("/ppt/comments/comment1.xml", &format!("{ct}comments+xml"), format!(
        r#"{HEAD}<p:cmLst {ns}><p:cm authorId="1" dt="2016-03-01T17:45:00.000" idx="1"><p:pos x="96" y="192"/><p:text>Old &amp; good</p:text>{}</p:cm><p:cm authorId="2" dt="2016-03-01T18:45:00.000" idx="1"><p:pos x="96" y="192"/><p:text>हो</p:text>{}</p:cm></p:cmLst>"#,
        threading(""), threading(parent)
    )).unwrap();
    p.set_part("/ppt/comments/comment2.xml", &format!("{ct}comments+xml"), format!(
        r#"{HEAD}<p:cmLst {ns}><p:cm authorId="1" dt="2016-03-01T10:00:00" idx="2"><p:pos x="10" y="10"/><p:text>Second</p:text></p:cm></p:cmLst>"#
    )).unwrap();
    p.save().unwrap()
}

#[test]
fn old_comments_are_read_and_become_threads() {
    let bytes = old_file();
    let (mut p, file) = open(&bytes).unwrap();
    let ids = p.slide_ids().to_vec();
    let c = p.slide(ids[0]).unwrap().comments.clone();
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].first.text, "Old & good");
    assert_eq!(c[0].first.author.name, "Asha Rai");
    // 96 of 576 to the inch.
    assert_eq!(c[0].at, (152_400, 304_800));
    // 17:45 in Nepal is 12:00 in UTC.
    assert_eq!(c[0].first.created, 1_456_833_600_000);
    assert_eq!(c[0].replies[0].text, "हो");
    assert_eq!(c[0].replies[0].author.name, "Bikash Lama");

    // Nothing changed: the old parts stay.
    assert_eq!(file.save(&p).unwrap(), bytes);

    let op = p.edit_comment(ids[0], c[0].id(), |c| c.resolved = true);
    p.apply(&op.unwrap()).unwrap();
    let (q, _, package) = reopen(&file, &p);
    let names = package.part_names();
    assert!(
        !names
            .iter()
            .any(|n| n.contains("/comment1") || n.contains("commentAuthors")),
        "{names:?}"
    );
    for ((_, a), (_, b)) in p.comments().zip(q.comments()) {
        assert_eq!(said(a), said(b));
        assert_eq!((a.at, a.resolved), (b.at, b.resolved));
    }
    assert_eq!(q.comments().count(), 2);
}

#[test]
fn a_comment_on_a_shape_is_at_its_corner() {
    let text = format!(
        r#"<p188:cmLst xmlns:a="{DRAWING}" xmlns:p188="{P188}"><p188:cm id="{{BD21B8F7-5E37-459D-A892-31E9A9C9C14A}}" authorId="{{0}}" status="resolved" created="2026-12-22T12:09:35.531"><ac:deMkLst xmlns:ac="http://schemas.microsoft.com/office/drawing/2013/main/command"><pc:docMk xmlns:pc="{PC}"/><pc:sldMk xmlns:pc="{PC}" cId="1" sldId="256"/><ac:spMk id="2" creationId="{{C7E38D5D-10E4-CE70-DFD8-D45622CEF375}}"/></ac:deMkLst><p188:txBody><a:bodyPr/><a:p><a:r><a:t>x</a:t></a:r></a:p></p188:txBody></p188:cm></p188:cmLst>"#
    );
    let corner = |id: u32| (id == 2).then_some((7, 8));
    let (_, found) = read_new(&text, "", &Authors::default(), &corner).unwrap();
    assert_eq!(found[0].comment.at, (7, 8));
    assert!(found[0].comment.resolved);
}

#[test]
fn alternative_text_is_changed_in_place() {
    let (mut p, file) = open(&data_file("powerpoint.pptx")).unwrap();
    let mut before = Vec::new();
    for slide in p.slide_ids().to_vec() {
        for shape in p.slide(slide).unwrap().shapes.clone() {
            let text = format!("देखाउँछ \"{}\" & <more>", shape.name);
            before.push((slide, shape.id, text.clone()));
            let op = SlideOp::SetDescription {
                slide,
                shape: shape.id,
                text,
            };
            p.apply(&op).unwrap();
        }
    }
    assert!(before.len() > 4);
    let (q, file2, _) = reopen(&file, &p);
    let all = |p: &Presentation| -> Vec<String> {
        let slides = p.slide_ids().iter().map(|s| p.slide(*s).unwrap());
        let shapes = slides.flat_map(|s| &s.shapes);
        shapes.map(|s| s.description.clone()).collect()
    };
    assert_eq!(all(&p), all(&q));
    assert_eq!(all(&q)[0], before[0].2);
    // And away again.
    let mut q = q;
    let slide = q.slide_ids()[0];
    let shape = q.slide(slide).unwrap().shapes[0].id;
    let op = SlideOp::SetDescription {
        slide,
        shape,
        text: String::new(),
    };
    q.apply(&op).unwrap();
    let (r, ..) = reopen(&file2, &q);
    assert_eq!(all(&r)[0], "");
    assert_eq!(all(&r)[1..], all(&q)[1..]);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Damaged comments and authors open, can be changed and saved.
    #[test]
    fn damaged_comments_never_panic(old in any::<bool>(), which in 0usize..3, at in any::<usize>(), junk in proptest::collection::vec(any::<u8>(), 1..8), cut in 0usize..60) {
        let bytes = if old { old_file() } else { data_file("comments.pptx") };
        let mut pkg = Package::open(&bytes).unwrap();
        let names: Vec<String> = pkg.part_names().iter().filter(|n| n.contains("omment") || n.contains("uthors")).map(|n| n.to_string()).collect();
        let name = &names[which % names.len()];
        let mut data = pkg.part(name).unwrap().to_vec();
        let i = at % data.len();
        let end = (i + cut).min(data.len());
        data.splice(i..end, junk);
        let ct = pkg.content_type(name).unwrap().to_string();
        pkg.set_part(name, &ct, data).unwrap();
        let (mut p, file) = open(&pkg.save().unwrap()).unwrap();
        let slide = p.slide_ids()[0];
        let c = Comment { first: remark("new"), at: (1, 1), resolved: false, replies: Vec::new() };
        let id = c.id();
        let op = p.add_comment(slide, c).unwrap();
        p.apply(&op).unwrap();
        let (q, _) = open(&file.save(&p).unwrap()).unwrap();
        prop_assert!(q.slide(slide).unwrap().comment(id).is_some());
    }
}
