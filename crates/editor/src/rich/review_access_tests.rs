//! Finding and mending what makes a document hard to use for some people.

use ed_model::doc::{
    Align, Block, CharFormat, CharProp, Color, Container, Doc, Highlight, Image, Inline, Link,
    Media, ParaFormat, Paragraph, Placement, Pos, RichText, Shape, ShapeFill, VMerge,
};
use ed_model::history::Document;
use ed_text::FakeShaper;

use super::header_tests::editor;
use super::*;

type Ed = DocEditor<FakeShaper>;
use AccessKind as K;

fn kinds(e: &Ed) -> Vec<(K, String)> {
    let found = e.access_findings();
    found.into_iter().map(|f| (f.kind, f.text)).collect()
}

fn fix(e: &mut Ed, kind: K, text: &str) -> bool {
    let found = e.access_findings();
    let f = found.iter().find(|f| f.kind == kind).expect("found");
    e.fix_finding(f, text)
}

fn add(doc: &mut Doc, text: RichText, style: Option<&str>) {
    let format = ParaFormat {
        style: style.map(Into::into),
        ..ParaFormat::default()
    };
    let p = Paragraph { text, format };
    doc.append(Container::Body, Block::Paragraph(p)).unwrap();
}

fn plain(doc: &mut Doc, text: &str) {
    add(doc, RichText::plain(text, CharFormat::default()), None);
}

/// A document with headings of these levels, each with text below it.
fn outline(levels: &[u8]) -> Doc {
    let mut doc = Doc::new();
    for l in levels {
        let style = doc.builtin_style(&format!("heading {l}")).unwrap();
        let id = style.id.clone();
        doc.styles.insert(id.clone(), style);
        let text = RichText::plain(&format!("Part {l}"), CharFormat::default());
        add(&mut doc, text, Some(&id));
        plain(&mut doc, "Some text.");
    }
    doc
}

fn levels(e: &Ed) -> Vec<u8> {
    e.doc().headings().iter().map(|h| h.level).collect()
}

#[test]
fn an_ordinary_document_has_nothing_to_mend() {
    let mut doc = outline(&[1, 2, 3, 2, 1]);
    plain(&mut doc, "नमस्ते, यो एउटा अनुच्छेद हो।");
    assert_eq!(kinds(&editor(doc)), []);
    assert_eq!(kinds(&editor(Doc::new())), []);
}

#[test]
fn pictures_get_a_description_and_go_into_the_text() {
    let mut doc = Doc::new();
    let picture = Media {
        content_type: "image/png".into(),
        bytes: vec![0; 4].into(),
    };
    doc.media.insert("image1.png".into(), picture);
    let mut text = RichText::plain("Our team ", CharFormat::default());
    let image = Image {
        media: "image1.png".into(),
        width: 100,
        height: 100,
        placement: Some(Placement::default()),
        ..Image::default()
    };
    text.push_object(Inline::Image(image), CharFormat::default());
    add(&mut doc, text, None);
    let mut e = editor(doc);
    let what = "Picture: Our team".to_string();
    assert_eq!(
        kinds(&e),
        [(K::NoDescription, what.clone()), (K::Floating, what)]
    );
    assert!(!fix(&mut e, K::NoDescription, "  "));
    assert!(fix(&mut e, K::NoDescription, " हाम्रो टोली "));
    assert_eq!(kinds(&e), [(K::Floating, "Picture: हाम्रो टोली".into())]);
    assert_eq!(e.fix_findings(K::Floating), 1);
    assert_eq!(kinds(&e), []);
    e.undo();
    e.undo();
    assert_eq!(kinds(&e).len(), 2);
    // One that only decorates needs neither.
    let found = e.access_findings();
    assert_eq!(e.make_decorative(Some(&found[1])), 0);
    assert_eq!(e.make_decorative(Some(&found[0])), 1);
    assert_eq!(kinds(&e), []);
    e.undo();
    assert_eq!(e.make_decorative(None), 1);
    assert_eq!(kinds(&e), []);
}

#[test]
fn a_table_gets_a_header_row_and_loses_merged_cells() {
    let mut e = editor(Doc::new());
    assert!(e.insert_table(3, 3));
    e.type_text("Name");
    let first = e.selection().head;
    // The first two cells of the first row become one.
    e.tab_cell(false);
    let second = e.selection().head;
    e.select_range(Pos::new(first.block, 0), second);
    assert!(e.merge_cells());
    assert_eq!(
        kinds(&e),
        [
            (K::NoHeaderRow, "Name".into()),
            (K::MergedCells, "Name".into())
        ]
    );
    assert!(fix(&mut e, K::NoHeaderRow, ""));
    e.select_range(first, first);
    assert!(e.table_state().unwrap().repeats);
    assert!(fix(&mut e, K::MergedCells, ""));
    assert_eq!(kinds(&e), []);
    let doc = e.doc();
    let t = doc.body().iter().find_map(|b| doc.table(*b)).unwrap();
    assert!(t.is_simple());
    assert_eq!(t.rows[0].cells.len(), 3);
    e.undo();
    assert_eq!(kinds(&e), [(K::MergedCells, "Name".into())]);
}

