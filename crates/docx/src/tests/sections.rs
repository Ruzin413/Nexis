//! Section breaks, how sections start, and columns.

use super::*;
use crate::DocxFile;

/// Page borders, a line grid and two more things the model does not know.
const KEPT: &str = r#"<w:pgBorders w:offsetFrom="page"><w:top w:val="single" w:sz="4" w:space="24" w:color="auto"/></w:pgBorders>"#;

fn sect(first: &str, cols: &str) -> String {
    format!(
        r#"<w:sectPr w:rsidR="00AB">{first}<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/>{KEPT}{cols}<w:docGrid w:linePitch="360"/></w:sectPr>"#
    )
}

/// Three sections: one plain, one of two columns with page numbers from 7,
/// one of three columns of its own widths. All with one header.
fn sample() -> Vec<u8> {
    let header = r#"<w:headerReference w:type="default" r:id="rId30"/>"#;
    let one = sect(header, r#"<w:cols w:space="708"/>"#);
    let two = sect(
        r#"<w:type w:val="continuous"/>"#,
        r#"<w:pgNumType w:fmt="lowerRoman" w:start="7"/><w:cols w:num="2" w:sep="1" w:space="500"/>"#,
    );
    let three = sect(
        r#"<w:type w:val="oddPage"/>"#,
        r#"<w:cols w:num="3" w:space="720" w:equalWidth="0"><w:col w:w="2000" w:space="300"/><w:col w:w="3000" w:space="400"/><w:col w:w="3326"/></w:cols>"#,
    );
    let p = |ppr: &str, t: &str| format!("<w:p>{ppr}<w:r><w:t>{t}</w:t></w:r></w:p>");
    let end = |s: &str| format!("<w:pPr>{s}</w:pPr>");
    let body = [
        p("", "पहिलो one"),
        p(&end(&one), "end of one"),
        p("", "two"),
        p(&end(&two), "end of two"),
        p("", "तीन three"),
    ]
    .concat();
    let ns = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
    let mut p = Package::open(&super::fixture()).unwrap();
    let text = format!("<w:document {ns}><w:body>{body}{three}</w:body></w:document>");
    p.set_part("/word/document.xml", crate::MAIN_CT, text)
        .unwrap();
    p.save().unwrap()
}

fn run(doc: &mut Doc, ops: Vec<DocOp>) {
    for op in ops {
        doc.apply(&op).unwrap();
    }
}

/// Every section: its setup and the header it shows.
fn state(doc: &Doc) -> Vec<(PageSetup, String)> {
    doc.sections()
        .into_iter()
        .map(|s| {
            let at = doc.header_for(s, HeaderKind::Header, HeaderPages::Default);
            let shown = at.map(|p| doc.story_text(Container::Header(p)));
            (*doc.section_page(s).unwrap(), shown.unwrap_or_default())
        })
        .collect()
}

fn reopen(file: &DocxFile, doc: &Doc) -> Vec<u8> {
    let bytes = file.save(doc).unwrap();
    let (again, file) = open(&bytes).unwrap();
    assert_eq!(state(&again), state(doc));
    assert_eq!(texts(&again), texts(doc));
    assert!(changed_parts(&bytes, &file.save(&again).unwrap()).is_empty());
    bytes
}

#[test]
fn reads_how_sections_start_and_their_columns() {
    let bytes = sample();
    let (doc, file) = open(&bytes).unwrap();
    let pages: Vec<PageSetup> = state(&doc).into_iter().map(|s| s.0).collect();
    assert_eq!(
        pages.iter().map(|p| p.start).collect::<Vec<_>>(),
        [
            SectionStart::NextPage,
            SectionStart::Continuous,
            SectionStart::OddPage
        ]
    );
    assert_eq!(pages[0].columns, Columns::equal(1, 708));
    assert_eq!((pages[1].columns.count, pages[1].columns.gap), (2, 500));
    assert!(pages[1].columns.separator && !pages[2].columns.separator);
    assert_eq!(pages[1].first_number, Some(7));
    assert_eq!(pages[1].number_format, PageNumbers::LowerRoman);
    assert_eq!(pages[0].number_format, PageNumbers::Decimal);
    let own = pages[2].columns.own().unwrap();
    let own: Vec<_> = own.iter().map(|c| (c.width, c.gap)).collect();
    assert_eq!(own, [(2000, 300), (3000, 400), (3326, 0)]);
    assert!(changed_parts(&bytes, &file.save(&doc).unwrap()).is_empty());
}

#[test]
fn a_changed_section_keeps_what_the_model_does_not_know() {
    let bytes = sample();
    let (mut doc, file) = open(&bytes).unwrap();
    let two = doc.sections()[1];
    let page = PageSetup {
        start: SectionStart::EvenPage,
        columns: Columns::default(),
        first_number: None,
        ..*doc.section_page(two).unwrap()
    };
    let op = doc.set_section_page(two, page).unwrap();
    doc.apply(&op).unwrap();
    let saved = reopen(&file, &doc);
    assert_eq!(changed_parts(&bytes, &saved), ["/word/document.xml"]);
    let xml = part_text(&saved, "/word/document.xml");
    let new = sect(
        r#"<w:type w:val="evenPage"/>"#,
        r#"<w:pgNumType w:fmt="lowerRoman"/><w:cols w:space="720"/>"#,
    );
    assert!(xml.contains(&new), "{xml}");
    // The other two are as they were.
    let old = part_text(&bytes, "/word/document.xml");
    let end = |s: &str| s[s.rfind("<w:p>").unwrap()..].to_string();
    assert_eq!(end(&xml), end(&old));
}

#[test]
fn new_breaks_take_the_setup_and_the_header_along() {
    let (mut doc, file) = open(&sample()).unwrap();
    let header = state(&doc)[0].1.clone();
    assert!(!header.is_empty());
    // Cut the first section in two; its header goes to the first part.
    let first = doc.body()[0];
    let (_, ops) = doc
        .insert_section_break(Pos::new(first, "पहि".len()), SectionStart::Continuous)
        .unwrap();
    run(&mut doc, ops);
    // Enter in the last paragraph of a section moves its break.
    let end = doc.body()[2];
    let new_id = doc.new_block_id();
    run(
        &mut doc,
        vec![DocOp::Split {
            at: Pos::new(end, 3),
            new_id,
            format: None,
        }],
    );
    let bytes = reopen(&file, &doc);
    assert_eq!(state(&doc).len(), 4);
    assert!(state(&doc).iter().all(|s| s.1 == header));
    let xml = part_text(&bytes, "/word/document.xml");
    // Borders are on all four, the header's part is used again.
    assert_eq!(xml.matches(KEPT).count(), 4);
    assert_eq!(xml.matches("headerReference").count(), 1);
    assert!(xml.contains(r#"r:id="rId30""#));
    let names = |b: &[u8]| parts(b).into_keys().collect::<Vec<_>>();
    assert_eq!(names(&bytes), names(&sample()));

    // Taking every break out leaves one section with the last one's paper.
    while let Section::EndedBy(b) = doc.sections()[0] {
        let ops = doc.remove_section_break(b).unwrap();
        run(&mut doc, ops);
    }
    let bytes = reopen(&file, &doc);
    let xml = part_text(&bytes, "/word/document.xml");
    assert_eq!(xml.matches("<w:sectPr").count(), 1);
    assert_eq!(state(&doc)[0].1, header);
    assert_eq!(doc.page.columns.count, 3);
}

/// A new document with a two-column section between two others.
fn made() -> Doc {
    let mut doc = blank();
    let mut ids = Vec::new();
    for t in ["शीर्षक title", "in two columns स्तम्भ", "wide again"] {
        let p = Paragraph::new(t, ParaFormat::default());
        ids.push(doc.append(Container::Body, Block::Paragraph(p)).unwrap());
    }
    let place = HeaderPlace::new(Section::Last, HeaderKind::Header, HeaderPages::Default);
    headers::set(&mut doc, place, &["हेडर header"]);
    for id in [ids[1], ids[2]] {
        let (_, ops) = doc
            .insert_section_break(Pos::new(id, 0), SectionStart::Continuous)
            .unwrap();
        run(&mut doc, ops);
    }
    let two = doc.section_of(ids[1]).unwrap();
    let page = PageSetup {
        columns: Columns {
            separator: true,
            ..Columns::equal(2, 700)
        },
        ..*doc.section_page(two).unwrap()
    };
    let op = doc.set_section_page(two, page).unwrap();
    doc.apply(&op).unwrap();
    let page = PageSetup {
        width: 16838,
        height: 11906,
        landscape: true,
        start: SectionStart::OddPage,
        first_number: Some(5),
        number_format: PageNumbers::Devanagari,
        ..doc.page
    };
    doc.apply(&DocOp::SetPage(page)).unwrap();
    doc
}

#[test]
fn a_new_document_with_sections_reads_back() {
    reopen(&DocxFile::new().unwrap(), &made());
}

pub(super) fn write_samples(dir: &std::path::Path) {
    let write = |name: &str, bytes: Vec<u8>| std::fs::write(dir.join(name), bytes).unwrap();
    write("sections.docx", save_new(&made()).unwrap());
    let (mut doc, file) = open(&sample()).unwrap();
    let first = doc.body()[0];
    let (_, ops) = doc
        .insert_section_break(Pos::new(first, 0), SectionStart::EvenPage)
        .unwrap();
    run(&mut doc, ops);
    write("sections-edited.docx", file.save(&doc).unwrap());
}

/// Sizes and counts from a broken file do not reach the model.
#[test]
fn impossible_columns_and_sizes_are_left_to_the_file() {
    let good = part_text(&sample(), "/word/document.xml");
    for (from, to) in [
        (r#"w:num="2""#, r#"w:num="999""#),
        (r#"w:num="2""#, r#"w:num="-2""#),
        (r#"w:w="2000""#, r#"w:w="99999999999""#),
        (r#"w:w="11906""#, r#"w:w="0""#),
    ] {
        let mut p = Package::open(&sample()).unwrap();
        p.set_part("/word/document.xml", crate::MAIN_CT, good.replace(from, to))
            .unwrap();
        let bytes = p.save().unwrap();
        let (mut doc, file) = open(&bytes).unwrap();
        for s in doc.sections() {
            assert!(doc.section_page(s).unwrap().is_valid(), "{to}");
        }
        assert!(changed_parts(&bytes, &file.save(&doc).unwrap()).is_empty());
        // Every setup can be set and taken back.
        for s in doc.sections() {
            let page = *doc.section_page(s).unwrap();
            let op = doc.set_section_page(s, PageSetup::a4()).unwrap();
            let undo = doc.apply(&op).unwrap();
            doc.apply(&undo).unwrap();
            assert_eq!(doc.section_page(s), Some(&page));
        }
    }
}

/// As Word writes them: "start at 5" is `w:start="4"`.
#[test]
fn line_numbers_breaks_and_hyphenation() {
    let ns = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
    let ppr = r#"<w:pPr><w:keepNext/><w:keepLines w:val="0"/><w:pageBreakBefore/><w:widowControl w:val="0"/><w:suppressLineNumbers/><w:suppressAutoHyphens/><w:contextualSpacing/></w:pPr>"#;
    let runs = r#"<w:r><w:t>a</w:t><w:br w:type="column"/><w:t>ख</w:t><w:br w:type="textWrapping" w:clear="all"/><w:t>c</w:t></w:r>"#;
    let sect = r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/><w:lnNumType w:countBy="1" w:start="4" w:restart="newSection"/><w:cols w:space="708"/></w:sectPr>"#;
    let mut p = Package::open(&super::fixture()).unwrap();
    let main = format!(
        "<w:document {ns}><w:body><w:p>{ppr}{runs}</w:p><w:p/>{sect}</w:body></w:document>"
    );
    p.set_part("/word/document.xml", crate::MAIN_CT, main)
        .unwrap();
    let settings = format!(
        r#"<w:settings {ns}><w:zoom w:percent="100"/><w:defaultTabStop w:val="720"/><w:autoHyphenation/><w:consecutiveHyphenLimit w:val="2"/><w:hyphenationZone w:val="425"/><w:doNotHyphenateCaps/><w:compat><w:doNotUseHTMLParagraphAutoSpacing/></w:compat></w:settings>"#
    );
    let ct = "application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml";
    p.set_part("/word/settings.xml", ct, settings.clone())
        .unwrap();
    // The fixture may lack the relationship.
    if !p
        .relationships(Some("/word/document.xml"))
        .unwrap()
        .iter()
        .any(|r| r.rel_type.ends_with("/settings"))
    {
        p.add_relationship(
            Some("/word/document.xml"),
            rel("rId77", "settings", "settings.xml"),
        )
        .unwrap();
    }
    let bytes = p.save().unwrap();
    let (mut doc, file) = open(&bytes).unwrap();
    let ids = paragraphs(&doc);
    let first = doc.paragraph(ids[0]).unwrap();
    assert_eq!(first.text.text, "a\u{E}ख\u{F}c");
    let f = &first.format;
    let flags = |f: &ParaFormat| {
        [
            f.keep_next,
            f.keep_lines,
            f.page_break_before,
            f.widow_control,
            f.no_line_numbers,
            f.no_hyphens,
            f.contextual,
        ]
    };
    let on = Some(true);
    assert_eq!(flags(f), [on, Some(false), on, Some(false), on, on, on]);
    let numbers = LineNumbers {
        start: 5,
        every: 1,
        distance: None,
        restart: LineRestart::Section,
    };
    assert_eq!(doc.page.line_numbers, Some(numbers));
    let hyphens = Hyphenation {
        auto: true,
        zone: 425,
        limit: 2,
        caps: false,
    };
    assert_eq!((doc.hyphenation, doc.adds_spacing), (hyphens, true));
    assert!(changed_parts(&bytes, &file.save(&doc).unwrap()).is_empty());

    // All of it changed: the elements stand where the schema wants them.
    let page = PageSetup {
        line_numbers: Some(LineNumbers {
            start: 1,
            every: 3,
            distance: Some(200),
            restart: LineRestart::Never,
        }),
        ..doc.page
    };
    let copy = f.clone();
    let props = [
        ParaProp::KeepLines(on),
        ParaProp::KeepNext(on),
        ParaProp::NoHyphens(on),
        ParaProp::Contextual(on),
        ParaProp::PageBreakBefore(Some(false)),
    ];
    run(
        &mut doc,
        vec![
            DocOp::SetPage(page),
            DocOp::SetHyphenation(Hyphenation::default()),
            DocOp::insert_text(Pos::new(ids[0], 0), "\u{E}\u{F}", Default::default()),
            DocOp::FormatParagraph {
                block: ids[1],
                props: props.to_vec(),
            },
        ],
    );
    let saved = file.save(&doc).unwrap();
    let main = part_text(&saved, "/word/document.xml");
    assert!(
        main.contains(
            r#"<w:lnNumType w:countBy="3" w:restart="continuous" w:distance="200"/><w:cols"#
        ),
        "{main}"
    );
    assert!(main.contains(r#"<w:br w:type="column"/><w:br w:type="textWrapping" w:clear="all"/>"#));
    assert!(main.contains(r#"<w:keepNext/><w:keepLines/><w:pageBreakBefore w:val="0"/><w:suppressAutoHyphens/><w:contextualSpacing/>"#));
    let settings = part_text(&saved, "/word/settings.xml");
    assert!(settings.contains(r#"<w:defaultTabStop w:val="720"/><w:compat>"#));
    let (again, _) = open(&saved).unwrap();
    assert_eq!(again.page, doc.page);
    assert_eq!(again.hyphenation, Hyphenation::default());
    let ids = paragraphs(&again);
    assert_eq!(
        flags(&again.paragraph(ids[0]).unwrap().format),
        flags(&copy)
    );
    assert_eq!(
        again.paragraph(ids[0]).unwrap().text.text,
        "\u{E}\u{F}a\u{E}ख\u{F}c"
    );

    // And in a file made from nothing.
    let mut new = new_document();
    let page0 = new.page;
    run(
        &mut new,
        vec![
            DocOp::SetPage(PageSetup {
                line_numbers: Some(numbers),
                ..page0
            }),
            DocOp::SetHyphenation(hyphens),
        ],
    );
    let (back, _) = open(&crate::save_new(&new).unwrap()).unwrap();
    assert_eq!(
        (back.page.line_numbers, back.hyphenation),
        (Some(numbers), hyphens)
    );
}

#[test]
fn page_numbers_change_one_thing_at_a_time() {
    let old = r#"<w:pgNumType w:fmt="lowerRoman" w:start="7" w:chapStyle="1"/>"#;
    let mut p = Package::open(&sample()).unwrap();
    let name = "/word/document.xml";
    let xml =
        part_text(&sample(), name).replace(r#"<w:pgNumType w:fmt="lowerRoman" w:start="7"/>"#, old);
    assert!(xml.contains(old));
    let kind = p.content_type(name).unwrap().to_string();
    p.set_part(name, &kind, xml.into_bytes()).unwrap();
    let bytes = p.save().unwrap();
    let with = |change: fn(&mut PageSetup)| {
        let (mut doc, file) = open(&bytes).unwrap();
        let two = doc.sections()[1];
        let mut page = *doc.section_page(two).unwrap();
        change(&mut page);
        let op = doc.set_section_page(two, page).unwrap();
        doc.apply(&op).unwrap();
        part_text(&reopen(&file, &doc), name)
    };
    let xml = with(|p| p.number_format = PageNumbers::Dashes);
    assert!(xml.contains(r#"<w:pgNumType w:fmt="numberInDash" w:start="7" w:chapStyle="1"/>"#));
    let xml = with(|p| p.number_format = PageNumbers::Decimal);
    assert!(xml.contains(r#"<w:pgNumType w:start="7" w:chapStyle="1"/>"#));
    let xml = with(|p| p.first_number = Some(1));
    assert!(xml.contains(r#"<w:pgNumType w:fmt="lowerRoman" w:start="1" w:chapStyle="1"/>"#));
}
