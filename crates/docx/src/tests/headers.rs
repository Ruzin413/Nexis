//! Headers, footers and page numbers.

use super::*;
use HeaderKind::{Footer, Header};
use HeaderPages::{Default as Usual, Even, First};

const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

/// Word's "Page X of Y" footer: content controls inside each other.
const FOOTER_BLOCKS: &str = r#"<w:sdt><w:sdtPr><w:id w:val="-1"/><w:docPartObj><w:docPartGallery w:val="Page Numbers (Bottom of Page)"/><w:docPartUnique/></w:docPartObj></w:sdtPr><w:sdtContent><w:sdt><w:sdtPr><w:id w:val="-2"/></w:sdtPr><w:sdtContent><w:p><w:pPr><w:pStyle w:val="Footer"/><w:jc w:val="center"/></w:pPr><w:r><w:t xml:space="preserve">पृष्ठ </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:rPr><w:b/></w:rPr><w:instrText xml:space="preserve"> PAGE  \* MERGEFORMAT </w:instrText></w:r><w:r><w:rPr><w:b/></w:rPr><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:rPr><w:b/><w:noProof/></w:rPr><w:t>2</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:fldChar w:fldCharType="end"/></w:r><w:r><w:t xml:space="preserve"> of </w:t></w:r><w:fldSimple w:instr=" NUMPAGES "><w:r><w:t>9</w:t></w:r></w:fldSimple></w:p></w:sdtContent></w:sdt></w:sdtContent></w:sdt><w:p><w:pPr><w:pStyle w:val="Footer"/></w:pPr></w:p>"#;

/// A header with a link, a picture from its own relationships and a shape
/// the model does not know.
const HEADER2: &str = r#"<w:p w:rsidR="00FF"><w:r><w:t xml:space="preserve">Annual report </w:t></w:r><w:hyperlink r:id="rId1"><w:r><w:t>site</w:t></w:r></w:hyperlink><w:r><w:pict><v:shape xmlns:v="urn:schemas-microsoft-com:vml" id="mark"><v:imagedata r:id="rId2"/></v:shape></w:pict></w:r></w:p>"#;

fn sect(refs: &str) -> String {
    format!(
        r#"<w:sectPr>{refs}<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/><w:cols w:space="708"/><w:titlePg/></w:sectPr>"#
    )
}

/// Two sections. The first uses header 1 and footer 1; the last has its own
/// default header (header 2), and header 1 again for first pages.
pub(super) fn fixture() -> Vec<u8> {
    let one = sect(
        r#"<w:headerReference w:type="default" r:id="rId30"/><w:footerReference w:type="default" r:id="rId31"/>"#,
    )
    .replace("<w:titlePg/>", "");
    let two = sect(
        r#"<w:headerReference w:type="default" r:id="rId32"/><w:headerReference w:type="first" r:id="rId30"/>"#,
    );
    let body = format!(
        r#"<w:p><w:r><w:t>one</w:t></w:r></w:p><w:p><w:pPr>{one}</w:pPr><w:r><w:t>end of one</w:t></w:r></w:p><w:p><w:r><w:t>two</w:t></w:r></w:p>{two}"#
    );
    let mut p = Package::open(&super::fixture()).unwrap();
    let decl = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
    for (name, kind, text) in [
        (
            "/word/document.xml",
            "document.main",
            format!("{decl}<w:document {NS}><w:body>{body}</w:body></w:document>"),
        ),
        (
            "/word/header2.xml",
            "header",
            format!("{decl}<w:hdr {NS}>{HEADER2}</w:hdr>"),
        ),
        (
            "/word/footer1.xml",
            "footer",
            format!("{decl}<w:ftr {NS}>{FOOTER_BLOCKS}</w:ftr>"),
        ),
        (
            "/word/settings.xml",
            "settings",
            format!(
                r#"{decl}<w:settings {NS}><w:zoom w:percent="100"/><w:defaultTabStop w:val="720"/><w:characterSpacingControl w:val="doNotCompress"/></w:settings>"#
            ),
        ),
    ] {
        p.set_part(name, &format!("{CT}{kind}+xml"), text).unwrap();
    }
    let main = Some("/word/document.xml");
    for r in [
        rel("rId31", "footer", "footer1.xml"),
        rel("rId32", "header", "header2.xml"),
        rel("rId33", "settings", "settings.xml"),
    ] {
        p.add_relationship(main, r).unwrap();
    }
    let header = Some("/word/header2.xml");
    let link = Relationship {
        external: true,
        ..rel("rId1", "hyperlink", "https://example.com/h")
    };
    p.add_relationship(header, link).unwrap();
    p.add_relationship(header, rel("rId2", "image", "media/image1.png"))
        .unwrap();
    p.save().unwrap()
}