#[test]
fn cells_merged_downwards_are_split_with_their_text() {
    let mut e = editor(Doc::new());
    e.insert_table(2, 2);
    e.type_text("a");
    let first = e.selection().head;
    e.move_cursor(Motion::Down, false);
    e.type_text("b");
    e.select_range(Pos::new(first.block, 0), e.selection().head);
    assert!(e.merge_cells());
    let doc = e.doc();
    let id = *doc
        .body()
        .iter()
        .find(|b| doc.table(**b).is_some())
        .unwrap();
    assert_eq!(
        doc.table(id).unwrap().rows[1].cells[0].v_merge,
        Some(VMerge::Continue)
    );
    assert_eq!(e.fix_findings(K::MergedCells), 1);
    assert!(e.doc().table(id).unwrap().is_simple());
}

#[test]
fn faint_text_gets_a_colour_that_can_be_read() {
    let mut doc = Doc::new();
    let color = |rgb| CharFormat {
        color: Some(Color::Rgb(rgb)),
        ..CharFormat::default()
    };
    let mut text = RichText::plain("dark ", color(0x33_3333));
    text.push_str("pale", color(0xDD_DDDD));
    text.push_str(" yellow", color(0xFF_FF00));
    add(&mut doc, text, None);
    // The same yellow is fine on dark blue.
    let marked = CharFormat {
        highlight: Some(Highlight::DarkBlue),
        ..color(0xFF_FF00)
    };
    add(&mut doc, RichText::plain("पहेँलो", marked), None);
    let mut e = editor(doc);
    assert_eq!(kinds(&e), [(K::HardToRead, "pale yellow".into())]);
    let before = e.doc().clone();
    assert!(fix(&mut e, K::HardToRead, ""));
    assert_eq!(kinds(&e), []);
    let p = e.doc().paragraph(e.doc().body()[1]).unwrap();
    assert_eq!(p.text.spans[0].format.color, Some(Color::Rgb(0x33_3333)));
    e.undo();
    assert!(*e.doc() == before);
}

#[test]
fn text_in_a_dark_box_is_measured_against_the_box() {
    let mut doc = Doc::new();
    let shape = Shape {
        fill: ShapeFill::Solid(Color::Rgb(0x10_2040)),
        placement: None,
        ..Shape::default()
    };
    let at = Pos::new(doc.body()[0], 0);
    let (id, ops) = doc.insert_shape(at, shape, Some("clear\ndim")).unwrap();
    ops.iter().for_each(|op| drop(doc.apply(op).unwrap()));
    let inside = doc.children(Container::Box(id.unwrap())).unwrap().to_vec();
    for (block, rgb) in inside.into_iter().zip([0xFF_FFFF, 0x20_3050]) {
        let op = DocOp::FormatText {
            at: Pos::new(block, 0),
            len: doc.paragraph(block).unwrap().text.len(),
            props: vec![CharProp::Color(Some(Color::Rgb(rgb)))],
        };
        doc.apply(&op).unwrap();
    }
    let mut e = editor(doc);
    assert_eq!(kinds(&e), [(K::HardToRead, "dim".into())]);
    assert!(fix(&mut e, K::HardToRead, ""));
    assert_eq!(kinds(&e), []);
}

#[test]
fn headings_close_up_with_what_is_below_them() {
    let mut e = editor(outline(&[1, 3, 4, 2, 5]));
    assert_eq!(
        kinds(&e),
        [
            (K::SkippedLevel, "Part 3".into()),
            (K::SkippedLevel, "Part 5".into())
        ]
    );
    assert!(fix(&mut e, K::SkippedLevel, ""));
    assert_eq!(levels(&e), [1, 2, 3, 2, 5]);
    assert_eq!(e.fix_findings(K::SkippedLevel), 1);
    assert_eq!(levels(&e), [1, 2, 3, 2, 3]);
    e.undo();
    e.undo();
    assert_eq!(e.fix_findings(K::SkippedLevel), 2);
    assert_eq!(levels(&e), [1, 2, 3, 2, 3]);
}

