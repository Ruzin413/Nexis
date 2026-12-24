//! Behaviour tests. The main fixture is built here, part by part, from XML
//! written the way Word writes it; files in `tests/data` come from Word and
//! from python-docx.

use std::collections::BTreeMap;
use std::sync::Arc;

use ed_model::doc::*;
use ed_model::doc_ops::DocOp;
use ed_model::history::Document;
use ed_opc::{Package, Relationship};
use proptest::prelude::*;

use crate::{blank, open, save_new};

mod borders;
mod drawing;
mod equation;
mod fancy;
mod forms;
mod groups;
mod headers;
mod lists;
mod protect;
mod refs;
mod review;
mod sections;
mod sources;
mod sources_merge;
mod special;
mod styles;
mod tables;
mod themes;

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
const CT: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.";

fn rel(id: &str, kind: &str, target: &str) -> Relationship {
    Relationship {
        id: id.into(),
        rel_type: format!("{REL}{kind}"),
        target: target.into(),
        external: false,
    }
}

/// Paragraphs of the fixture body, in order, so tests can find them.
const P_TITLE: &str = r#"<w:p w:rsidR="00A12B34" w:rsidRDefault="00A12B34" w14:paraId="1A2B3C4D" w14:textId="77777777"><w:pPr><w:pStyle w:val="Heading1"/><w:rPr><w:lang w:val="en-GB"/></w:rPr></w:pPr><w:r w:rsidRPr="00C5D6E7"><w:rPr><w:lang w:val="en-GB"/></w:rPr><w:t>Report</w:t></w:r></w:p>"#;

const P_MIXED: &str = r#"<w:p w:rsidR="00A12B34" w:rsidRDefault="00B23C45"><w:pPr><w:spacing w:before="120" w:after="240" w:beforeAutospacing="1" w:line="360" w:lineRule="auto"/><w:ind w:left="720" w:hanging="360"/><w:jc w:val="both"/><w14:unknownProp w14:val="7"/></w:pPr><w:r><w:t xml:space="preserve">Plain </w:t></w:r><w:r w:rsidR="00D1"><w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:cs="Mangal" w:hint="cs"/><w:b/><w:bCs/><w:i w:val="0"/><w:color w:val="FF0000"/><w:sz w:val="28"/><w:szCs w:val="32"/><w:highlight w:val="yellow"/><w:u w:val="double" w:color="00FF00"/><w:lang w:val="ne-NP" w:bidi="ne-NP"/><w14:glow w14:rad="1"/></w:rPr><w:t>नमस्ते संसार</w:t></w:r><w:r><w:tab/><w:t>a&amp;b&lt;c&gt;</w:t><w:br/><w:t xml:space="preserve"> 😀 </w:t></w:r><w:proofErr w:type="spellStart"/><w:r><w:rPr><w:vertAlign w:val="superscript"/><w:color w:val="4472C4" w:themeColor="accent1" w:themeShade="BF"/></w:rPr><w:t>sup</w:t></w:r><w:proofErr w:type="spellEnd"/><w:r><w:t>  trimmed  </w:t></w:r></w:p>"#;

const P_OBJECTS: &str = r#"<w:p><w:bookmarkStart w:id="0" w:name="here"/><w:hyperlink r:id="rId20" w:history="1"><w:r><w:rPr><w:rStyle w:val="Hyperlink"/></w:rPr><w:t>site</w:t></w:r></w:hyperlink><w:r><w:t xml:space="preserve"> and </w:t></w:r><w:hyperlink w:anchor="here"><w:r><w:t>back</w:t></w:r></w:hyperlink><w:bookmarkEnd w:id="0"/><w:commentRangeStart w:id="1"/><w:r><w:t xml:space="preserve"> pic </w:t></w:r><w:commentRangeEnd w:id="1"/><w:r><w:commentReference w:id="1"/></w:r><w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="952500" cy="476250"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:docPr id="7" name="Picture 7" descr="a dot"/><wp:cNvGraphicFramePr/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="0" name="dot.png"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId9"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="952500" cy="476250"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r><w:r><w:t>end</w:t></w:r><w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:footnoteReference w:id="1"/></w:r></w:p>"#;

const P_FIELDS: &str = r#"<w:p><w:r><w:t xml:space="preserve">Page </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>3</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:t xml:space="preserve"> of </w:t></w:r><w:fldSimple w:instr=" NUMPAGES "><w:r><w:t>9</w:t></w:r></w:fldSimple><w:ins w:id="5" w:author="A" w:date="2024-01-01T00:00:00Z"><w:r><w:t xml:space="preserve"> new</w:t></w:r></w:ins><w:del w:id="6" w:author="A" w:date="2024-01-01T00:00:00Z"><w:r><w:delText xml:space="preserve"> old</w:delText></w:r></w:del><w:sdt><w:sdtPr><w:alias w:val="Name"/></w:sdtPr><w:sdtContent><w:r><w:t xml:space="preserve"> Sita</w:t></w:r></w:sdtContent></w:sdt><m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:r><m:t>x=1</m:t></m:r></m:oMath></w:p>"#;

const P_LIST1: &str = r#"<w:p><w:pPr><w:pStyle w:val="ListParagraph"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>first</w:t></w:r></w:p>"#;
const P_LIST2: &str = r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>nested</w:t></w:r></w:p>"#;
const P_LIST3: &str = r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>second</w:t></w:r></w:p>"#;

const TABLE: &str = r#"<w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/><w:tblW w:w="0" w:type="auto"/><w:tblLook w:val="04A0"/></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid><w:tr w:rsidR="00AA"><w:trPr><w:trHeight w:val="400"/></w:trPr><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/><w:shd w:val="clear" w:color="auto" w:fill="FFFF00"/></w:tcPr><w:p><w:r><w:t>A1</w:t></w:r></w:p></w:tc><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>B1 क</w:t></w:r></w:p><w:bookmarkStart w:id="9" w:name="cell"/><w:bookmarkEnd w:id="9"/></w:tc></w:tr><w:tr><w:tc><w:tcPr><w:tcW w:w="6000" w:type="dxa"/><w:gridSpan w:val="2"/></w:tcPr><w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>inner</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/></w:tc></w:tr></w:tbl>"#;

const P_SECTION: &str = r#"<w:p><w:pPr><w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr></w:pPr><w:r><w:t>end of section one</w:t></w:r></w:p>"#;

const SDT_BLOCK: &str = r#"<w:sdt><w:sdtPr><w:id w:val="42"/><w:lock w:val="sdtContentLocked"/></w:sdtPr><w:sdtContent><w:p><w:r><w:t>controlled</w:t></w:r></w:p></w:sdtContent></w:sdt>"#;

const P_LAST: &str = r#"<w:p><w:r><w:t>last</w:t></w:r></w:p>"#;

const SECT: &str = r#"<w:sectPr w:rsidR="00A12B34"><w:headerReference w:type="default" r:id="rId30"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1800" w:bottom="1440" w:left="1800" w:header="708" w:footer="708" w:gutter="0"/><w:cols w:space="708"/><w:docGrid w:linePitch="360"/></w:sectPr>"#;

