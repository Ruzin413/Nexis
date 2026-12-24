//! The look of one document on the words of another, saved and read again.

use ed_model::doc::{
    Align, BlockId, CharFormat, Color, Container, Doc, FontRef, Fragment, HeaderKind, HeaderPages,
    HeaderPlace, ListPreset, PageField, PageSetup, ParaFormat, Paragraph, Pos, RichText, Section,
    Style, StyleKind,
};
use ed_model::doc_ops::DocOp;
use ed_model::history::Document;
use ed_text::FakeShaper;
use proptest::prelude::*;

use super::*;

const LONG: &str = "The committee met in Pokhara and looked at what was done during the year, at what it cost and at what remains to be done until the monsoon.";

fn look(size: u32, bold: bool, font: &str) -> CharFormat {
    CharFormat {
        size: Some(size),
        size_cs: Some(size),
        bold: bold.then_some(true),
        font: Some(FontRef::Name(font.into())),
        ..CharFormat::default()
    }
}

/// A blank document with these paragraphs.
fn doc(lines: &[(&str, CharFormat, Option<&str>)]) -> Doc {
    let mut doc = ed_docx::blank();
    let old = doc.body()[0];
    let mut blocks = Fragment::default();
    for (text, format, style) in lines {
        let id = doc.new_block_id();
        let style = style.map(|n| match doc.style_named(n) {
            Some(s) => s.id.clone(),
            None => {
                let s = doc.builtin_style(n).unwrap();
                doc.styles.insert(s.id.clone(), s.clone());
                s.id
            }
        });
        let p = Paragraph {
            text: RichText::plain(text, format.clone()),
            format: ParaFormat {
                style,
                ..ParaFormat::default()
            },
        };
        blocks.top.push(id);
        blocks.blocks.push((id, ed_model::doc::Block::Paragraph(p)));
    }
    let insert = DocOp::InsertBlocks {
        parent: Container::Body,
        after: Some(old),
        blocks,
    };
    doc.apply(&insert).unwrap();
    let first = DocOp::DeleteBlocks {
        first: old,
        count: 1,
    };
    doc.apply(&first).unwrap();
    doc
}

fn saved(doc: &Doc) -> Doc {
    ed_docx::open(&ed_docx::save_new(doc).unwrap()).unwrap().0
}

fn words(doc: &Doc) -> Vec<String> {
    let all = doc.blocks_in_order().into_iter();
    all.filter_map(|b| Some(doc.paragraph(b)?.text.text.clone()))
        .collect()
}

/// Takes the look over, checks that no word changed and that it can be
/// undone, and gives what a file of it has.
fn taken(own: &Doc, like: &Doc, meant: &[(BlockId, String)]) -> Doc {
    let looked = take_look(own, &ready_to_copy(like), meant);
    let mut new = own.clone();
    let mut back = Vec::new();
    for op in &looked.ops {
        back.push(new.apply(op).unwrap());
    }
    assert_eq!(words(&new), words(own));
    let again = saved(&new);
    let mut undone = new;
    for op in back.iter().rev() {
        undone.apply(op).unwrap();
    }
    assert!(undone == *own, "it cannot be undone");
    again
}

/// Font, size in half points, bold and color of a paragraph of the body.
fn seen(doc: &Doc, at: usize) -> (String, u32, bool, Option<u32>) {
    let e = doc.char_format(Pos::new(doc.body()[at], 0)).unwrap();
    (e.font, e.size, e.bold, e.color)
}

/// A designed letter: styles of its own look, wide margins, a header.
fn designed() -> Doc {
    let plain = CharFormat::default();
    let mut d = doc(&[
        ("Our title", plain.clone(), Some("Title")),
        ("First part", plain.clone(), Some("heading 1")),
        (LONG, plain.clone(), None),
        ("Another part", plain, Some("heading 1")),
        (LONG, CharFormat::default(), None),
    ]);
    for s in d.styles.values_mut() {
        match s.name.to_lowercase().as_str() {
            "title" => s.chars = look(60, true, "Georgia"),
            "heading 1" => {
                s.chars = look(34, true, "Georgia");
                s.chars.color = Some(Color::Rgb(0x8A1538));
            }
            "normal" => s.chars = look(23, false, "Garamond"),
            _ => {}
        }
    }
    let mut call = Style::new("CallOut", "Call out", StyleKind::Paragraph);
    call.in_gallery = true;
    call.chars.italic = Some(true);
    d.styles.insert(call.id.clone(), call);
    d.theme.colors[4] = 0x8A1538;
    d.theme.name = "Letterhead".into();
    d.page = PageSetup {
        width: 12_240,
        height: 15_840,
        left: 2_000,
        right: 1_700,
        ..d.page
    };
    d
}

fn header(doc: &mut Doc, kind: HeaderKind, text: RichText) {
    let place = HeaderPlace::new(Section::Last, kind, HeaderPages::Default);
    let id = doc.new_block_id();
    let p = Paragraph {
        text,
        format: ParaFormat {
            align: Some(Align::Center),
            ..ParaFormat::default()
        },
    };
    let blocks = Fragment {
        top: vec![id],
        blocks: vec![(id, ed_model::doc::Block::Paragraph(p))],
    };
    for op in doc.set_header(place, blocks) {
        doc.apply(&op).unwrap();
    }
}

