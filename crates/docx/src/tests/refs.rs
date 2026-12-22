//! Bookmarks, fields, tables of contents and captions in files.

use ed_model::doc_ops::{RefShows, RefTarget};

use super::*;
use crate::DocxFile;

/// A run with a part of a field.
fn mark(kind: &str) -> String {
    format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#)
}

fn field(code: &str, result: &str) -> String {
    let code = format!(r#"<w:r><w:instrText xml:space="preserve"> {code} </w:instrText></w:r>"#);
    let result = format!("<w:r><w:t>{result}</w:t></w:r>");
    [
        &mark("begin"),
        &code,
        &mark("separate"),
        &result,
        &mark("end"),
    ]
    .map(|s| s.as_str())
    .concat()
}

fn heading(level: u8, id: u8, text: &str) -> String {
    format!(
        r#"<w:p><w:pPr><w:pStyle w:val="Heading{level}"/></w:pPr><w:bookmarkStart w:id="{id}" w:name="_Toc20000000{id}"/><w:r><w:t>{text}</w:t></w:r><w:bookmarkEnd w:id="{id}"/></w:p>"#
    )
}

/// The start of a line of a table of contents as Word writes it.
fn line(id: u8, first: &str, text: &str, page: &str) -> String {
    let link = format!(
        r#"<w:hyperlink w:anchor="_Toc20000000{id}" w:history="1"><w:r><w:t>{text}</w:t></w:r><w:r><w:tab/></w:r>{}</w:hyperlink>"#,
        field(&format!(r"PAGEREF _Toc20000000{id} \h"), page)
    );
    format!(
        r#"<w:p><w:pPr><w:pStyle w:val="TOC1"/><w:tabs><w:tab w:val="right" w:leader="dot" w:pos="9016"/></w:tabs></w:pPr>{first}{link}</w:p>"#
    )
}

const TOC_START: &str = r#"<w:sdt><w:sdtPr><w:id w:val="77"/><w:docPartObj><w:docPartGallery w:val="Table of Contents"/><w:docPartUnique/></w:docPartObj></w:sdtPr><w:sdtContent>"#;

/// A table of contents in a content control, two headings, a caption with
/// a simple field, and references to it.
fn sample() -> Vec<u8> {
    let code = r#"<w:r><w:instrText xml:space="preserve"> TOC \o &quot;1-3&quot; \h \z \u </w:instrText></w:r>"#;
    let code = [&mark("begin"), code, &mark("separate")].concat();
    let body = [
        TOC_START,
        r#"<w:p><w:r><w:t>विषयसूची</w:t></w:r></w:p>"#,
        &line(1, &code, "First &amp; best", "1"),
        &line(2, "", "दोस्रो", "1"),
        &format!("<w:p>{}</w:p>", mark("end")),
        "</w:sdtContent></w:sdt>",
        &heading(1, 1, "First &amp; best"),
        r#"<w:bookmarkStart w:id="8" w:name="whole"/><w:p><w:r><w:t>one</w:t></w:r></w:p><w:p><w:r><w:t>two</w:t></w:r></w:p><w:bookmarkEnd w:id="8"/>"#,
        &heading(1, 2, "दोस्रो"),
        r#"<w:p><w:bookmarkStart w:id="9" w:name="_Ref7"/><w:r><w:t xml:space="preserve">Figure </w:t></w:r><w:fldSimple w:instr=" SEQ Figure \* ARABIC "><w:r><w:t>4</w:t></w:r></w:fldSimple><w:bookmarkEnd w:id="9"/></w:p>"#,
        &format!(r#"<w:p><w:r><w:t xml:space="preserve">see </w:t></w:r>{}</w:p>"#, field(r"REF _Ref7 \h", "Figure 4")),
    ]
    .concat();
    super::tables::with_body(&body)
}

fn run(doc: &mut Doc, ops: Vec<DocOp>) {
    for op in ops {
        doc.apply(&op).unwrap();
    }
}

fn text_at(doc: &Doc, block: BlockId, text: &str) -> Pos {
    let p = doc.paragraph(block).unwrap();
    Pos::new(block, p.text.text.find(text).unwrap())
}

fn shown(doc: &Doc) -> Vec<String> {
    texts(doc).iter().map(|t| t.replace(OBJECT, "")).collect()
}

/// Text, bookmarks and fields.
type State = (
    Vec<String>,
    Vec<(String, usize, usize)>,
    Vec<(String, usize, usize)>,
);

fn state(doc: &Doc) -> State {
    let order = paragraphs(doc);
    let at = |p: Pos| order.iter().position(|b| *b == p.block).unwrap() * 1000 + p.offset;
    let marks = doc.bookmarks().into_iter();
    let fields = doc.fields().into_iter();
    (
        texts(doc),
        marks.map(|b| (b.name, at(b.start), at(b.end))).collect(),
        fields.map(|f| (f.code, at(f.start), at(f.end))).collect(),
    )
}

fn saves(file: &DocxFile, doc: &Doc) -> String {
    let bytes = file.save(doc).unwrap();
    let (again, file) = open(&bytes).unwrap();
    assert_eq!(state(&again), state(doc));
    assert!(changed_parts(&bytes, &file.save(&again).unwrap()).is_empty());
    part_text(&bytes, "/word/document.xml")
}

#[test]
fn reads_a_table_of_contents_and_references() {
    let bytes = sample();
    let (mut doc, file) = open(&bytes).unwrap();
    assert!(changed_parts(&bytes, &file.save(&doc).unwrap()).is_empty());
    let names: Vec<_> = doc.bookmarks().into_iter().map(|b| b.name).collect();
    assert_eq!(names, ["_Toc200000001", "whole", "_Toc200000002", "_Ref7"]);
    let whole = doc.bookmark("whole").unwrap();
    assert_eq!(whole.start.block, find(&doc, "one"));
    assert_eq!(whole.end.block, doc.headings()[1].block);
    assert_eq!(whole.end.offset, 0, "in front of the paragraph after it");
    let codes: Vec<_> = doc
        .fields()
        .into_iter()
        .map(|f| (f.code, f.simple))
        .collect();
    let code = |c: &str, simple| (c.to_string(), simple);
    assert_eq!(
        codes,
        [
            code(r#"TOC \o "1-3" \h \z \u"#, false),
            code(r"PAGEREF _Toc200000001 \h", false),
            code(r"PAGEREF _Toc200000002 \h", false),
            code(r"SEQ Figure \* ARABIC", true),
            code(r"REF _Ref7 \h", false),
        ]
    );
    let first = doc.paragraph(find(&doc, "First")).unwrap();
    let tab = first.format.tabs.as_deref().unwrap()[0];
    assert_eq!(
        (tab.pos, tab.align, tab.leader),
        (9016, TabAlign::Right, TabLeader::Dot)
    );

    // The caption is Figure 1 now; the table of contents is as it should be.
    let ops = doc.update_fields(&|_| None);
    run(&mut doc, ops);
    assert_eq!(shown(&doc)[8..], ["Figure 1", "see Figure 1"]);
    let xml = saves(&file, &doc);
    assert!(xml.contains(TOC_START) && !xml.contains("fldSimple"));
    let old = part_text(&bytes, "/word/document.xml");
    let toc = old.find("</w:sdt>").unwrap();
    assert_eq!(xml[..toc], old[..toc], "nothing else is touched");
}

#[test]
fn an_updated_table_of_contents_stays_in_its_control() {
    let (mut doc, file) = open(&sample()).unwrap();
    let headings = doc.headings();
    assert_eq!(headings.len(), 2);
    let h = headings[1].block;
    let at = text_at(&doc, h, "रो");
    let new = doc.new_block_id();
    let ops = vec![DocOp::Split {
        at,
        new_id: new,
        format: None,
    }];
    run(&mut doc, ops);
    let ops = doc.update_fields(&|p| Some(if p.block == new { "12" } else { "3" }.into()));
    run(&mut doc, ops);
    assert_eq!(
        shown(&doc)[..5],
        ["विषयसूची", "First & best\t3", "दोस्\t3", "रो\t12", ""]
    );
    let xml = saves(&file, &doc);
    let control = &xml[xml.find(TOC_START).unwrap()..xml.find("</w:sdtContent>").unwrap()];
    assert_eq!(control.matches("PAGEREF").count(), 3);
    assert_eq!(
        control.matches("<w:p>").count() + control.matches("<w:p ").count(),
        5
    );

    // Without the blocks in it the control goes.
    let first = doc.body()[0];
    run(&mut doc, vec![DocOp::DeleteBlocks { first, count: 5 }]);
    assert!(!saves(&file, &doc).contains("sdt"));
    // Blocks that moved out of it take it apart.
    let (mut doc, file) = open(&sample()).unwrap();
    let (first, last) = (doc.body()[0], *doc.body().last().unwrap());
    let op = DocOp::MoveBlocks {
        first,
        count: 1,
        parent: Container::Body,
        after: Some(last),
    };
    run(&mut doc, vec![op]);
    assert!(!saves(&file, &doc).contains("sdt"));
}

#[test]
fn markers_between_blocks_are_written_once() {
    let (mut doc, file) = open(&sample()).unwrap();
    let whole = |xml: &str| {
        let count = |s: &str| xml.matches(s).count();
        (
            count(r#"w:name="whole""#),
            count(r#"<w:bookmarkEnd w:id="8"/>"#),
        )
    };
    // The paragraph with the start goes: the marker stays.
    let one = find(&doc, "one");
    let before = doc.clone();
    run(
        &mut doc,
        vec![DocOp::DeleteBlocks {
            first: one,
            count: 1,
        }],
    );
    assert_eq!(
        whole(&part_text(&file.save(&doc).unwrap(), "/word/document.xml")),
        (1, 1)
    );
    // It is joined with another: the marker is in there.
    let mut doc = before.clone();
    let h = doc.headings()[0].block;
    run(&mut doc, vec![DocOp::Join { first: h }]);
    assert_eq!(whole(&saves(&file, &doc)), (1, 1));
    // The user takes the bookmark away.
    let mut doc = before;
    let ops = doc.remove_bookmark("whole");
    run(&mut doc, ops);
    assert_eq!(whole(&saves(&file, &doc)), (0, 0));
}

/// A new document with a table of contents, captions and references.
fn made() -> Doc {
    let mut doc = blank();
    let first = doc.body()[0];
    let mut after = first;
    let texts = [
        ("Heading1", "परिचय"),
        ("Normal", "The figure is "),
        ("Heading2", "Details & \"more\""),
        ("Normal", "last"),
    ];
    let mut ids = Vec::new();
    for (style, text) in texts {
        let format = ParaFormat {
            style: Some(style.into()),
            ..ParaFormat::default()
        };
        let id = doc.new_block_id();
        let p = Paragraph::new(text, format);
        run(
            &mut doc,
            vec![DocOp::insert_paragraph(Container::Body, Some(after), id, p)],
        );
        ids.push(id);
        after = id;
    }
    let none = |_: Pos| None;
    let digits = [NumFormat::Decimal, NumFormat::Devanagari];
    let mut captions = Vec::new();
    for (label, format) in ["Figure", "चित्र"].into_iter().zip(&digits) {
        for text in [": पहिलो", ": second"] {
            let last = *doc.body().last().unwrap();
            let (id, ops) = doc.insert_caption(last, true, label, format, text).unwrap();
            run(&mut doc, ops);
            captions.push(id);
        }
    }
    let refs = [
        (RefTarget::Caption(captions[1]), RefShows::Text),
        (RefTarget::Caption(captions[3]), RefShows::Text),
        (RefTarget::Paragraph(ids[2]), RefShows::Text),
        (RefTarget::Paragraph(ids[2]), RefShows::Page),
    ];
    for (target, shows) in refs {
        let end = doc.paragraph(ids[1]).unwrap().text.len();
        let at = Pos::new(ids[1], end);
        run(
            &mut doc,
            vec![DocOp::insert_text(at, " / ", CharFormat::default())],
        );
        let at = Pos::new(ids[1], end + 3);
        let ops = doc
            .insert_cross_reference(at, &target, shows, &none)
            .unwrap();
        run(&mut doc, ops);
    }
    let len = doc.paragraph(ids[3]).unwrap().text.len();
    let (a, b) = (Pos::new(ids[2], 3), Pos::new(ids[3], len));
    let ops = doc.insert_bookmark("मेरो_नाम", a, b).unwrap();
    run(&mut doc, ops);
    for code in [Doc::figures_code("Figure"), Doc::toc_code(1..=3)] {
        let (_, ops) = doc
            .insert_toc(Some(first), Some("Contents"), &code, &none)
            .unwrap();
        run(&mut doc, ops);
    }
    doc
}

#[test]
fn a_new_document_with_fields_reads_back() {
    let doc = made();
    let bytes = save_new(&doc).unwrap();
    let (again, _) = open(&bytes).unwrap();
    assert_eq!(state(&again), state(&doc));
    assert_eq!(
        shown(&doc)[1..9],
        [
            "Contents",
            "परिचय\t1",
            "Details & \"more\"\t1",
            "",
            "Contents",
            "Figure 1: पहिलो\t1",
            "Figure 2: second\t1",
            "",
        ]
    );
    assert!(
        shown(&doc)
            .contains(&"The figure is  / Figure 2 / चित्र २ / Details & \"more\" / 1".to_string())
    );
    let line = again.paragraph(again.body()[3]).unwrap();
    let f = again.resolve_para(&line.format);
    assert_eq!(f.tabs.as_deref().unwrap().len(), 1);
    assert_eq!(f.indent_left, Some(220));
}

/// The page number of a place in a document where every page starts with a
/// break: a section break to the next page or a page break.
fn page_by_breaks(doc: &Doc) -> impl Fn(Pos) -> Option<String> + use<> {
    let mut starts = Vec::new();
    let mut page = 1;
    for id in doc.body() {
        let text = doc.paragraph(*id).map_or("", |p| p.text.text.as_str());
        starts.push((Pos::new(*id, 0), page));
        for (at, _) in text.match_indices(PAGE_BREAK) {
            page += 1;
            starts.push((Pos::new(*id, at + 1), page));
        }
        if doc.section_break(*id).is_some() {
            page = doc.page.first_number.unwrap_or(page + 1);
        }
    }
    move |pos: Pos| {
        let here = starts.iter().filter(|(p, _)| p.block == pos.block);
        let last = here.take_while(|(p, _)| p.offset <= pos.offset).last();
        last.map(|(_, page)| page.to_string())
    }
}

/// A document of 40 pages: a table of contents and a table of figures, then
/// chapters of two or one page, each with a caption and references to the
/// chapters around it. With `first` the pages after the tables count from
/// there, without it they go on.
fn long(first: Option<u32>) -> Doc {
    let mut doc = blank();
    let front = doc.body()[0];
    let none = |_: Pos| None;
    let (_, ops) = doc
        .insert_section_break(Pos::new(front, 0), SectionStart::NextPage)
        .unwrap();
    run(&mut doc, ops);
    let page = PageSetup {
        first_number: first,
        ..doc.page
    };
    run(&mut doc, vec![DocOp::SetPage(page)]);
    for n in 1..=2 {
        let name = format!("heading {n}");
        assert!(doc.style_named(&name).is_some());
    }
    let mut chapters = Vec::new();
    let mut captions = Vec::new();
    let add = |doc: &mut Doc, text: &str, style: Option<&str>| {
        let format = ParaFormat {
            style: style.map(str::to_string),
            ..ParaFormat::default()
        };
        let p = Block::Paragraph(Paragraph::new(text, format));
        doc.append(Container::Body, p).unwrap()
    };
    for n in 1..=26 {
        let title = format!("Chapter {n} अध्याय");
        chapters.push(add(&mut doc, &title, Some("Heading1")));
        let mut last = add(&mut doc, "Some words of the chapter.", None);
        if n % 2 == 0 {
            add(&mut doc, &PAGE_BREAK.to_string(), None);
            chapters.push(add(&mut doc, &format!("Part {n}"), Some("Heading2")));
            last = add(&mut doc, "On its second page.", None);
        }
        let format = NumFormat::Decimal;
        let (id, ops) = doc
            .insert_caption(last, true, "Figure", &format, ": picture")
            .unwrap();
        run(&mut doc, ops);
        captions.push(id);
        if n < 26 {
            add(&mut doc, &PAGE_BREAK.to_string(), None);
        }
    }
    for (i, caption) in captions.iter().enumerate() {
        let targets = [
            RefTarget::Paragraph(chapters[(i * 7 + 20) % chapters.len()]),
            RefTarget::Caption(captions[(i * 5 + 11) % captions.len()]),
        ];
        for target in targets {
            let len = doc.paragraph(*caption).unwrap().text.len();
            let at = Pos::new(*caption, len);
            let words = DocOp::insert_text(at, ", see page ", CharFormat::default());
            run(&mut doc, vec![words]);
            let at = Pos::new(*caption, len + ", see page ".len());
            let ops = doc
                .insert_cross_reference(at, &target, RefShows::Page, &none)
                .unwrap();
            run(&mut doc, ops);
        }
    }
    // One page for the tables: the pages after it go on from 2.
    let codes = match first {
        Some(_) => vec![Doc::figures_code("Figure"), Doc::toc_code(1..=2)],
        None => vec![Doc::toc_code(1..=1)],
    };
    for code in codes {
        let (_, ops) = doc
            .insert_toc(None, Some("Contents"), &code, &none)
            .unwrap();
        run(&mut doc, ops);
    }
    let pages = page_by_breaks(&doc);
    let ops = doc.update_fields(&pages);
    run(&mut doc, ops);
    doc
}

#[test]
fn page_numbers_run_over_many_pages() {
    for (first, chapter_26) in [(Some(1), "38"), (None, "39")] {
        let doc = long(first);
        // 13 chapters of one page and 12 of two are before the last.
        let line = format!("Chapter 26 अध्याय\t{chapter_26}");
        assert!(shown(&doc).contains(&line), "{line}");
        // Another update finds nothing to do.
        let pages = page_by_breaks(&doc);
        assert!(doc.update_fields(&pages).is_empty());
        let (again, _) = open(&save_new(&doc).unwrap()).unwrap();
        assert_eq!(shown(&again), shown(&doc));
    }
}

pub(super) fn write_samples(dir: &std::path::Path) {
    let write = |name: &str, bytes: Vec<u8>| std::fs::write(dir.join(name), bytes).unwrap();
    write("refs.docx", save_new(&made()).unwrap());
    write("long.docx", save_new(&long(Some(1))).unwrap());
    write("long-on.docx", save_new(&long(None)).unwrap());
    let (mut doc, file) = open(&sample()).unwrap();
    let h = doc.headings()[1].block;
    let new = doc.new_block_id();
    let at = text_at(&doc, h, "रो");
    run(
        &mut doc,
        vec![DocOp::Split {
            at,
            new_id: new,
            format: None,
        }],
    );
    let ops = doc.update_fields(&|_| Some("1".into()));
    run(&mut doc, ops);
    write("refs-edited.docx", file.save(&doc).unwrap());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(150))]

    #[test]
    fn corrupted_fields_never_panic(
        offset in any::<usize>(),
        junk in proptest::collection::vec(any::<u8>(), 1..12),
    ) {
        let mut p = Package::open(&sample()).unwrap();
        let mut data = p.part("/word/document.xml").unwrap().to_vec();
        let start = offset % data.len();
        for (i, b) in junk.iter().enumerate() {
            if let Some(d) = data.get_mut(start + i) {
                *d = *b;
            }
        }
        if p.set_part("/word/document.xml", crate::MAIN_CT, data).is_err() {
            return Ok(());
        }
        if let Ok((mut doc, file)) = p.save().map_err(crate::Error::from).and_then(|b| open(&b)) {
            let ops = doc.update_fields(&|p| Some(p.offset.to_string()));
            run(&mut doc, ops);
            let _ = file.save(&doc);
            for b in doc.bookmarks() {
                let ops = doc.remove_bookmark(&b.name);
                run(&mut doc, ops);
            }
            touch_all(&mut doc);
            let _ = file.save(&doc);
        }
    }

    /// Whatever codes a field has, taking them apart and updating is safe.
    #[test]
    fn random_codes_never_panic(code in r#"(TOC|SEQ|REF|PAGEREF|toc)( |\\[a-z*]|"[^"]{0,4}"?|[0-9]{1,12}|-|_Ref7|\PC){0,12}"#) {
        let mut doc = blank();
        let at = Pos::new(doc.body()[0], 0);
        if let Ok(ops) = doc.insert_field(at, &code, "x") {
            run(&mut doc, ops);
            let ops = doc.update_fields(&|_| Some("2".into()));
            run(&mut doc, ops);
            let (again, _) = open(&save_new(&doc).unwrap()).unwrap();
            prop_assert_eq!(shown(&again), shown(&doc));
        }
    }
}
