//! Section breaks, page setup and columns.

use super::*;

fn body(texts: &[&str]) -> (Doc, Vec<BlockId>) {
    let mut doc = Doc::default();
    let ids = texts
        .iter()
        .map(|t| doc.append(Container::Body, para(t)).unwrap())
        .collect();
    (doc, ids)
}

/// Applies `ops`, checks that undo and redo are exact, and leaves them done.
fn run(doc: &mut Doc, ops: Vec<DocOp>) {
    let before = doc.clone();
    let undo: Vec<DocOp> = ops.iter().map(|op| doc.apply(op).unwrap()).collect();
    let after = doc.clone();
    for op in undo.iter().rev() {
        doc.apply(op).unwrap();
    }
    assert_eq!(*doc, before);
    for op in &ops {
        doc.apply(op).unwrap();
    }
    assert_eq!(*doc, after);
}

fn header(doc: &mut Doc, section: Section, text: &str) {
    let blocks = fragment(doc, &[text]);
    let ops = doc.set_header(
        HeaderPlace::new(section, HeaderKind::Header, HeaderPages::Default),
        blocks,
    );
    run(doc, ops);
}

/// Per section: its paragraphs, the header it shows, how it starts and how
/// many columns it has.
fn shown(doc: &Doc) -> Vec<(String, String, SectionStart, u8)> {
    let mut text = Vec::new();
    let mut out = Vec::new();
    let mut sections = doc.sections().into_iter();
    for id in doc.body() {
        text.push(text_of(doc, *id).to_string());
        if doc.section_break(*id).is_none() && Some(id) != doc.body().last() {
            continue;
        }
        let s = sections.next().unwrap();
        let place = doc.header_for(s, HeaderKind::Header, HeaderPages::Default);
        let page = doc.section_page(s).unwrap();
        out.push((
            std::mem::take(&mut text).join("|"),
            place.map_or(String::new(), |p| doc.story_text(Container::Header(p))),
            page.start,
            page.columns.count,
        ));
    }
    assert_eq!(sections.next(), None);
    out
}

fn row(
    text: &str,
    header: &str,
    start: SectionStart,
    columns: u8,
) -> (String, String, SectionStart, u8) {
    (text.into(), header.into(), start, columns)
}

#[test]
fn breaks_go_in_and_out() {
    use SectionStart::*;
    let (mut doc, ids) = body(&["एक one", "two", "तीन three"]);
    header(&mut doc, Section::Last, "शीर्ष");

    // In the middle of a paragraph.
    let (new, ops) = doc
        .insert_section_break(Pos::new(ids[1], 1), Continuous)
        .unwrap();
    run(&mut doc, ops);
    assert_eq!(text_of(&doc, new), "wo");
    assert_eq!(
        shown(&doc),
        [
            row("एक one|t", "शीर्ष", NextPage, 1),
            row("wo|तीन three", "शीर्ष", Continuous, 1),
        ]
    );
    // The first section owns the header; the second goes on with it.
    let own = doc.headers();
    assert_eq!(own.len(), 1);
    assert_eq!(own[0].section, Section::EndedBy(ids[1]));

    // Two columns for the second section only.
    let page = PageSetup {
        columns: Columns::equal(2, 500),
        ..doc.page
    };
    let op = doc.set_section_page(Section::Last, page).unwrap();
    run(&mut doc, vec![op]);

    // At the start of a paragraph the one before takes the break, and at
    // the end no empty paragraph is left.
    let (first, ops) = doc
        .insert_section_break(Pos::new(ids[2], 0), OddPage)
        .unwrap();
    assert_eq!(first, ids[2]);
    run(&mut doc, ops);
    assert_eq!(
        shown(&doc),
        [
            row("एक one|t", "शीर्ष", NextPage, 1),
            row("wo", "शीर्ष", Continuous, 2),
            row("तीन three", "शीर्ष", OddPage, 2),
        ]
    );
    let end = text_of(&doc, ids[0]).len();
    let (first, ops) = doc
        .insert_section_break(Pos::new(ids[0], end), EvenPage)
        .unwrap();
    assert_eq!(first, ids[1]);
    run(&mut doc, ops);
    assert_eq!(
        shown(&doc)[..2],
        [
            row("एक one", "शीर्ष", NextPage, 1),
            row("t", "शीर्ष", EvenPage, 1)
        ]
    );

    // Taking them out again: the text gets the setup of what follows, and
    // the header stays though its section went.
    let ops = doc.remove_section_break(ids[0]).unwrap();
    run(&mut doc, ops);
    let ops = doc.remove_section_break(new).unwrap();
    run(&mut doc, ops);
    let ops = doc.remove_section_break(ids[1]).unwrap();
    run(&mut doc, ops);
    assert_eq!(
        shown(&doc),
        [row("एक one|t|wo|तीन three", "शीर्ष", NextPage, 2)]
    );
    assert_eq!(doc.headers()[0].section, Section::Last);
}