fn document() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" mc:Ignorable="w14"><w:body>{P_TITLE}
{P_MIXED}{P_OBJECTS}{P_FIELDS}<w:bookmarkStart w:id="3" w:name="lists"/>{P_LIST1}{P_LIST2}{P_LIST3}<w:bookmarkEnd w:id="3"/>{TABLE}{P_SECTION}{SDT_BLOCK}{P_LAST}{SECT}</w:body></w:document>"#
    )
}

const STYLES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:asciiTheme="minorHAnsi" w:eastAsiaTheme="minorHAnsi" w:hAnsiTheme="minorHAnsi" w:cstheme="minorBidi"/><w:sz w:val="22"/><w:szCs w:val="22"/><w:lang w:val="en-US" w:eastAsia="en-US" w:bidi="ar-SA"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:latentStyles w:defLockedState="0" w:count="376"/><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:link w:val="Heading1Char"/><w:uiPriority w:val="9"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="240" w:after="0"/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:rFonts w:asciiTheme="majorHAnsi" w:hAnsiTheme="majorHAnsi"/><w:color w:val="2F5496" w:themeColor="accent1" w:themeShade="BF"/><w:sz w:val="32"/><w:szCs w:val="32"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="ListParagraph"><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:pPr><w:ind w:left="720"/><w:contextualSpacing/></w:pPr></w:style><w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"><w:name w:val="Default Paragraph Font"/><w:uiPriority w:val="1"/><w:semiHidden/></w:style><w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:basedOn w:val="DefaultParagraphFont"/><w:rPr><w:color w:val="0563C1" w:themeColor="hyperlink"/><w:u w:val="single"/></w:rPr></w:style></w:styles>"#;

const NUMBERING: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml"><w:abstractNum w:abstractNumId="0" w15:restartNumberingAfterBreak="0" xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml"><w:nsid w:val="12345678"/><w:multiLevelType w:val="hybridMultilevel"/><w:tmpl w:val="0409000F"/><w:lvl w:ilvl="0" w:tplc="0409000F"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl><w:lvl w:ilvl="1" w:tplc="04090019"><w:start w:val="1"/><mc:AlternateContent><mc:Choice Requires="w14"><w:numFmt w:val="custom" w:format="१, २, ३, ..."/></mc:Choice><mc:Fallback><w:numFmt w:val="decimal"/></mc:Fallback></mc:AlternateContent><w:lvlText w:val="%1.%2"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="1440" w:hanging="360"/></w:pPr></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#;

/// The theme Word wrote into `tests/data/word.docx`: Office colours, Calibri
/// Light and Calibri, Mangal for Devanagari. Word refuses a theme without a
/// format scheme, so the fixture borrows a real one.
fn theme() -> Vec<u8> {
    let p = Package::open(&data_file("word.docx")).unwrap();
    p.part("/word/theme/theme1.xml").unwrap().to_vec()
}

const COMMENTS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:comments xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:comment w:id="1" w:author="A" w:initials="A"><w:p><w:r><w:t>check this</w:t></w:r></w:p></w:comment></w:comments>"#;

const FOOTNOTES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:footnote w:id="1"><w:p><w:r><w:t>a note</w:t></w:r></w:p></w:footnote></w:footnotes>"#;

const HEADER: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>header</w:t></w:r></w:p></w:hdr>"#;

/// A one-pixel PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

/// A document with a bit of everything, the way Word writes it.
fn fixture() -> Vec<u8> {
    let mut p = Package::new();
    let parts: Vec<(&str, String, Vec<u8>)> = vec![
        (
            "/word/document.xml",
            format!("{CT}document.main+xml"),
            document().into_bytes(),
        ),
        ("/word/styles.xml", format!("{CT}styles+xml"), STYLES.into()),
        (
            "/word/numbering.xml",
            format!("{CT}numbering+xml"),
            NUMBERING.into(),
        ),
        (
            "/word/theme/theme1.xml",
            "application/vnd.openxmlformats-officedocument.theme+xml".into(),
            theme(),
        ),
        (
            "/word/comments.xml",
            format!("{CT}comments+xml"),
            COMMENTS.into(),
        ),
        (
            "/word/footnotes.xml",
            format!("{CT}footnotes+xml"),
            FOOTNOTES.into(),
        ),
        (
            "/word/header1.xml",
            format!("{CT}header+xml"),
            HEADER.into(),
        ),
        ("/word/media/image1.png", "image/png".into(), PNG.to_vec()),
    ];
    for (name, ct, bytes) in parts {
        p.set_part(name, &ct, bytes).unwrap();
    }
    p.add_relationship(None, rel("rId1", "officeDocument", "word/document.xml"))
        .unwrap();
    let main = Some("/word/document.xml");
    for r in [
        rel("rId1", "styles", "styles.xml"),
        rel("rId2", "numbering", "numbering.xml"),
        rel("rId3", "theme", "theme/theme1.xml"),
        rel("rId4", "comments", "comments.xml"),
        rel("rId5", "footnotes", "footnotes.xml"),
        rel("rId9", "image", "media/image1.png"),
        rel("rId30", "header", "header1.xml"),
        Relationship {
            external: true,
            ..rel("rId20", "hyperlink", "https://example.com/a?b=1&c=2")
        },
    ] {
        p.add_relationship(main, r).unwrap();
    }
    p.save().unwrap()
}

fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let p = Package::open(bytes).unwrap();
    p.part_names()
        .into_iter()
        .map(|n| (n.to_string(), p.part(n).unwrap().to_vec()))
        .collect()
}

/// Names of the parts that differ, were added or were removed.
fn changed_parts(before: &[u8], after: &[u8]) -> Vec<String> {
    let a = parts(before);
    let b = parts(after);
    let mut out: Vec<String> = a
        .keys()
        .chain(b.keys())
        .filter(|k| a.get(*k) != b.get(*k))
        .cloned()
        .collect();
    out.sort();
    out.dedup();
    out
}

fn part_text(bytes: &[u8], name: &str) -> String {
    let p = Package::open(bytes).unwrap();
    String::from_utf8(p.part(name).unwrap().to_vec()).unwrap()
}

fn paragraphs(doc: &Doc) -> Vec<BlockId> {
    doc.blocks_in_order()
        .into_iter()
        .filter(|b| doc.paragraph(*b).is_some())
        .collect()
}

fn texts(doc: &Doc) -> Vec<String> {
    paragraphs(doc)
        .into_iter()
        .map(|b| doc.paragraph(b).unwrap().text.text.clone())
        .collect()
}

fn find(doc: &Doc, start: &str) -> BlockId {
    paragraphs(doc)
        .into_iter()
        .find(|b| {
            let text = &doc.paragraph(*b).unwrap().text.text;
            text.starts_with(start) || text.trim_start_matches(OBJECT).starts_with(start)
        })
        .unwrap_or_else(|| panic!("no paragraph starting with {start:?}"))
}

fn kinds(p: &Paragraph) -> Vec<String> {
    p.text
        .objects
        .iter()
        .map(|o| match o {
            Inline::Image(_) => "image".to_string(),
            Inline::Shape(_) => "shape".to_string(),
            Inline::Control(_) => "control".to_string(),
            Inline::Watermark(_) => "watermark".to_string(),
            Inline::Opaque(o) => o.kind.clone(),
        })
        .collect()
}