/// Gives a section a header with these paragraphs.
pub(super) fn set(doc: &mut Doc, place: HeaderPlace, texts: &[&str]) {
    let mut f = Fragment::default();
    for t in texts {
        let id = doc.new_block_id();
        f.top.push(id);
        let p = Paragraph::new(t, ParaFormat::default());
        f.blocks.push((id, Block::Paragraph(p)));
    }
    for op in doc.set_header(place, f) {
        doc.apply(&op).unwrap();
    }
}

fn shown(doc: &Doc, place: HeaderPlace) -> Vec<String> {
    doc.children(Container::Header(place))
        .unwrap_or_default()
        .iter()
        .map(|b| doc.paragraph(*b).unwrap().text.text.clone())
        .collect()
}

fn first_block(doc: &Doc, place: HeaderPlace) -> BlockId {
    doc.children(Container::Header(place)).unwrap()[0]
}

fn insert(doc: &mut Doc, id: BlockId, text: &str) {
    let op = DocOp::insert_text(Pos::new(id, 0), text, CharFormat::default());
    doc.apply(&op).unwrap();
}

const LAST: Section = Section::Last;

fn place(section: Section, kind: HeaderKind, pages: HeaderPages) -> HeaderPlace {
    HeaderPlace::new(section, kind, pages)
}

#[test]
fn reads_sections_headers_and_page_fields() {
    let bytes = fixture();
    let (doc, file) = open(&bytes).unwrap();
    let one = Section::EndedBy(doc.body()[1]);
    assert_eq!(doc.sections(), [one, LAST]);
    assert_eq!(
        doc.headers(),
        [
            place(one, Header, Usual),
            place(one, Footer, Usual),
            place(LAST, Header, Usual),
            place(LAST, Header, First),
        ]
    );
    assert!(!doc.section_page(one).unwrap().first_page);
    assert!(doc.page.first_page && !doc.page.even_and_odd);
    assert_eq!(shown(&doc, place(one, Header, Usual)), ["header"]);
    assert_eq!(shown(&doc, place(LAST, Header, First)), ["header"]);
    assert_eq!(
        shown(&doc, place(LAST, Header, Usual)),
        [format!("Annual report site{OBJECT}")]
    );
    // The footer of the first section goes on in the last one.
    let footer = place(one, Footer, Usual);
    assert_eq!(doc.header_for(LAST, Footer, Usual), Some(footer));
    assert_eq!(
        shown(&doc, footer),
        [format!("पृष्ठ {OBJECT} of {OBJECT}"), String::new()]
    );
    let p = doc.paragraph(first_block(&doc, footer)).unwrap();
    let fields: Vec<_> = p.text.objects.iter().map(Inline::page_field).collect();
    assert_eq!(fields, [Some(PageField::Page), Some(PageField::PageCount)]);
    let at = p.text.text.find(OBJECT).unwrap();
    assert_eq!(p.text.format_at(at).unwrap().bold, Some(true));
    assert_eq!(texts(&doc), ["one", "end of one", "two"]);
    assert!(changed_parts(&bytes, &file.save(&doc).unwrap()).is_empty());
}