fn numbered(before: &str, after: &str) -> RichText {
    let mut t = RichText::plain(before, CharFormat::default());
    t.push_object(PageField::Page.inline(), CharFormat::default());
    t.push_str(after, CharFormat::default());
    t.push_object(PageField::PageCount.inline(), CharFormat::default());
    t
}

#[test]
fn drawn_headings_get_the_styles_and_the_page_is_that_of_the_other() {
    let base = look(22, false, "Arial");
    let own = doc(&[
        ("Yearly report", look(40, true, "Arial"), None),
        ("What was done", look(28, true, "Arial"), None),
        (LONG, base.clone(), None),
        ("What it cost", look(28, true, "Arial"), None),
        (LONG, base.clone(), None),
        ("काठमाडौँ, २०८३ पुस", base, None),
    ]);
    let new = taken(&own, &designed(), &[]);
    assert_eq!(seen(&new, 0), ("Georgia".into(), 60, true, None));
    let heading = ("Georgia".into(), 34, true, Some(0x8A1538));
    assert_eq!(seen(&new, 1), heading);
    assert_eq!(seen(&new, 3), heading);
    // What everything said by itself goes, too.
    assert_eq!(seen(&new, 2), ("Garamond".into(), 23, false, None));
    assert_eq!(seen(&new, 5), ("Garamond".into(), 23, false, None));
    assert_eq!(new.headings().len(), 2);
    assert_eq!((new.page.width, new.page.left), (12_240, 2_000));
    assert_eq!(
        (new.theme.name.as_str(), new.theme.colors[4]),
        ("Letterhead", 0x8A1538)
    );
    assert!(new.style_named("Call out").is_some());
}

#[test]
fn paragraphs_get_the_style_that_is_meant_for_them() {
    let plain = CharFormat::default();
    let mut bold = LONG.to_owned();
    bold.push_str(" Important.");
    let own = doc(&[
        ("Dear friends", plain.clone(), None),
        (LONG, plain.clone(), None),
        ("Please note", look(22, true, "Arial"), None),
    ]);
    let last = own.body()[2];
    let meant = [
        (last, "call out".to_owned()),
        (own.body()[0], "No such style".to_owned()),
    ];
    let looked = take_look(&own, &ready_to_copy(&designed()), &meant);
    assert!(
        looked.notes.iter().any(|n| n.contains("No such style")),
        "{:?}",
        looked.notes
    );
    let new = taken(&own, &designed(), &meant);
    let e = new.char_format(Pos::new(new.body()[2], 0)).unwrap();
    assert!(e.italic && !e.bold);
    assert_eq!(e.font, "Garamond");
}

#[test]
fn a_document_formatted_by_hand_counts_like_one_with_styles() {
    // Everything is said directly, nothing by a style.
    let like = doc(&[
        ("Invitation", look(48, false, "Lora"), None),
        ("Programme", look(30, false, "Lora"), None),
        (LONG, look(25, false, "Lato"), None),
        ("Travel", look(30, false, "Lora"), None),
        (LONG, look(25, false, "Lato"), None),
    ]);
    let ready = ready_to_copy(&like);
    let seen_look = look_of(&ready);
    let uses: Vec<(&str, usize, f32)> = seen_look
        .styles
        .iter()
        .map(|s| (s.name.as_str(), s.paragraphs, s.size))
        .collect();
    assert_eq!(
        uses,
        [
            ("Normal", 2, 12.5),
            ("heading 1", 2, 15.0),
            ("Title", 1, 24.0)
        ]
    );
    let plain = CharFormat::default();
    let own = doc(&[
        ("Our plan", plain.clone(), Some("Title")),
        ("One", plain.clone(), Some("heading 1")),
        (LONG, plain, None),
    ]);
    let new = taken(&own, &like, &[]);
    assert_eq!(seen(&new, 0), ("Lora".into(), 48, false, None));
    assert_eq!(seen(&new, 1), ("Lora".into(), 30, false, None));
    assert_eq!(seen(&new, 2), ("Lato".into(), 25, false, None));
}

#[test]
fn headers_come_without_their_words_and_own_words_stay() {
    let mut like = designed();
    header(
        &mut like,
        HeaderKind::Footer,
        numbered("Acme Ltd. | Page ", " of "),
    );
    let text = RichText::plain("Confidential to Acme", CharFormat::default());
    header(&mut like, HeaderKind::Header, text);
    let plain = CharFormat::default();
    let mut own = doc(&[(LONG, plain.clone(), None)]);
    let new = taken_with_headers(&own, &like);
    // Nothing of the header is left to be seen, so there is none.
    assert_eq!(new, vec![(HeaderKind::Footer, "Page * of *".to_owned())]);
    // One with words of this document is not touched.
    header(
        &mut own,
        HeaderKind::Footer,
        RichText::plain("Our club", plain),
    );
    let new = taken_with_headers(&own, &like);
    assert_eq!(new, vec![(HeaderKind::Footer, "Our club".to_owned())]);
}