#[test]
fn a_break_stays_at_the_end_of_its_section() {
    let (mut doc, ids) = body(&["one", "two", "three"]);
    let (_, ops) = doc
        .insert_section_break(Pos::new(ids[2], 0), SectionStart::NextPage)
        .unwrap();
    run(&mut doc, ops);
    header(&mut doc, Section::EndedBy(ids[1]), "H");
    let new_id = doc.new_block_id();
    // Enter inside the last paragraph of the section.
    run(
        &mut doc,
        vec![DocOp::Split {
            at: Pos::new(ids[1], 2),
            new_id,
            format: Some(ParaFormat::default()),
        }],
    );
    assert_eq!(doc.sections(), [Section::EndedBy(new_id), Section::Last]);
    let texts = |doc: &Doc| {
        shown(doc)
            .into_iter()
            .map(|s| (s.0, s.1))
            .collect::<Vec<_>>()
    };
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(texts(&doc), [pair("one|tw|o", "H"), pair("three", "H")]);
    // Backspace joins it again, also with the paragraph before.
    run(&mut doc, vec![DocOp::Join { first: ids[1] }]);
    run(&mut doc, vec![DocOp::Join { first: ids[0] }]);
    assert_eq!(texts(&doc), [pair("onetwo", "H"), pair("three", "H")]);
    // Joining across the break keeps it, and undo puts the text back
    // behind it; `run` checks that.
    run(&mut doc, vec![DocOp::Join { first: ids[0] }]);
    assert_eq!(doc.sections(), [Section::EndedBy(ids[0]), Section::Last]);
}

#[test]
fn two_breaks_in_a_row_join_and_split_exactly() {
    let (mut doc, ids) = body(&["one", "two", "three"]);
    for id in [ids[0], ids[1]] {
        doc.add_section_break(id, PageSetup::a4()).unwrap();
        header(&mut doc, Section::EndedBy(id), "same");
    }
    run(&mut doc, vec![DocOp::Join { first: ids[0] }]);
    assert_eq!(doc.sections().len(), 2);
}

#[test]
fn columns_share_the_text_width() {
    // A4 with one-inch margins: 9026 twips of text.
    let page = PageSetup::a4();
    assert_eq!(page.text_width(), 9026);
    let three = Columns::equal(3, 720).layout(9026);
    assert_eq!(three.iter().map(|c| c.width).collect::<Vec<_>>(), [2528; 3]);
    assert_eq!(
        three.iter().map(|c| c.gap).collect::<Vec<_>>(),
        [720, 720, 0]
    );
    let own = [
        Column {
            width: 2500,
            gap: 400,
        },
        Column {
            width: 6126,
            gap: 0,
        },
    ];
    assert_eq!(Columns::custom(&own).unwrap().layout(9026), own);
    assert_eq!(Columns::custom(&[]), None);
    assert_eq!(Columns::custom(&[own[0]; 46]), None);
    // Too narrow for its gaps.
    assert_eq!(Columns::equal(40, 720).layout(9026)[0].width, 1);

    let mut doc = Doc::new();
    for columns in [
        Columns::equal(0, 720),
        Columns::equal(46, 0),
        Columns::equal(2, -1),
    ] {
        let op = DocOp::SetPage(PageSetup { columns, ..page });
        assert_eq!(doc.apply(&op), Err(DocError::BadPage));
    }
}