#[test]
fn a_heading_keeps_its_own_colour_when_a_gap_closes() {
    let mut doc = outline(&[1, 3]);
    let block = doc.headings()[1].block;
    let color = Some(Color::Rgb(0x00_4000));
    let op = DocOp::FormatText {
        at: Pos::new(block, 0),
        len: doc.paragraph(block).unwrap().text.len(),
        props: vec![CharProp::Color(color.clone())],
    };
    doc.apply(&op).unwrap();
    let mut e = editor(doc);
    assert_eq!(e.fix_findings(K::SkippedLevel), 1);
    assert_eq!(levels(&e), [1, 2]);
    let text = &e.doc().paragraph(block).unwrap().text;
    assert_eq!(text.format_at(0).unwrap().color, color);
}

#[test]
fn bold_lines_become_headings_by_their_size() {
    let mut doc = Doc::new();
    let line = |doc: &mut Doc, text: &str, size: Option<u32>| {
        let format = CharFormat {
            bold: Some(true),
            bold_cs: Some(true),
            size,
            size_cs: size,
            ..CharFormat::default()
        };
        add(doc, RichText::plain(text, format), None);
    };
    line(&mut doc, "Annual report", Some(40));
    plain(&mut doc, "About the year.");
    line(&mut doc, "आम्दानी", Some(28));
    plain(&mut doc, "यस वर्षको आम्दानी।");
    // No headings: a sentence, two lines together and one without text below.
    line(&mut doc, "This is important.", None);
    plain(&mut doc, "Really.");
    line(&mut doc, "Asha Rai", None);
    line(&mut doc, "Kathmandu", None);
    let mut e = editor(doc);
    assert_eq!(
        kinds(&e),
        [
            (K::LooksLikeHeading, "Annual report".into()),
            (K::LooksLikeHeading, "आम्दानी".into())
        ]
    );
    assert_eq!(e.fix_findings(K::LooksLikeHeading), 2);
    assert_eq!(levels(&e), [1, 2]);
    assert_eq!(kinds(&e), []);
}

#[test]
fn a_link_gets_a_text_that_says_where_it_goes() {
    let link = |url: &str| CharFormat {
        link: Some(Link {
            url: Some(url.into()),
            anchor: None,
            tooltip: None,
        }),
        ..CharFormat::default()
    };
    let mut doc = Doc::new();
    let mut text = RichText::plain("For the plan click ", CharFormat::default());
    text.push_str("here", link("https://example.com/plan"));
    text.push_str(" or see the ", CharFormat::default());
    text.push_str("list of members", link("https://example.com/list"));
    add(&mut doc, text, None);
    let mut e = editor(doc);
    assert_eq!(kinds(&e), [(K::LinkText, "here".into())]);
    assert!(fix(&mut e, K::LinkText, "योजना"));
    let p = e.doc().paragraph(e.doc().body()[1]).unwrap();
    assert_eq!(
        p.text.text,
        "For the plan click योजना or see the list of members"
    );
    assert_eq!(kinds(&e), []);
}

#[test]
fn a_finding_that_is_gone_changes_nothing() {
    let mut e = editor(outline(&[1, 3]));
    let old = e.access_findings();
    assert_eq!(e.fix_findings(K::SkippedLevel), 1);
    let now = e.doc().clone();
    assert!(!e.fix_finding(&old[0], ""));
    assert!(*e.doc() == now);
}

#[test]
fn a_document_for_reading_only_stays_as_it_is() {
    use ed_model::doc::{Allowed, Protection};
    let mut doc = outline(&[1, 3]);
    doc.protection = Some(Protection::new(Allowed::Nothing, ""));
    let mut e = editor(doc);
    assert_eq!(kinds(&e).len(), 1);
    assert_eq!(e.fix_findings(K::SkippedLevel), 0);
    assert_eq!(levels(&e), [1, 3]);
}

/// Prints how long the search takes: `--include-ignored --nocapture`.
#[test]
#[ignore = "measures"]
fn access_speed() {
    let mut doc = outline(&[1, 2, 3]);
    let red = CharFormat {
        color: Some(Color::Rgb(0x80_0000)),
        ..CharFormat::default()
    };
    for i in 0..10_000 {
        let mut text = RichText::plain("Some words and ", CharFormat::default());
        text.push_str("more in red", red.clone());
        let format = ParaFormat {
            align: (i % 2 == 0).then_some(Align::Center),
            ..ParaFormat::default()
        };
        doc.append(
            Container::Body,
            Block::Paragraph(Paragraph { text, format }),
        )
        .unwrap();
    }
    let e = editor(doc);
    let t = std::time::Instant::now();
    assert_eq!(e.access_findings().len(), 0);
    println!("10,000 paragraphs checked in {:?}", t.elapsed());
}