fn taken_with_headers(own: &Doc, like: &Doc) -> Vec<(HeaderKind, String)> {
    let mut new = own.clone();
    for op in take_look(own, &ready_to_copy(like), &[]).ops {
        new.apply(&op).unwrap();
    }
    let new = saved(&new);
    let text = |p: HeaderPlace| {
        let ids = new.children(Container::Header(p)).unwrap_or_default();
        let all = ids.iter().filter_map(|b| new.paragraph(*b));
        all.map(|p| p.text.text.replace(ed_model::doc::OBJECT, "*"))
            .collect::<String>()
    };
    new.headers()
        .into_iter()
        .map(|p| (p.kind, text(p)))
        .collect()
}

#[test]
fn letters_of_before_unicode_keep_their_font() {
    let own = doc(&[
        ("g]kfn", look(28, false, "Preeti"), None),
        (LONG, look(28, false, "Arial"), None),
    ]);
    let new = taken(&own, &designed(), &[]);
    assert_eq!(seen(&new, 0).0, "Preeti");
    assert_eq!(seen(&new, 1).0, "Garamond");
}

#[test]
fn lists_and_tables_look_like_theirs() {
    let table = |blue: bool| {
        let mut e = DocEditor::new(FakeShaper, designed());
        let end = *e.doc().body().last().unwrap();
        e.select_range(Pos::new(end, 0), Pos::new(end, 0));
        assert!(e.insert_table(3, 2));
        if blue {
            e.set_table_design(TableDesign::Blue);
        }
        let mut d = e.doc().clone();
        let (num, ops) = d.add_list(ListPreset::Bullets.levels());
        for op in ops {
            d.apply(&op).unwrap();
        }
        if blue {
            let id = d.numbering.nums[&num].abstract_id;
            d.numbering.abstracts.get_mut(&id).unwrap().levels[0].text = "»".into();
        }
        let first = d.body()[2];
        let format = ParaFormat {
            list: Some(num),
            list_level: Some(0),
            ..ParaFormat::default()
        };
        let op = DocOp::SetParaFormat {
            block: first,
            format,
        };
        d.apply(&op).unwrap();
        (d, first)
    };
    let (own, item) = table(false);
    let (like, _) = table(true);
    let mut new = own.clone();
    for op in take_look(&own, &ready_to_copy(&like), &[]).ops {
        new.apply(&op).unwrap();
    }
    assert_eq!(new.list_label(item).as_deref(), Some("»"));
    let new = saved(&new);
    let of = |d: &Doc| {
        let t = d.body().iter().find_map(|b| d.table(*b)).unwrap().clone();
        t.origin.unwrap().contains(TableDesign::Blue.id())
    };
    assert!(of(&new) && !of(&saved(&own)));
    assert!(new.styles.contains_key(TableDesign::Blue.id()));
}

#[test]
fn a_long_document_takes_a_look_quickly() {
    let line = |i: usize| match i % 20 {
        0 => ("A heading", look(30, true, "Arial"), None),
        _ => (LONG, look(22, false, "Arial"), None),
    };
    let own = doc(&(0..10_000).map(line).collect::<Vec<_>>());
    let like = ready_to_copy(&designed());
    let start = std::time::Instant::now();
    let looked = take_look(&own, &like, &[]);
    let took = start.elapsed();
    eprintln!(
        "the look for 10,000 paragraphs: {took:?}, {} operations",
        looked.ops.len()
    );
    assert!(looked.ops.len() > 10_000);
    assert!(took.as_secs() < 20, "{took:?}");
}

proptest! {
    /// Words in a header are taken out at places that are there, whatever
    /// they are.
    #[test]
    fn any_line_of_a_header_can_be_emptied(text in "[a-zA-Zक-ह ०-९0-9|\t.-]{0,40}", at in 0usize..40) {
        let mut like = designed();
        let cut = text.char_indices().nth(at).map_or(text.len(), |c| c.0);
        let mut line = RichText::plain(&text[..cut], CharFormat::default());
        line.push_object(PageField::Page.inline(), CharFormat::default());
        line.push_str(&text[cut..], CharFormat::default());
        header(&mut like, HeaderKind::Footer, line);
        let own = doc(&[(LONG, CharFormat::default(), None)]);
        let found = taken_with_headers(&own, &like);
        prop_assert_eq!(found.len(), 1);
        prop_assert!(found[0].1.contains('*'));
        let left = found[0].1.split(|c: char| !c.is_alphabetic() && !('\u{900}'..='\u{97F}').contains(&c));
        for word in left.filter(|w| !w.is_empty()) {
            let word = word.to_lowercase();
            prop_assert!(["page", "pages", "of", "p", "pg", "पृष्ठ", "पाना", "पेज", "को"].contains(&word.as_str()), "{}", word);
        }
    }
}