#[test]
fn reads_text_formatting_and_objects() {
    let (doc, _) = open(&fixture()).unwrap();
    let o = OBJECT;
    assert_eq!(
        texts(&doc),
        [
            "Report".to_string(),
            "Plain नमस्ते संसार\ta&b<c>\n 😀 suptrimmed".into(),
            format!("{o}site and back{o}{o} pic {o}{o}{o}end{o}"),
            format!("Page {o} of {o} new old{o}{o}"),
            // The bookmark that starts in front of it.
            format!("{o}first"),
            "nested".into(),
            "second".into(),
            "A1".into(),
            "B1 क".into(),
            "inner".into(),
            String::new(),
            "end of section one".into(),
            // The content control around a paragraph.
            o.to_string(),
            "last".into(),
        ]
    );
    let objects = doc.paragraph(find(&doc, &format!("{o}site"))).unwrap();
    assert_eq!(
        kinds(objects),
        [
            "bookmark",
            "bookmark",
            "comment start",
            "comment end",
            "comment",
            "image",
            "footnote"
        ]
    );
    let Some(Inline::Image(img)) = objects.text.objects.get(5) else {
        panic!()
    };
    assert_eq!((img.width, img.height), (952_500, 476_250));
    assert_eq!(img.description, "a dot");
    assert_eq!(&doc.media[&img.media].bytes[..], PNG);
    let Some(Inline::Opaque(note)) = objects.text.objects.get(6) else {
        panic!()
    };
    assert_eq!(note.text, "1");
    let site = objects.text.format_at(3).unwrap();
    assert_eq!(
        site.link.as_ref().unwrap().url.as_deref(),
        Some("https://example.com/a?b=1&c=2")
    );
    let back = objects.text.text.find("back").unwrap();
    assert_eq!(
        objects
            .text
            .format_at(back)
            .unwrap()
            .link
            .as_ref()
            .unwrap()
            .anchor
            .as_deref(),
        Some("here")
    );

    let fields = doc.paragraph(find(&doc, "Page")).unwrap();
    assert_eq!(
        kinds(fields),
        ["page number", "page count", "control", "equation"]
    );
    let shown: Vec<&str> = fields
        .text
        .objects
        .iter()
        .map(|o| match o {
            Inline::Opaque(o) => o.text.as_str(),
            Inline::Control(c) => c.text.as_str(),
            _ => "",
        })
        .collect();
    assert_eq!(shown, ["3", "9", " Sita", "x=1"]);

    // Formatting: direct, theme, complex script.
    let mixed = find(&doc, "Plain");
    let at = |s: &str| {
        let t = &doc.paragraph(mixed).unwrap().text.text;
        Pos::new(mixed, t.find(s).unwrap())
    };
    let n = doc.char_format(at("नमस्ते")).unwrap();
    assert!(n.bold && n.bold_cs && !n.italic);
    assert_eq!((n.size, n.size_cs), (28, 32));
    assert_eq!((n.font.as_str(), n.font_cs.as_str()), ("Arial", "Mangal"));
    assert_eq!(n.color, Some(0xFF0000));
    assert_eq!(n.highlight, Some(0xFFFF00));
    assert_eq!(n.underline, Underline::Double);
    let plain = doc.char_format(at("Plain")).unwrap();
    assert_eq!(plain.font, "Calibri", "minor theme font");
    assert_eq!(plain.size, 22);
    let sup = doc.char_format(at("sup")).unwrap();
    assert_eq!(sup.vertical, VerticalAlign::Superscript);
    assert_eq!(sup.color, Some(0x2F5496), "accent 1, darker 25%");
    let p = doc.para_format(mixed).unwrap();
    assert_eq!(p.space_before, Some(120));
    assert_eq!(p.line_spacing, Some(LineSpacing::Auto(360)));
    assert_eq!((p.indent_left, p.indent_first), (Some(720), Some(-360)));
    assert_eq!(p.align, Some(Align::Justify));

    // Styles with inheritance.
    let title = find(&doc, "Report");
    let t = doc.char_format(Pos::new(title, 0)).unwrap();
    assert_eq!(t.font, "Calibri Light");
    assert_eq!(t.size, 32);
    let tp = doc.para_format(title).unwrap();
    assert_eq!((tp.space_before, tp.space_after), (Some(240), Some(0)));

    // Lists, with a Devanagari level.
    let labels = doc.list_labels();
    assert_eq!(labels[&find(&doc, "first")], "1.");
    assert_eq!(labels[&find(&doc, "nested")], "1.१");
    assert_eq!(labels[&find(&doc, "second")], "2.");
    assert_eq!(
        doc.para_format(find(&doc, "first")).unwrap().indent_left,
        Some(720)
    );

    // Tables: a merged row holding a nested table.
    let table = doc.body()[7];
    let t = doc.table(table).unwrap();
    assert_eq!(t.grid, vec![3000, 3000]);
    assert_eq!(t.rows[1].cells[0].span, 2);
    let nested = t.rows[1].cells[0].blocks[0];
    assert_eq!(doc.table(nested).unwrap().rows.len(), 1);

    // The locked control around a paragraph is a field in one.
    let sdt = doc.control_at(Pos::new(doc.body()[9], 0)).unwrap();
    assert_eq!(sdt.text, "controlled");
    assert!(sdt.locked && sdt.fixed);

    assert_eq!(doc.page.width, 11906);
    assert_eq!((doc.page.left, doc.page.right), (1800, 1800));
}

#[test]
fn saving_without_changes_keeps_every_part() {
    let original = fixture();
    let (doc, file) = open(&original).unwrap();
    assert!(changed_parts(&original, &file.save(&doc).unwrap()).is_empty());
}