#[test]
fn an_edited_header_changes_only_its_part() {
    let bytes = fixture();
    let (mut doc, file) = open(&bytes).unwrap();
    let at = place(LAST, Header, Usual);
    let id = first_block(&doc, at);
    insert(&mut doc, id, "नयाँ ");
    let saved = file.save(&doc).unwrap();
    assert_eq!(changed_parts(&bytes, &saved), ["/word/header2.xml"]);
    let xml = part_text(&saved, "/word/header2.xml");
    assert!(xml.contains("नयाँ "));
    // The shape and the start tag are as they were.
    let shape = &HEADER2[HEADER2.find("<w:pict>").unwrap()..HEADER2.find("</w:p>").unwrap()];
    assert!(xml.contains(shape) && xml.contains(r#"<w:p w:rsidR="00FF">"#));
    let (again, _) = open(&saved).unwrap();
    assert_eq!(shown(&again, at), shown(&doc, at));
    let body: Vec<_> = again.blocks_in_order();
    assert_eq!(body.len(), 3);
}

#[test]
fn a_shared_header_is_split_when_one_section_changes_it() {
    let bytes = fixture();
    let (mut doc, file) = open(&bytes).unwrap();
    let one = doc.sections()[0];
    let id = first_block(&doc, place(LAST, Header, First));
    insert(&mut doc, id, "cover ");
    let saved = file.save(&doc).unwrap();
    assert_eq!(
        changed_parts(&bytes, &saved),
        [
            "/[Content_Types].xml",
            "/word/_rels/document.xml.rels",
            "/word/document.xml",
            "/word/header3.xml"
        ]
    );
    let (again, _) = open(&saved).unwrap();
    let one_again = again.sections()[0];
    assert_eq!(shown(&again, place(LAST, Header, First)), ["cover header"]);
    assert_eq!(shown(&doc, place(one, Header, Usual)), ["header"]);
    assert_eq!(shown(&again, place(one_again, Header, Usual)), ["header"]);
    assert!(again.page.first_page);
}

#[test]
fn page_fields_keep_their_code_and_take_new_formatting() {
    let bytes = fixture();
    let (mut doc, file) = open(&bytes).unwrap();
    let at = place(doc.sections()[0], Footer, Usual);
    let id = first_block(&doc, at);
    // Text beside the fields: both fields and both controls as they were.
    insert(&mut doc, id, "x");
    let xml = part_text(&file.save(&doc).unwrap(), "/word/footer1.xml");
    let from = |s: &str| FOOTER_BLOCKS.find(s).unwrap();
    let field = &FOOTER_BLOCKS[from("<w:r><w:rPr><w:b/></w:rPr><w:fldChar")
        ..from(r#"<w:r><w:t xml:space="preserve"> of"#)];
    assert!(xml.contains(field), "{xml}");
    assert!(
        xml.contains(r#"<w:fldSimple w:instr=" NUMPAGES "><w:r><w:t>9</w:t></w:r></w:fldSimple>"#)
    );
    assert_eq!(xml.matches("<w:sdt>").count(), 2);
    // Red page numbers.
    let len = doc.paragraph(id).unwrap().text.len();
    let red = vec![CharProp::Color(Some(Color::Rgb(0xFF0000)))];
    doc.apply(&DocOp::FormatText {
        at: Pos::new(id, 0),
        len,
        props: red,
    })
    .unwrap();
    let saved = file.save(&doc).unwrap();
    let xml = part_text(&saved, "/word/footer1.xml");
    assert!(xml.contains(r"PAGE  \* MERGEFORMAT"));
    let (again, _) = open(&saved).unwrap();
    let p = again
        .paragraph(first_block(
            &again,
            place(again.sections()[0], Footer, Usual),
        ))
        .unwrap();
    assert_eq!(p.text.objects.len(), 2);
    for s in &p.text.spans {
        assert_eq!(s.format.color, Some(Color::Rgb(0xFF0000)));
    }
}

#[test]
fn deleting_a_block_in_a_page_number_control_leaves_valid_markup() {
    let (mut doc, file) = open(&fixture()).unwrap();
    let at = place(doc.sections()[0], Footer, Usual);
    let first = first_block(&doc, at);
    doc.apply(&DocOp::DeleteBlocks { first, count: 1 }).unwrap();
    let saved = file.save(&doc).unwrap();
    let xml = part_text(&saved, "/word/footer1.xml");
    assert!(!xml.contains("sdt") && xml.contains("<w:p>"), "{xml}");
    let (again, _) = open(&saved).unwrap();
    let at = place(again.sections()[0], Footer, Usual);
    assert_eq!(shown(&again, at), [""]);
}

#[test]
fn a_bound_or_placeholder_control_stays_whole() {
    let mut p = Package::open(&fixture()).unwrap();
    let text = format!("<w:ftr {NS}>{FOOTER_BLOCKS}</w:ftr>").replace(
        r#"<w:id w:val="-2"/>"#,
        r#"<w:dataBinding w:xpath="/a" w:storeItemID="{0}"/>"#,
    );
    p.set_part("/word/footer1.xml", &format!("{CT}footer+xml"), text)
        .unwrap();
    let (doc, _) = open(&p.save().unwrap()).unwrap();
    let at = place(doc.sections()[0], Footer, Usual);
    let first = doc.block(first_block(&doc, at)).unwrap();
    assert!(matches!(first, Block::Opaque(o) if o.text == "पृष्ठ 2 of 9"));
}

/// A new document with every kind of header and footer.
pub(super) fn made() -> Vec<u8> {
    let mut doc = blank();
    let body = doc.body()[0];
    insert(&mut doc, body, "first page\u{C}second page\u{C}third page");
    let page = PageSetup {
        first_page: true,
        even_and_odd: true,
        ..doc.page
    };
    doc.apply(&DocOp::SetPage(page)).unwrap();
    set(&mut doc, place(LAST, Header, Usual), &["Odd विषम"]);
    set(&mut doc, place(LAST, Header, First), &["Cover आवरण"]);
    set(&mut doc, place(LAST, Header, Even), &["Even सम"]);
    let mut text = RichText::plain("पृष्ठ ", CharFormat::default());
    text.push_object(PageField::Page.inline(), CharFormat::default());
    text.push_str(" / ", CharFormat::default());
    let bold = CharFormat {
        bold: Some(true),
        ..CharFormat::default()
    };
    text.push_object(PageField::PageCount.inline(), bold);
    for pages in [Usual, First, Even] {
        let id = doc.new_block_id();
        let p = Paragraph {
            text: text.clone(),
            format: ParaFormat::default(),
        };
        let op =
            DocOp::insert_paragraph(Container::Header(place(LAST, Footer, pages)), None, id, p);
        doc.apply(&op).unwrap();
    }
    save_new(&doc).unwrap()
}

#[test]
fn new_headers_get_parts_relationships_and_content_types() {
    let saved = made();
    let p = Package::open(&saved).unwrap();
    for kind in ["header", "footer"] {
        for n in 1..=3 {
            let name = format!("/word/{kind}{n}.xml");
            let ct = p.content_type(&name).unwrap();
            assert_eq!(ct, format!("{CT}{kind}+xml"));
        }
        let rels = p.relationships(Some("/word/document.xml")).unwrap();
        let of_kind = |r: &&Relationship| r.rel_type == format!("{REL}{kind}");
        assert_eq!(rels.iter().filter(of_kind).count(), 3);
    }
    let main = part_text(&saved, "/word/document.xml");
    // References come first in the section properties, `titlePg` near the end.
    assert!(main.contains("<w:sectPr><w:headerReference "));
    assert!(main.contains(r#"<w:cols w:space="708"/><w:titlePg/><w:docGrid"#));
    let settings = part_text(&saved, "/word/settings.xml");
    assert!(settings.contains("<w:evenAndOddHeaders/><w:characterSpacingControl"));

    let (doc, file) = open(&saved).unwrap();
    assert!(doc.page.first_page && doc.page.even_and_odd);
    assert_eq!(doc.headers().len(), 6);
    for (pages, text) in [
        (Usual, "Odd विषम"),
        (First, "Cover आवरण"),
        (Even, "Even सम"),
    ] {
        assert_eq!(shown(&doc, place(LAST, Header, pages)), [text]);
        let footer = doc
            .paragraph(first_block(&doc, place(LAST, Footer, pages)))
            .unwrap();
        assert_eq!(footer.text.text, format!("पृष्ठ {OBJECT} / {OBJECT}"));
        let fields: Vec<_> = footer.text.objects.iter().map(Inline::page_field).collect();
        assert_eq!(fields, [Some(PageField::Page), Some(PageField::PageCount)]);
        assert_eq!(footer.text.spans.last().unwrap().format.bold, Some(true));
    }
    assert!(changed_parts(&saved, &file.save(&doc).unwrap()).is_empty());
}

#[test]
fn removing_headers_removes_references_and_parts() {
    let bytes = fixture();
    let (mut doc, file) = open(&bytes).unwrap();
    let one = doc.sections()[0];
    // Header 1 is still used by the last section; header 2 and its
    // relationships are not needed any more.
    for h in [place(one, Header, Usual), place(LAST, Header, Usual)] {
        for op in doc.remove_header(h) {
            doc.apply(&op).unwrap();
        }
    }
    doc.apply(&DocOp::SetPage(PageSetup {
        first_page: false,
        ..doc.page
    }))
    .unwrap();
    let saved = file.save(&doc).unwrap();
    let names = parts(&saved);
    assert!(names.contains_key("/word/header1.xml"));
    assert!(!names.contains_key("/word/header2.xml"));
    assert!(!names.contains_key("/word/_rels/header2.xml.rels"));
    let main = part_text(&saved, "/word/document.xml");
    assert_eq!(main.matches("headerReference").count(), 1);
    assert!(!main.contains("titlePg") && !main.contains("rId32"));
    let (again, _) = open(&saved).unwrap();
    assert_eq!(again.headers().len(), 2);
    assert!(!again.page.first_page);
}

/// The fixture with text, a shape and a new header moved about.
pub(super) fn edited() -> Vec<u8> {
    let (mut doc, file) = open(&fixture()).unwrap();
    // The last section's header, with its shape and link, into the body; a
    // body paragraph into a new first-section header for first pages.
    let from = first_block(&doc, place(LAST, Header, Usual));
    let last = *doc.body().last().unwrap();
    doc.apply(&DocOp::MoveBlocks {
        first: from,
        count: 1,
        parent: Container::Body,
        after: Some(last),
    })
    .unwrap();
    let one = doc.sections()[0];
    let first = doc.body()[0];
    doc.apply(&DocOp::MoveBlocks {
        first,
        count: 1,
        parent: Container::Header(place(one, Footer, Even)),
        after: None,
    })
    .unwrap();
    file.save(&doc).unwrap()
}

#[test]
fn content_moved_between_header_and_body_keeps_its_relationships() {
    let saved = edited();
    let p = Package::open(&saved).unwrap();
    let main = part_text(&saved, "/word/document.xml");
    let at = main.find("<v:imagedata r:id=\"").unwrap() + 19;
    let id = &main[at..at + main[at..].find('"').unwrap()];
    let rels = p.relationships(Some("/word/document.xml")).unwrap();
    let image = rels.iter().find(|r| r.id == id).unwrap();
    assert!(image.rel_type.ends_with("/image"));
    let target = ed_opc::resolve_target(Some("/word/document.xml"), &image.target).unwrap();
    assert_eq!(p.part(&target), Some(PNG));
    assert!(rels.iter().any(|r| r.target == "https://example.com/h"));
    let (doc, _) = open(&saved).unwrap();
    assert_eq!(
        texts(&doc),
        [
            "end of one".to_string(),
            "two".into(),
            format!("Annual report site{OBJECT}")
        ]
    );
    let one = doc.sections()[0];
    assert_eq!(shown(&doc, place(one, Footer, Even)), ["one"]);
    assert_eq!(
        doc.children(Container::Header(place(LAST, Header, Usual))),
        None
    );
}

#[test]
fn a_broken_header_does_not_stop_the_document() {
    let mut p = Package::open(&fixture()).unwrap();
    let ct = format!("{CT}header+xml");
    let broken = format!("<w:hdr {NS}><w:p><w:r><w:t>a</w:t></w:r></w:p><w:p></w:hdr>");
    p.set_part("/word/header2.xml", &ct, broken).unwrap();
    let bytes = p.save().unwrap();
    let (mut doc, file) = open(&bytes).unwrap();
    let at = place(LAST, Header, Usual);
    assert_eq!(doc.children(Container::Header(at)), None);
    assert!(changed_parts(&bytes, &file.save(&doc).unwrap()).is_empty());
    // A new one takes its reference over.
    set(&mut doc, at, &["fresh"]);
    let saved = file.save(&doc).unwrap();
    let main = part_text(&saved, "/word/document.xml");
    assert_eq!(main.matches("<w:headerReference").count(), 3);
    let (again, _) = open(&saved).unwrap();
    assert_eq!(shown(&again, at), ["fresh"]);
}

/// Texts of the body and of every header and footer, sections by number.
fn all_texts(doc: &Doc) -> Vec<(String, Vec<String>)> {
    let of = |c| -> Vec<String> {
        let blocks = doc.children(c).unwrap_or_default().iter();
        blocks
            .filter_map(|b| doc.paragraph(*b))
            .map(|p| p.text.text.clone())
            .collect()
    };
    let mut out = vec![("body".to_string(), of(Container::Body))];
    for (i, s) in doc.sections().into_iter().enumerate() {
        for kind in [Header, Footer] {
            for pages in [Usual, First, Even] {
                let at = Container::Header(place(s, kind, pages));
                if doc.children(at).is_some() {
                    out.push((format!("{i} {kind:?} {pages:?}"), of(at)));
                }
            }
        }
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(100))]

    /// Random edits of headers and body, blocks moving between them
    /// included: the saved file reads back as the edited model, and saving
    /// that again without a change keeps its bytes.
    #[test]
    fn edited_headers_read_back(
        edits in proptest::collection::vec((0..6u8, 0..64usize, 0..64usize), 1..8),
        first_page in any::<bool>(),
        even_and_odd in any::<bool>(),
    ) {
        let (mut doc, file) = open(&fixture()).unwrap();
        for (kind, a, b) in edits {
            let mut stories = vec![Container::Body];
            for s in doc.sections() {
                for k in [Header, Footer] {
                    stories.extend([Usual, First, Even].map(|p| Container::Header(place(s, k, p))));
                }
            }
            let to = stories[b % stories.len()];
            let ids: Vec<BlockId> = stories.iter().flat_map(|c| doc.blocks_within(*c)).collect();
            let id = ids[a % ids.len()];
            let len = doc.paragraph(id).unwrap().text.len();
            let op = match kind {
                0 => DocOp::insert_text(Pos::new(id, 0), "क्ष a", CharFormat::default()),
                1 => DocOp::DeleteText { at: Pos::new(id, 0), len },
                2 => DocOp::FormatText { at: Pos::new(id, 0), len, props: vec![CharProp::Italic(Some(true))] },
                3 => DocOp::MoveBlocks { first: id, count: 1, parent: to, after: None },
                4 => DocOp::DeleteBlocks { first: id, count: 1 },
                _ => {
                    if let Container::Header(h) = to {
                        set(&mut doc, h, &["one", "दुई"]);
                    }
                    continue;
                }
            };
            // The body keeps a paragraph, and section breaks stay put.
            let breaks = doc.sections().contains(&Section::EndedBy(id));
            let only = doc.body() == [id];
            if kind >= 3 && (breaks || only) {
                continue;
            }
            let _ = doc.apply(&op);
        }
        doc.apply(&DocOp::SetPage(PageSetup { first_page, even_and_odd, ..doc.page })).unwrap();
        let saved = file.save(&doc).unwrap();
        let (again, file) = open(&saved).unwrap();
        prop_assert_eq!(all_texts(&again), all_texts(&doc));
        prop_assert_eq!(again.page, doc.page);
        prop_assert!(changed_parts(&saved, &file.save(&again).unwrap()).is_empty());
    }
}