#[test]
fn breaks_are_for_the_body_and_conflict_like_other_edits() {
    let mut doc = sample();
    let table = doc.body().iter().find_map(|b| doc.table(*b)).unwrap();
    let inner = table.rows[0].cells[0].blocks[0];
    let at = Pos::new(inner, 0);
    let err = Err(DocError::NotInContainer(inner));
    assert_eq!(doc.insert_section_break(at, SectionStart::NextPage), err);
    let op = DocOp::FormatParagraph {
        block: inner,
        props: vec![ParaProp::Section(Some(Arc::default()))],
    };
    assert_eq!(doc.apply(&op), Err(DocError::NotInContainer(inner)));
    assert_eq!(doc.section_of(inner), Some(Section::Last));

    // What an operation on a break reads is the break and not the text.
    let first = doc.body()[0];
    let op = DocOp::FormatParagraph {
        block: first,
        props: vec![ParaProp::Section(None)],
    };
    assert_eq!(doc.targets(&op), [DocTarget::Section(first)]);
    assert_eq!(
        doc.read(&DocTarget::Section(first)),
        DocValue::Section(None)
    );
}

#[test]
fn line_numbers_and_hyphenation_are_one_step_each() {
    let (mut doc, ids) = body(&["one", "two"]);
    let page = PageSetup {
        line_numbers: Some(LineNumbers {
            start: 5,
            every: 2,
            distance: Some(360),
            restart: LineRestart::Section,
        }),
        ..doc.page
    };
    let hyphens = Hyphenation {
        auto: true,
        zone: 425,
        limit: 2,
        caps: false,
    };
    let props = vec![
        ParaProp::KeepNext(Some(true)),
        ParaProp::KeepLines(Some(true)),
        ParaProp::PageBreakBefore(Some(true)),
        ParaProp::WidowControl(Some(false)),
        ParaProp::Contextual(Some(true)),
        ParaProp::NoLineNumbers(Some(true)),
        ParaProp::NoHyphens(Some(true)),
    ];
    let format = DocOp::FormatParagraph {
        block: ids[0],
        props,
    };
    run(
        &mut doc,
        vec![DocOp::SetPage(page), DocOp::SetHyphenation(hyphens), format],
    );
    assert_eq!((doc.page, doc.hyphenation), (page, hyphens));
    let f = doc.resolve_para(&doc.paragraph(ids[0]).unwrap().format);
    assert!(!f.avoids_widows() && f.keep_next == Some(true));
    assert!(doc.resolve_para(&ParaFormat::default()).avoids_widows());
    let bad = Hyphenation {
        zone: -1,
        ..hyphens
    };
    assert_eq!(
        doc.apply(&DocOp::SetHyphenation(bad)),
        Err(DocError::BadPage)
    );
    let none = PageSetup {
        line_numbers: Some(LineNumbers {
            every: 0,
            ..Default::default()
        }),
        ..page
    };
    assert_eq!(doc.apply(&DocOp::SetPage(none)), Err(DocError::BadPage));
}

#[test]
fn text_holds_the_breaks_of_columns_and_wrapping() {
    let (mut doc, ids) = body(&["ab"]);
    let text = format!("x{COLUMN_BREAK}y{WRAP_BREAK}");
    run(
        &mut doc,
        vec![DocOp::insert_text(
            Pos::new(ids[0], 1),
            &text,
            CharFormat::default(),
        )],
    );
    assert_eq!(doc.paragraph(ids[0]).unwrap().text.text, "ax\u{E}y\u{F}b");
    assert!(!crate::slides::slide_char(COLUMN_BREAK) && !crate::slides::slide_char(WRAP_BREAK));
    assert!(crate::slides::slide_char(LINE_BREAK));
}