#[test]
fn an_edited_paragraph_keeps_what_the_model_does_not_know() {
    let original = fixture();
    let (mut doc, file) = open(&original).unwrap();
    let mixed = find(&doc, "Plain");
    let objects = find(&doc, &format!("{OBJECT}site"));
    // Type into two paragraphs; bold a word; change paragraph spacing.
    let f = doc
        .paragraph(mixed)
        .unwrap()
        .text
        .format_at(0)
        .unwrap()
        .clone();
    doc.apply(&DocOp::insert_text(Pos::new(mixed, 0), "Very ", f))
        .unwrap();
    let end = doc.paragraph(objects).unwrap().text.len();
    let f = doc
        .paragraph(objects)
        .unwrap()
        .text
        .format_at(end)
        .unwrap()
        .clone();
    doc.apply(&DocOp::insert_text(Pos::new(objects, end), " more", f))
        .unwrap();
    let t = &doc.paragraph(mixed).unwrap().text.text;
    let at = t.find("संसार").unwrap();
    doc.apply(&DocOp::FormatText {
        at: Pos::new(mixed, at),
        len: "संसार".len(),
        props: vec![CharProp::Italic(Some(true)), CharProp::ItalicCs(Some(true))],
    })
    .unwrap();
    doc.apply(&DocOp::FormatParagraph {
        block: mixed,
        props: vec![ParaProp::SpaceBefore(Some(0))],
    })
    .unwrap();
    let saved = file.save(&doc).unwrap();
    assert_eq!(changed_parts(&original, &saved), ["/word/document.xml"]);
    let xml = part_text(&saved, "/word/document.xml");
    for unchanged in [
        P_TITLE, P_FIELDS, P_LIST1, P_LIST2, P_LIST3, TABLE, P_SECTION, SDT_BLOCK, P_LAST, SECT,
    ] {
        assert!(xml.contains(unchanged), "not copied verbatim: {unchanged}");
    }
    assert!(xml.contains(r#"<w:bookmarkStart w:id="3" w:name="lists"/>"#));
    // The edited paragraph keeps its tag, unknown properties and runs.
    assert!(xml.contains(r#"<w:p w:rsidR="00A12B34" w:rsidRDefault="00B23C45">"#));
    assert!(
        xml.contains(r#"<w:spacing w:before="0" w:after="240" w:line="360" w:lineRule="auto"/>"#),
        "{xml}"
    );
    assert!(xml.contains("<w14:unknownProp w14:val=\"7\"/>"));
    assert!(xml.contains(r#"<w:r w:rsidR="00D1"><w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:cs="Mangal" w:hint="cs"/><w:b/><w:bCs/><w:i/><w:iCs/><w:color w:val="FF0000"/>"#), "{xml}");
    assert!(xml.contains(
        r#"<w:lang w:val="ne-NP" w:bidi="ne-NP"/><w14:glow w14:rad="1"/></w:rPr><w:t>संसार</w:t>"#
    ));
    assert!(xml.contains(r#"<w:t xml:space="preserve">Very Plain </w:t>"#));
    assert!(xml.contains(
        "<w:tab/><w:t>a&amp;b&lt;c&gt;</w:t><w:br/><w:t xml:space=\"preserve\"> 😀 </w:t>"
    ));
    // Objects come back from their markup.
    for kept in [
        r#"<w:bookmarkStart w:id="0" w:name="here"/>"#,
        r#"<w:commentRangeStart w:id="1"/>"#,
        r#"<w:r><w:commentReference w:id="1"/></w:r>"#,
        r#"<a:blip r:embed="rId9"/>"#,
        r#"<w:footnoteReference w:id="1"/>"#,
    ] {
        assert!(xml.contains(kept), "{kept} lost");
    }
    assert!(xml.contains(r#"<w:hyperlink r:id="rId20" w:history="1"><w:r><w:rPr><w:rStyle w:val="Hyperlink"/></w:rPr><w:t>site</w:t></w:r></w:hyperlink>"#), "{xml}");
    let (again, _) = open(&saved).unwrap();
    assert_eq!(texts(&again), texts(&doc));
    let at = again
        .paragraph(find(&again, "Very"))
        .unwrap()
        .text
        .text
        .find("संसार")
        .unwrap();
    let f = again
        .char_format(Pos::new(find(&again, "Very"), at))
        .unwrap();
    assert!(f.italic && f.italic_cs && f.bold);
    assert_eq!(
        again
            .para_format(find(&again, "Very"))
            .unwrap()
            .space_before,
        Some(0)
    );
}

#[test]
fn markup_before_a_deleted_block_survives() {
    let original = fixture();
    let (mut doc, file) = open(&original).unwrap();
    let first = find(&doc, "first");
    doc.apply(&DocOp::DeleteBlocks { first, count: 1 }).unwrap();
    // The whole table goes too; its cell's bookmark goes with it.
    let table = doc.body()[6];
    assert!(doc.table(table).is_some());
    doc.apply(&DocOp::DeleteBlocks {
        first: table,
        count: 1,
    })
    .unwrap();
    let saved = file.save(&doc).unwrap();
    let xml = part_text(&saved, "/word/document.xml");
    assert!(xml.contains(r#"<w:bookmarkStart w:id="3" w:name="lists"/>"#));
    assert!(xml.contains(r#"<w:bookmarkEnd w:id="3"/>"#));
    assert!(!xml.contains(r#"w:name="cell""#));
    assert!(!xml.contains(">first<"));
    let (again, _) = open(&saved).unwrap();
    // The bookmark is now at the start of the paragraph that follows.
    let shown = |d: &Doc| {
        texts(d)
            .iter()
            .map(|t| t.replace(OBJECT, ""))
            .collect::<Vec<_>>()
    };
    assert_eq!(shown(&again), shown(&doc));
    let lists = again.bookmark("lists").unwrap();
    assert_eq!(lists.start.block, find(&again, "nested"));
}

#[test]
fn moved_blocks_and_split_paragraphs() {
    let original = fixture();
    let (mut doc, file) = open(&original).unwrap();
    let last = find(&doc, "last");
    doc.apply(&DocOp::MoveBlocks {
        first: last,
        count: 1,
        parent: Container::Body,
        after: None,
    })
    .unwrap();
    let title = find(&doc, "Report");
    let new_id = doc.new_block_id();
    doc.apply(&DocOp::Split {
        at: Pos::new(title, 3),
        new_id,
        format: None,
    })
    .unwrap();
    let saved = file.save(&doc).unwrap();
    let xml = part_text(&saved, "/word/document.xml");
    let body = xml.find("<w:body>").unwrap();
    assert!(xml[body..].starts_with(&format!("<w:body>{P_LAST}")));
    // The first half keeps the paragraph's identity, the second does not.
    assert_eq!(xml.matches("w14:paraId=\"1A2B3C4D\"").count(), 1);
    assert_eq!(xml.matches("<w:pStyle w:val=\"Heading1\"/>").count(), 2);
    let (again, _) = open(&saved).unwrap();
    assert_eq!(texts(&again)[..3], ["last", "Rep", "ort"]);
}

#[test]
fn table_edits_keep_cell_properties() {
    let original = fixture();
    let (mut doc, file) = open(&original).unwrap();
    let table = doc.body()[7];
    let a1 = doc.table(table).unwrap().rows[0].cells[0].blocks[0];
    let f = doc
        .paragraph(a1)
        .unwrap()
        .text
        .format_at(2)
        .unwrap()
        .clone();
    doc.apply(&DocOp::insert_text(Pos::new(a1, 2), "!", f))
        .unwrap();
    let cell = Cell::new(doc.new_cell_id());
    let mut cell2 = Cell::new(doc.new_cell_id());
    let p = doc.new_block_id();
    cell2.blocks.push(p);
    doc.apply(&DocOp::InsertRow {
        table,
        index: 2,
        row: ed_model::doc_ops::RowContent {
            row: Row {
                cells: vec![cell, cell2],
                origin: None,
            },
            blocks: vec![(
                p,
                Block::Paragraph(Paragraph::new("C2 नयाँ", ParaFormat::default())),
            )],
        },
    })
    .unwrap();
    let saved = file.save(&doc).unwrap();
    let xml = part_text(&saved, "/word/document.xml");
    assert!(xml.contains(r#"<w:tr w:rsidR="00AA"><w:trPr><w:trHeight w:val="400"/></w:trPr><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/><w:shd w:val="clear" w:color="auto" w:fill="FFFF00"/></w:tcPr><w:p><w:r><w:t>A1!</w:t></w:r></w:p></w:tc>"#), "{xml}");
    // The untouched merged row, with its nested table, is unchanged.
    assert!(
        xml.contains(
            r#"<w:bookmarkStart w:id="9" w:name="cell"/><w:bookmarkEnd w:id="9"/></w:tc>"#
        )
    );
    assert!(xml.contains(
        r#"<w:tc><w:tcPr><w:tcW w:w="6000" w:type="dxa"/><w:gridSpan w:val="2"/></w:tcPr><w:tbl>"#
    ));
    assert!(
        xml.contains(r#"<w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr><w:p/></w:tc>"#)
    );
    let (again, _) = open(&saved).unwrap();
    let t = again.table(again.body()[7]).unwrap();
    assert_eq!(t.rows.len(), 3);
    let c2 = t.rows[2].cells[1].blocks[0];
    assert_eq!(again.paragraph(c2).unwrap().text.text, "C2 नयाँ");
}

#[test]
fn style_numbering_and_page_edits_patch_only_their_parts() {
    let original = fixture();
    let (mut doc, file) = open(&original).unwrap();
    let mut h = doc.styles["Heading1"].clone();
    h.chars.color = Some(Color::Rgb(0x00B050));
    h.chars.italic = Some(true);
    doc.apply(&DocOp::SetStyle {
        id: "Heading1".into(),
        style: Some(h),
    })
    .unwrap();
    let saved = file.save(&doc).unwrap();
    assert_eq!(changed_parts(&original, &saved), ["/word/styles.xml"]);
    let styles = part_text(&saved, "/word/styles.xml");
    assert!(styles.contains(
        r#"<w:link w:val="Heading1Char"/><w:uiPriority w:val="9"/><w:qFormat/><w:pPr><w:keepNext/>"#
    ));
    assert!(styles.contains(r#"<w:rFonts w:asciiTheme="majorHAnsi" w:hAnsiTheme="majorHAnsi"/><w:i/><w:color w:val="00B050"/><w:sz w:val="32"/>"#), "{styles}");
    assert!(styles.contains(r#"<w:latentStyles w:defLockedState="0" w:count="376"/>"#));

    let mut level = doc.numbering.abstracts[&0].levels[0].clone();
    level.format = NumFormat::UpperRoman;
    level.start = 4;
    let mut a = doc.numbering.abstracts[&0].clone();
    a.levels[0] = level;
    doc.apply(&DocOp::SetAbstractNum {
        id: 0,
        def: Some(a),
    })
    .unwrap();
    let mut page = doc.page;
    page.landscape = true;
    std::mem::swap(&mut page.width, &mut page.height);
    doc.apply(&DocOp::SetPage(page)).unwrap();
    let saved = file.save(&doc).unwrap();
    assert_eq!(
        changed_parts(&original, &saved),
        [
            "/word/document.xml",
            "/word/numbering.xml",
            "/word/styles.xml"
        ]
    );
    let numbering = part_text(&saved, "/word/numbering.xml");
    assert!(numbering.contains(r#"<w:lvl w:ilvl="0" w:tplc="0409000F"><w:start w:val="4"/><w:numFmt w:val="upperRoman"/><w:lvlText w:val="%1."/>"#), "{numbering}");
    assert!(numbering.contains(r#"<w:nsid w:val="12345678"/>"#));
    // The Devanagari level is untouched.
    assert!(numbering.contains(r#"w:format="१, २, ३, ...""#));
    let xml = part_text(&saved, "/word/document.xml");
    assert!(xml.contains(r#"<w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/>"#));
    assert!(xml.contains(r#"<w:headerReference w:type="default" r:id="rId30"/>"#));
    let (again, _) = open(&saved).unwrap();
    assert_eq!(
        again.list_label(find(&again, "first")).as_deref(),
        Some("IV.")
    );
    assert_eq!(
        again.list_label(find(&again, "nested")).as_deref(),
        Some("IV.१")
    );
    assert!(again.page.landscape);
    assert!(
        again
            .char_format(Pos::new(find(&again, "Report"), 0))
            .unwrap()
            .italic
    );
}

fn image_media() -> Media {
    Media {
        content_type: "image/png".into(),
        bytes: Arc::from(PNG),
    }
}

/// A new document with a bit of everything the model can express.
fn new_document() -> Doc {
    let mut doc = blank();
    let first = doc.body()[0];
    let ops = vec![
        DocOp::insert_text(Pos::new(first, 0), "शीर्षक Title 😀", CharFormat::default()),
        DocOp::FormatParagraph {
            block: first,
            props: vec![ParaProp::Style(Some("Title".into()))],
        },
        DocOp::SetMedia {
            key: "dot".into(),
            media: Some(image_media()),
        },
    ];
    for op in &ops {
        doc.apply(op).unwrap();
    }
    let mut after = first;
    let mut add = |doc: &mut Doc, p: Paragraph| {
        let id = doc.new_block_id();
        doc.apply(&DocOp::insert_paragraph(
            Container::Body,
            Some(after),
            id,
            p,
        ))
        .unwrap();
        after = id;
        id
    };
    let style = |s: &str| ParaFormat {
        style: Some(s.into()),
        ..ParaFormat::default()
    };
    add(&mut doc, Paragraph::new("Heading नेपाली", style("Heading1")));
    let mut body = Paragraph::new("  two spaces\tand tab\nline ", ParaFormat::default());
    body.text.push_str(
        "bold red",
        CharFormat {
            bold: Some(true),
            bold_cs: Some(true),
            color: Some(Color::Rgb(0xC00000)),
            ..CharFormat::default()
        },
    );
    body.text.push_str(
        " link",
        CharFormat {
            style: Some("Hyperlink".into()),
            link: Some(Link {
                url: Some("https://example.org/?q=a&b".into()),
                ..Link::default()
            }),
            ..CharFormat::default()
        },
    );
    body.text.push_object(
        Inline::Image(Image {
            media: "dot".into(),
            width: 914_400,
            height: 914_400,
            description: "a dot".into(),
            ..Image::default()
        }),
        CharFormat::default(),
    );
    body.text.push_str(
        " x²",
        CharFormat {
            vertical: Some(VerticalAlign::Superscript),
            highlight: Some(Highlight::Yellow),
            font: Some(FontRef::Name("Liberation Serif".into())),
            size: Some(30),
            ..CharFormat::default()
        },
    );
    body.format.align = Some(Align::Center);
    body.format.space_before = Some(100);
    add(&mut doc, body);
    add(&mut doc, Paragraph::new("bullet एक", style("ListBullet")));
    add(&mut doc, Paragraph::new("number one", style("ListNumber")));
    add(&mut doc, Paragraph::new("number two", style("ListNumber")));
    let mut page_break = Paragraph::new("before", ParaFormat::default());
    page_break
        .text
        .push_str("\u{C}after", CharFormat::default());
    let last = add(&mut doc, page_break);
    // A 2x2 table.
    let mut table = Table {
        grid: vec![2500, 2500],
        ..Table::default()
    };
    let mut blocks = Vec::new();
    for r in 0..2 {
        let mut row = Row::default();
        for c in 0..2 {
            let mut cell = Cell::new(doc.new_cell_id());
            let id = doc.new_block_id();
            cell.blocks.push(id);
            blocks.push((
                id,
                Block::Paragraph(Paragraph::new(
                    &format!("r{r}c{c} क्ष"),
                    ParaFormat::default(),
                )),
            ));
            row.cells.push(cell);
        }
        table.rows.push(row);
    }
    let t = doc.new_block_id();
    blocks.insert(0, (t, Block::Table(table)));
    doc.apply(&DocOp::InsertBlocks {
        parent: Container::Body,
        after: Some(last),
        blocks: Fragment {
            top: vec![t],
            blocks,
        },
    })
    .unwrap();
    doc
}

#[test]
fn a_new_document_reads_back() {
    let doc = new_document();
    let bytes = save_new(&doc).unwrap();
    let (again, file) = open(&bytes).unwrap();
    assert_eq!(texts(&again), texts(&doc));
    let names = parts(&bytes);
    for p in [
        "/word/document.xml",
        "/word/styles.xml",
        "/word/numbering.xml",
        "/word/settings.xml",
        "/word/fontTable.xml",
        "/word/media/image1.png",
    ] {
        assert!(names.contains_key(p), "{p} missing");
    }
    for id in [
        "Normal",
        "Title",
        "Heading1",
        "Heading2",
        "Heading3",
        "ListBullet",
        "ListNumber",
    ] {
        assert!(again.styles.contains_key(id), "{id}");
    }
    let fonts = part_text(&bytes, "/word/fontTable.xml");
    assert!(
        fonts.contains(r#"<w:font w:name="Calibri"><w:panose1 w:val="020F0502020204030204"/>"#)
    );
    let body = find(&again, "  two");
    let at = |s: &str| {
        let t = &again.paragraph(body).unwrap().text.text;
        Pos::new(body, t.find(s).unwrap())
    };
    let bold = again.char_format(at("bold")).unwrap();
    assert!(bold.bold && bold.bold_cs);
    assert_eq!(bold.color, Some(0xC00000));
    assert_eq!(bold.font, "Calibri");
    assert_eq!(bold.font_cs, "Nirmala UI");
    let link = again.char_format(at("link")).unwrap();
    assert_eq!(
        link.link.unwrap().url.as_deref(),
        Some("https://example.org/?q=a&b")
    );
    assert_eq!(link.underline, Underline::Single);
    let sup = again.char_format(at("x²")).unwrap();
    assert_eq!(sup.vertical, VerticalAlign::Superscript);
    assert_eq!(sup.font, "Liberation Serif");
    assert_eq!(sup.size, 30);
    let p = again.paragraph(body).unwrap();
    assert!(matches!(&p.text.objects[0], Inline::Image(i) if i.width == 914_400));
    assert_eq!(again.para_format(body).unwrap().align, Some(Align::Center));
    let labels = again.list_labels();
    assert_eq!(labels[&find(&again, "bullet")], "\u{2022}");
    assert_eq!(labels[&find(&again, "number one")], "1.");
    assert_eq!(labels[&find(&again, "number two")], "2.");
    let title = again
        .char_format(Pos::new(find(&again, "शीर्षक"), 0))
        .unwrap();
    assert_eq!(title.size, 56);
    // Saving the read-back file again without changes changes nothing.
    assert!(changed_parts(&bytes, &file.save(&again).unwrap()).is_empty());
}

/// Expanded by 2 points, condensed by half a point, as Word writes it.
#[test]
fn the_space_between_letters_is_kept() {
    let mut doc = blank();
    let id = doc.body()[0];
    let spaced = |spacing| CharFormat {
        spacing,
        ..CharFormat::default()
    };
    let words = [("wide", Some(200)), ("नेपाली", Some(-50)), ("plain", None)];
    for (word, spacing) in words.iter().rev() {
        let op = DocOp::insert_text(Pos::new(id, 0), word, spaced(*spacing));
        doc.apply(&op).unwrap();
    }
    let bytes = save_new(&doc).unwrap();
    let xml = part_text(&bytes, "/word/document.xml");
    for value in ["40", "-10"] {
        let run = format!(r#"<w:spacing w:val="{value}"/>"#);
        assert!(xml.contains(&run), "{run} in {xml}");
    }
    let (again, _) = open(&bytes).unwrap();
    let id = again.body()[0];
    let at = |byte| again.char_format(Pos::new(id, byte)).unwrap().spacing;
    let nepali = "wide".len();
    let plain = nepali + "नेपाली".len();
    assert_eq!((at(0), at(nepali), at(plain)), (200, -50, 0));
}

#[test]
fn text_survives_whitespace_and_scripts() {
    let mut doc = blank();
    let first = doc.body()[0];
    let samples = [
        " leading and trailing ",
        "a  b",
        "<&>\"'",
        "क्ष त्र ज्ञ श्र र्म",
        "👩‍👩‍👧 ✓",
        "日本語 العربية",
        "\u{2011}\u{AD}",
    ];
    for (i, s) in samples.iter().enumerate() {
        let id = if i == 0 {
            first
        } else {
            let id = doc.new_block_id();
            let prev = doc.body()[i - 1];
            doc.apply(&DocOp::insert_paragraph(
                Container::Body,
                Some(prev),
                id,
                Paragraph::default(),
            ))
            .unwrap();
            id
        };
        doc.apply(&DocOp::insert_text(
            Pos::new(id, 0),
            s,
            CharFormat::default(),
        ))
        .unwrap();
    }
    let (again, _) = open(&save_new(&doc).unwrap()).unwrap();
    assert_eq!(texts(&again), samples);
}

#[test]
fn w_t_without_preserve_drops_surrounding_space() {
    let xml = document().replace(
        "<w:t>last</w:t>",
        "<w:t>  last\n line </w:t><w:t xml:space=\"preserve\"> kept </w:t>",
    );
    let mut p = Package::open(&fixture()).unwrap();
    p.set_part("/word/document.xml", &format!("{CT}document.main+xml"), xml)
        .unwrap();
    let (doc, _) = open(&p.save().unwrap()).unwrap();
    assert_eq!(texts(&doc).last().unwrap(), "last  line kept ");
}

#[test]
fn ten_thousand_paragraphs() {
    let mut doc = blank();
    let mut after = doc.body()[0];
    for i in 0..10_000 {
        let id = doc.new_block_id();
        let mut p = Paragraph::new(
            &format!("Paragraph {i} with some text and "),
            ParaFormat::default(),
        );
        p.text.push_str(
            "नेपाली",
            CharFormat {
                bold: Some(true),
                ..CharFormat::default()
            },
        );
        doc.apply(&DocOp::insert_paragraph(
            Container::Body,
            Some(after),
            id,
            p,
        ))
        .unwrap();
        after = id;
    }
    let bytes = save_new(&doc).unwrap();
    let start = std::time::Instant::now();
    let (mut read, file) = open(&bytes).unwrap();
    let elapsed = start.elapsed();
    println!("read 10,000 paragraphs in {elapsed:?}");
    assert_eq!(read.body().len(), 10_001);
    let id = read.body()[5_000];
    read.apply(&DocOp::insert_text(
        Pos::new(id, 0),
        "x",
        CharFormat::default(),
    ))
    .unwrap();
    let start = std::time::Instant::now();
    let saved = file.save(&read).unwrap();
    println!(
        "saved one edit among 10,000 paragraphs in {:?}",
        start.elapsed()
    );
    let (again, _) = open(&saved).unwrap();
    assert_eq!(
        again.paragraph(again.body()[5_000]).unwrap().text.text,
        "xParagraph 4999 with some text and नेपाली"
    );
}

fn data_file(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

// ---------------------------------------------------------------------------
// Robustness

/// Overwrites bytes of a part with `junk`; `None` if the package layer
/// itself refuses the result.
fn corrupt_part(name: &str, offset: usize, junk: &[u8]) -> Option<Vec<u8>> {
    let bytes = headers::fixture();
    let mut p = Package::open(&bytes).unwrap();
    let mut data = p.part(name).unwrap().to_vec();
    let start = offset % data.len();
    for (i, b) in junk.iter().enumerate() {
        if let Some(d) = data.get_mut(start + i) {
            *d = *b;
        }
    }
    let ct = p.content_type(name).unwrap().to_string();
    p.set_part(name, &ct, data).ok()?;
    p.save().ok()
}

const PARTS: &[&str] = &[
    "/word/header1.xml",
    "/word/header2.xml",
    "/word/footer1.xml",
    "/word/settings.xml",
    "/word/document.xml",
    "/word/styles.xml",
    "/word/numbering.xml",
    "/word/theme/theme1.xml",
    "/word/_rels/document.xml.rels",
    "/_rels/.rels",
    "/[Content_Types].xml",
];

/// Edits every kind of block a little, through the model.
fn touch_all(doc: &mut Doc) {
    let headers = doc.headers();
    let mut ids = paragraphs(doc);
    for h in &headers {
        ids.extend(doc.blocks_within(Container::Header(*h)));
    }
    for id in ids {
        let _ = doc.apply(&DocOp::insert_text(
            Pos::new(id, 0),
            "x",
            CharFormat::default(),
        ));
    }
    if let Some(h) = headers.first() {
        for op in doc.remove_header(*h) {
            doc.apply(&op).unwrap();
        }
    }
    for pages in [HeaderPages::First, HeaderPages::Even] {
        let h = HeaderPlace::new(Section::Last, HeaderKind::Header, pages);
        headers::set(doc, h, &["new नयाँ"]);
    }
    let on = PageSetup {
        first_page: !doc.page.first_page,
        even_and_odd: !doc.page.even_and_odd,
        ..doc.page
    };
    let _ = doc.apply(&DocOp::SetPage(on));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn corrupted_parts_never_panic(
        which in 0..PARTS.len(),
        offset in any::<usize>(),
        junk in proptest::collection::vec(any::<u8>(), 1..12),
    ) {
        let Some(bytes) = corrupt_part(PARTS[which], offset, &junk) else {
            return Ok(());
        };
        if let Ok((mut doc, file)) = open(&bytes) {
            let _ = file.save(&doc);
            touch_all(&mut doc);
            let _ = file.save(&doc);
        }
    }

    #[test]
    fn random_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..2000)) {
        let _ = open(&bytes);
    }

    #[test]
    fn corrupted_zips_never_panic(offset in any::<usize>(), value in any::<u8>(), cut in any::<usize>()) {
        let mut bytes = fixture();
        let i = offset % bytes.len();
        bytes[i] = value;
        let _ = open(&bytes);
        bytes.truncate(cut % (bytes.len() + 1));
        let _ = open(&bytes);
    }

    /// Random text and formatting edits: only the main part changes (and
    /// styles when a style changes), every untouched paragraph is copied
    /// verbatim, and the file reads back as the edited model.
    #[test]
    fn edits_change_only_the_parts_they_should(
        edits in proptest::collection::vec((0..13usize, 0..40usize, 0..4u8, any::<bool>()), 1..8),
        restyle in any::<bool>(),
    ) {
        let original = fixture();
        let (mut doc, file) = open(&original).unwrap();
        let ids = paragraphs(&doc);
        let before: Vec<Paragraph> = ids.iter().map(|id| doc.paragraph(*id).unwrap().clone()).collect();
        for (p, o, kind, flag) in &edits {
            let id = ids[*p];
            let t = &doc.paragraph(id).unwrap().text.text;
            let stops: Vec<usize> = t.char_indices().map(|(i, _)| i).chain([t.len()]).collect();
            let at = stops[o % stops.len()];
            let end = stops[(o + 3) % stops.len()].max(at);
            if *kind == 2 && t[at..end].chars().all(|c| c == OBJECT) {
                // Objects are written from their own markup.
                continue;
            }
            let op = match kind {
                0 => DocOp::insert_text(Pos::new(id, at), if *flag { "नयाँ" } else { "new " }, CharFormat::default()),
                1 => DocOp::DeleteText { at: Pos::new(id, at), len: end - at },
                2 => DocOp::FormatText { at: Pos::new(id, at), len: end - at, props: vec![CharProp::Bold(Some(*flag))] },
                _ => DocOp::FormatParagraph { block: id, props: vec![ParaProp::Align(Some(if *flag { Align::Center } else { Align::Right }))] },
            };
            doc.apply(&op).unwrap();
        }
        if restyle {
            let mut s = doc.styles["Normal"].clone();
            s.chars.size = Some(24);
            doc.apply(&DocOp::SetStyle { id: "Normal".into(), style: Some(s) }).unwrap();
        }
        let saved = file.save(&doc).unwrap();
        let changed = changed_parts(&original, &saved);
        let touched = ids.iter().zip(&before).any(|(id, b)| doc.paragraph(*id).unwrap() != b);
        let mut expected = Vec::new();
        if touched {
            expected.push("/word/document.xml".to_string());
        }
        if restyle {
            expected.push("/word/styles.xml".to_string());
        }
        // A comment or note goes with its reference.
        let held = |kind: &str| {
            let has = |b| kinds(doc.paragraph(b).unwrap()).iter().any(|k| k == kind);
            paragraphs(&doc).into_iter().any(has)
        };
        for (kind, part) in [("footnote", "/word/footnotes.xml"), ("comment", "/word/comments.xml")] {
            if !held(kind) {
                expected.insert(0, part.to_string());
            }
        }
        // So does a picture, with its part.
        if !held("image") {
            let gone = ["/word/media/image1.png", "/word/_rels/document.xml.rels", "/[Content_Types].xml"];
            expected.extend(gone.map(String::from));
        }
        expected.sort();
        prop_assert_eq!(&changed, &expected);
        let xml = part_text(&saved, "/word/document.xml");
        let original_xml = document();
        for (id, b) in ids.iter().zip(&before) {
            if doc.paragraph(*id).unwrap() == b {
                let p = file.main.origins.blocks[id].range.clone();
                prop_assert!(xml.contains(&original_xml[p]));
            }
        }
        let (again, _) = open(&saved).unwrap();
        prop_assert_eq!(texts(&again), texts(&doc));
        for (a, b) in paragraphs(&again).iter().zip(paragraphs(&doc)) {
            let pa = again.paragraph(*a).unwrap();
            // Objects are written from their own markup, so only text
            // characters carry the edited formatting.
            for (i, _) in pa.text.text.char_indices().filter(|(_, c)| *c != OBJECT) {
                let fa = again.char_format(Pos::new(*a, i)).unwrap();
                let fb = doc.char_format(Pos::new(b, i)).unwrap();
                prop_assert_eq!(fa.bold, fb.bold);
            }
            prop_assert_eq!(again.para_format(*a).unwrap().align, doc.para_format(b).unwrap().align);
        }
    }
}

/// `word.docx` was made by Word 365 through `tests/word_check.ps1`; the
/// expected values are what Word itself showed.
#[test]
fn a_file_saved_by_word_reads() {
    let bytes = data_file("word.docx");
    let (doc, file) = open(&bytes).unwrap();
    let o = OBJECT;
    let t = texts(&doc);
    assert_eq!(
        t[..10],
        [
            "Word file शीर्षक".to_string(),
            "Plain bold नेपाली and more".into(),
            "a link".into(),
            format!("Page {o}"),
            format!("with a note{o}"),
            format!("{o}commented text{o}{o}"),
            "bullet one".into(),
            "bullet two".into(),
            "number one".into(),
            "number two".into(),
        ]
    );
    assert_eq!(t[t.len() - 2], "last paragraph");
    let heading = doc.para_format(find(&doc, "Word file")).unwrap();
    assert_eq!(
        doc.styles[heading.style.as_deref().unwrap()].name,
        "heading 1"
    );
    let plain = find(&doc, "Plain");
    assert!(doc.char_format(Pos::new(plain, 6)).unwrap().bold);
    assert!(!doc.char_format(Pos::new(plain, 0)).unwrap().bold);
    let link = doc.char_format(Pos::new(find(&doc, "a link"), 0)).unwrap();
    assert_eq!(
        link.link.unwrap().url.as_deref(),
        Some("https://example.com/")
    );
    let labels = doc.list_labels();
    assert_eq!(labels[&find(&doc, "bullet one")], "•");
    assert_eq!(labels[&find(&doc, "number two")], "2.");
    let table = doc
        .body()
        .iter()
        .copied()
        .find(|b| doc.table(*b).is_some())
        .unwrap();
    let rows = &doc.table(table).unwrap().rows;
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[2].cells.len(), 1, "row 3 was merged");
    let pic = doc.paragraph(find(&doc, "picture")).unwrap();
    assert!(matches!(&pic.text.objects[0], Inline::Image(i) if i.width == i.height && i.width > 0));
    let tracked = doc.changes();
    assert_eq!(tracked.len(), 1);
    let start = tracked[0].start;
    assert_eq!(tracked[0].kind, ChangeKind::Inserted);
    assert_eq!(tracked[0].author, "Author");
    assert_eq!(tracked[0].date.as_deref(), Some("2026-12-16T15:03:00Z"));
    assert_eq!(
        doc.paragraph(start.block).unwrap().text.text,
        "tracked insertion"
    );
    assert!(changed_parts(&bytes, &file.save(&doc).unwrap()).is_empty());
}

/// `python-docx.docx` was made by `tests/check_with_python_docx.py make`.
#[test]
fn a_file_from_python_docx_reads() {
    let bytes = data_file("python-docx.docx");
    let (doc, file) = open(&bytes).unwrap();
    let t = texts(&doc);
    assert_eq!(t[0], "शीर्षक Heading");
    assert_eq!(t[1], "Plain bold नेपाली italic red\ttab");
    assert_eq!(t[2], "  spaced  😀\nafter break");
    assert_eq!(
        t[3..7],
        ["bullet one", "bullet two", "number one", "number two"]
    );
    let labels = doc.list_labels();
    assert_eq!(labels[&find(&doc, "number two")], "2.");
    let p = find(&doc, "Plain");
    let red = doc
        .char_format(Pos::new(p, t[1].find("italic").unwrap()))
        .unwrap();
    assert!(red.italic);
    assert_eq!(red.color, Some(0xC00000));
    assert_eq!(red.size, 28);
    assert!(texts(&doc).contains(&"cell 3 क्ष".to_string()));
    assert!(changed_parts(&bytes, &file.save(&doc).unwrap()).is_empty());
}

/// Writes sample files for `tests/check_with_python_docx.py check` and
/// `tests/word_check.ps1 check` when `ED_DOCX_SAMPLES` names a folder.
#[test]
fn write_samples_for_external_check() {
    let Ok(dir) = std::env::var("ED_DOCX_SAMPLES") else {
        return;
    };
    let dir = std::path::Path::new(&dir);
    std::fs::write(dir.join("new.docx"), save_new(&new_document()).unwrap()).unwrap();
    std::fs::write(dir.join("fixture.docx"), fixture()).unwrap();

    let (mut doc, file) = open(&fixture()).unwrap();
    let mixed = find(&doc, "Plain");
    let f = doc
        .paragraph(mixed)
        .unwrap()
        .text
        .format_at(0)
        .unwrap()
        .clone();
    doc.apply(&DocOp::insert_text(Pos::new(mixed, 0), "Very ", f))
        .unwrap();
    let at = doc
        .paragraph(mixed)
        .unwrap()
        .text
        .text
        .find("संसार")
        .unwrap();
    doc.apply(&DocOp::FormatText {
        at: Pos::new(mixed, at),
        len: "संसार".len(),
        props: vec![CharProp::Italic(Some(true)), CharProp::ItalicCs(Some(true))],
    })
    .unwrap();
    let table = doc.body()[7];
    let a1 = doc.table(table).unwrap().rows[0].cells[0].blocks[0];
    let f = doc
        .paragraph(a1)
        .unwrap()
        .text
        .format_at(0)
        .unwrap()
        .clone();
    doc.apply(&DocOp::insert_text(Pos::new(a1, 2), "!", f))
        .unwrap();
    doc.apply(&DocOp::DeleteBlocks {
        first: find(&doc, "nested"),
        count: 1,
    })
    .unwrap();
    std::fs::write(dir.join("edited-fixture.docx"), file.save(&doc).unwrap()).unwrap();

    refs::write_samples(dir);
    review::write_samples(dir);
    sections::write_samples(dir);
    tables::write_samples(dir);
    let shapes = [
        ("shapes-new.docx", save_new(&drawing::made_here()).unwrap()),
        (
            "shapes-chart.docx",
            save_new(&drawing::with_chart()).unwrap(),
        ),
        ("shapes-edited.docx", drawing::edited()),
        ("shapes-looks.docx", drawing::looks()),
        ("styles.docx", styles::made_here()),
        ("forms.docx", save_new(&forms::made_here()).unwrap()),
        ("forms-edited.docx", forms::edited()),
        ("lists.docx", save_new(&lists::made_here()).unwrap()),
    ];
    for (name, bytes) in shapes {
        std::fs::write(dir.join(name), bytes).unwrap();
    }
    std::fs::write(dir.join("headers.docx"), headers::made()).unwrap();
    std::fs::write(dir.join("headers-fixture.docx"), headers::fixture()).unwrap();
    std::fs::write(dir.join("headers-edited.docx"), headers::edited()).unwrap();

    for name in ["python-docx.docx", "word.docx"] {
        let (mut doc, file) = open(&data_file(name)).unwrap();
        let first = doc.body()[0];
        let end = doc.paragraph(first).unwrap().text.len();
        let f = doc
            .paragraph(first)
            .unwrap()
            .text
            .format_at(end)
            .unwrap()
            .clone();
        doc.apply(&DocOp::insert_text(Pos::new(first, end), " edited", f))
            .unwrap();
        let last = *doc.body().last().unwrap();
        let id = doc.new_block_id();
        doc.apply(&DocOp::insert_paragraph(
            Container::Body,
            Some(last),
            id,
            Paragraph::new("added नयाँ", ParaFormat::default()),
        ))
        .unwrap();
        if name == "word.docx" {
            // Bold across a field and the comment anchors, and a new row.
            let p = find(&doc, "Page");
            let len = doc.paragraph(p).unwrap().text.len();
            doc.apply(&DocOp::FormatText {
                at: Pos::new(p, 0),
                len,
                props: vec![CharProp::Bold(Some(true))],
            })
            .unwrap();
        }
        std::fs::write(dir.join(format!("edited-{name}")), file.save(&doc).unwrap()).unwrap();
    }
}
