//! Equations: kept as they are, with size and colour from the text.

use super::*;

const MATH: &str = r#"xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math""#;

fn look(size: &str, color: &str) -> String {
    format!(
        r#"<w:rPr><w:rFonts w:ascii="Cambria Math" w:hAnsi="Cambria Math"/><w:i/>{color}{size}</w:rPr>"#
    )
}

/// x and a red y, as Word has them.
fn markup() -> String {
    let (own, red) = (
        look(r#"<w:sz w:val="40"/>"#, ""),
        look(r#"<w:sz w:val="40"/>"#, r#"<w:color w:val="FF0000"/>"#),
    );
    format!(
        "<m:oMath><m:f><m:fPr><m:ctrlPr>{own}</m:ctrlPr></m:fPr><m:num><m:r>{own}<m:t>x</m:t></m:r></m:num><m:den><m:r><m:rPr><m:sty m:val=\"p\"/></m:rPr>{red}<m:t>y</m:t></m:r></m:den></m:f></m:oMath>"
    )
}

/// The test document with one paragraph more, of this markup.
fn with(markup: &str) -> Vec<u8> {
    let doc = new_document();
    let bytes = save_new(&doc).unwrap();
    let mut package = Package::open(&bytes).unwrap();
    let text = part_text(&bytes, "/word/document.xml");
    let text = text.replacen("<w:document ", &format!("<w:document {MATH} "), 1);
    let at = text
        .find("<w:sectPr")
        .unwrap_or(text.find("</w:body>").unwrap());
    let text = format!("{}<w:p>{markup}</w:p>{}", &text[..at], &text[at..]);
    let kind = format!("{CT}document.main+xml");
    package
        .set_part("/word/document.xml", &kind, text.into_bytes())
        .unwrap();
    package.save().unwrap()
}

fn place(doc: &Doc) -> Pos {
    let paras = paragraphs(doc).into_iter();
    let found = paras.filter_map(|b| {
        let p = doc.paragraph(b)?;
        let mut objects = p.text.text.match_indices(OBJECT).map(|m| m.0);
        let at = objects.find(|at| {
            p.text
                .object_at(*at)
                .is_some_and(|o| o.equation().is_some())
        });
        Some(Pos::new(b, at?))
    });
    found.last().unwrap()
}

fn paragraph_of(bytes: &[u8]) -> String {
    let text = part_text(bytes, "/word/document.xml");
    let at = text.find("<m:oMath").unwrap();
    let from = text[..at].rfind("<w:p>").unwrap();
    text[from..from + text[from..].find("</w:p>").unwrap()].to_string()
}

#[test]
fn an_equation_brings_its_size_and_keeps_its_markup() {
    let words = r#"<w:r><w:rPr><w:b/><w:sz w:val="22"/></w:rPr><w:t>so </w:t></w:r>"#;
    let original = with(&format!("{words}{}", markup()));
    let (mut doc, file) = open(&original).unwrap();
    let at = place(&doc);
    let f = doc.paragraph(at.block).unwrap().text.format_at(at.offset);
    // The size is its own; the rest is that of the words, for what is typed
    // behind it.
    assert_eq!((f.unwrap().size, f.unwrap().bold), (Some(40), Some(true)));
    assert!(changed_parts(&original, &file.save(&doc).unwrap()).is_empty());
    let f = CharFormat::default();
    doc.apply(&DocOp::insert_text(Pos::new(at.block, 0), "And ", f))
        .unwrap();
    let saved = file.save(&doc).unwrap();
    assert!(paragraph_of(&saved).contains(&markup()));
}

#[test]
fn a_new_size_and_colour_go_into_all_of_it() {
    let (mut doc, file) = open(&with(&markup())).unwrap();
    let at = place(&doc);
    doc.apply(&DocOp::FormatText {
        at,
        len: OBJECT.len_utf8(),
        props: vec![
            CharProp::Size(Some(56)),
            CharProp::Color(Some(Color::Rgb(0x0000FF))),
        ],
    })
    .unwrap();
    let saved = file.save(&doc).unwrap();
    let text = paragraph_of(&saved);
    // The line of the fraction, x and y; y stays red.
    assert_eq!(text.matches(r#"<w:sz w:val="56"/>"#).count(), 3, "{text}");
    assert_eq!(text.matches(r#"<w:color w:val="0000FF"/>"#).count(), 2);
    assert_eq!(text.matches(r#"<w:color w:val="FF0000"/>"#).count(), 1);
    assert_eq!(text.matches("Cambria Math\"/>").count(), 3);
    let (again, _) = open(&saved).unwrap();
    let p = again.paragraph(place(&again).block).unwrap();
    assert_eq!(p.text.format_at(0).unwrap().size, Some(56));
}

#[test]
fn letters_without_a_look_get_one() {
    let bare = "<m:oMath><m:f><m:fPr><m:ctrlPr/></m:fPr><m:num><m:r><m:t>x</m:t></m:r></m:num><m:den><m:r><m:rPr><m:sty m:val=\"p\"/></m:rPr><m:t>y</m:t></m:r></m:den></m:f></m:oMath>";
    let (mut doc, file) = open(&with(bare)).unwrap();
    let at = place(&doc);
    doc.apply(&DocOp::FormatText {
        at,
        len: OBJECT.len_utf8(),
        props: vec![CharProp::Size(Some(56))],
    })
    .unwrap();
    let text = paragraph_of(&file.save(&doc).unwrap());
    let rpr = r#"<w:rPr><w:sz w:val="56"/></w:rPr>"#;
    assert!(
        text.contains(&format!("<m:ctrlPr>{rpr}</m:ctrlPr>")),
        "{text}"
    );
    assert!(text.contains(&format!("<m:r>{rpr}<m:t>x</m:t>")));
    assert!(text.contains(&format!("</m:rPr>{rpr}<m:t>y</m:t>")));
}

#[test]
fn beside_words_it_is_in_the_line() {
    let block = format!("<m:oMathPara>{}</m:oMathPara>", markup());
    let (mut doc, file) = open(&with(&block)).unwrap();
    let at = place(&doc);
    assert!(paragraph_of(&file.save(&doc).unwrap()).contains(&block));
    let end = Pos::new(at.block, OBJECT.len_utf8());
    let f = CharFormat::default();
    doc.apply(&DocOp::insert_text(end, " so", f)).unwrap();
    let text = paragraph_of(&file.save(&doc).unwrap());
    assert!(
        text.contains(&markup()) && !text.contains("oMathPara"),
        "{text}"
    );
}

#[test]
fn a_new_document_names_the_namespace() {
    let mut doc = new_document();
    let first = doc.body()[0];
    let mut text = ed_model::doc::RichText::default();
    let object = Inline::new_equation("x/y".into(), &markup());
    text.push_object(object, CharFormat::default());
    let at = Pos::new(first, 0);
    doc.apply(&DocOp::InsertText { at, text }).unwrap();
    let bytes = save_new(&doc).unwrap();
    let text = part_text(&bytes, "/word/document.xml");
    assert_eq!(text.matches(MATH).count(), 1);
    let (again, file) = open(&bytes).unwrap();
    assert_eq!(place(&again).offset, 0);
    assert!(changed_parts(&bytes, &file.save(&again).unwrap()).is_empty());
}
