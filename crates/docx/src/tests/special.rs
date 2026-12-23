//! Files in a document and lines for signatures.

use super::*;

const SIGN: &str = r##"<w:p><w:r><w:pict xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office"><v:shapetype id="_x0000_t75" coordsize="21600,21600" o:spt="75"/><v:shape id="_x0000_i1025" type="#_x0000_t75" alt="Microsoft Office Signature Line..." style="width:192pt;height:96pt"><v:imagedata r:id="rId9" o:title=""/><o:lock v:ext="edit" ungrouping="t" rotation="t" cropping="t" verticies="t" text="t" grouping="t"/><o:signatureline v:ext="edit" id="{0F2B6D1E-5C3A-4B7D-9E1F-2A3B4C5D6E7F}" provid="{00000000-0000-0000-0000-000000000000}" o:suggestedsigner="आशा राई" o:suggestedsigner2="Director" showsigndate="f" issignatureline="t"/></v:shape></w:pict></w:r></w:p>"##;

const FILE: &str = r##"<w:p><w:r><w:object w:dxaOrig="1534" w:dyaOrig="991" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office"><v:shape id="_x0000_i1026" type="#_x0000_t75" style="width:76.5pt;height:49.5pt" o:ole=""><v:imagedata r:id="rId9" o:title=""/></v:shape><o:OLEObject Type="Embed" ProgID="Excel.Sheet.12" ShapeID="_x0000_i1026" DrawAspect="Icon" ObjectID="_1700000000" r:id="rId40"/></w:object></w:r></w:p>"##;

const BOOK: &str = "/word/embeddings/Microsoft_Excel_Worksheet.xlsx";
const SHEET: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

fn with_both() -> Vec<u8> {
    let mut p = Package::open(&fixture()).unwrap();
    let xml = document().replacen(P_LAST, &format!("{SIGN}{FILE}{P_LAST}"), 1);
    let kind = format!("{CT}document.main+xml");
    p.set_part("/word/document.xml", &kind, xml.into_bytes())
        .unwrap();
    p.set_part(BOOK, SHEET, b"PK book".to_vec()).unwrap();
    let to = rel(
        "rId40",
        "package",
        "embeddings/Microsoft_Excel_Worksheet.xlsx",
    );
    p.add_relationship(Some("/word/document.xml"), to).unwrap();
    p.save().unwrap()
}

fn specials(doc: &Doc) -> Vec<(Pos, Image)> {
    let mut found = Vec::new();
    for id in paragraphs(doc) {
        let text = &doc.paragraph(id).unwrap().text;
        for (at, o) in text.objects_at() {
            if let Inline::Image(i) = o
                && i.stands.is_some()
            {
                found.push((Pos::new(id, at), i.clone()));
            }
        }
    }
    found
}

fn line(i: &Image) -> SignatureLine {
    match i.stands.as_deref() {
        Some(Stands::Signature(l)) => l.clone(),
        other => panic!("{other:?}"),
    }
}

fn file(i: &Image) -> Embedded {
    match i.stands.as_deref() {
        Some(Stands::File(f)) => f.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_markup_of_word_is_read() {
    let (doc, _) = open(&with_both()).unwrap();
    let found = specials(&doc);
    assert_eq!(found.len(), 2);
    let sign = &found[0].1;
    assert_eq!((sign.width, sign.height), (192 * 12_700, 96 * 12_700));
    assert_eq!(
        line(sign),
        SignatureLine {
            signer: "आशा राई".into(),
            title: "Director".into(),
            id: "{0F2B6D1E-5C3A-4B7D-9E1F-2A3B4C5D6E7F}".into(),
            date: false,
            ..SignatureLine::default()
        }
    );
    let book = file(&found[1].1);
    assert_eq!((&*book.program, book.icon), ("Excel.Sheet.12", true));
    let media = &doc.media[&book.file];
    assert_eq!(
        (&*media.content_type, &media.bytes[..]),
        (SHEET, &b"PK book"[..])
    );
}

#[test]
fn another_size_changes_only_the_size() {
    let bytes = with_both();
    let (mut doc, kept) = open(&bytes).unwrap();
    let (at, mut image) = specials(&doc).remove(1);
    image.width = 100 * 12_700;
    drawing::swap(&mut doc, at, Inline::Image(image));
    let saved = kept.save(&doc).unwrap();
    assert_eq!(changed_parts(&bytes, &saved), ["/word/document.xml"]);
    let xml = part_text(&saved, "/word/document.xml");
    let style = "style=\"width:100.00pt;height:49.50pt\"";
    let expected = document_of(&bytes).replacen("style=\"width:76.5pt;height:49.5pt\"", style, 1);
    assert_eq!(xml, expected);
}

/// Word finds the shape of a file by its number, whatever its name is.
#[test]
fn a_new_name_keeps_the_number() {
    let (mut doc, kept) = open(&with_both()).unwrap();
    let (at, mut image) = specials(&doc).remove(1);
    image.name = "My book".into();
    drawing::swap(&mut doc, at, Inline::Image(image));
    let saved = kept.save(&doc).unwrap();
    let xml = document_of(&saved);
    assert!(xml.contains("id=\"My_x0020_book\""));
    assert!(xml.contains("o:spid=\"_x0000_i1026\""));
    assert!(xml.contains("ShapeID=\"_x0000_i1026\""));
    let (again, _) = open(&saved).unwrap();
    assert_eq!(specials(&again)[1].1.name, "My book");
}

fn document_of(bytes: &[u8]) -> String {
    part_text(bytes, "/word/document.xml")
}

#[test]
fn somebody_else_signs() {
    let (mut doc, kept) = open(&with_both()).unwrap();
    let (at, mut image) = specials(&doc).remove(0);
    let mut to = line(&image);
    to.signer = "Bina \"B\" <Thapa> & sons".into();
    to.instructions = "पहिले पढ्नुहोस्".into();
    to.email = "b@example.com".into();
    (to.comments, to.date) = (true, true);
    image.stands = Some(Box::new(Stands::Signature(to.clone())));
    drawing::swap(&mut doc, at, Inline::Image(image));
    let (again, _) = open(&kept.save(&doc).unwrap()).unwrap();
    let found = specials(&again);
    assert_eq!(line(&found[0].1), to);
    assert_eq!(file(&found[1].1).program, "Excel.Sheet.12");
}

/// Both in a new document, with a file that Office knows and one that it
/// does not.
#[test]
fn new_ones_read_back() {
    let mut doc = blank();
    let first = doc.body()[0];
    let media = |content_type: &str, bytes: &[u8]| Media {
        content_type: content_type.into(),
        bytes: Arc::from(bytes),
    };
    let packed = crate::wrap_file("चिठी.txt", b"hello");
    for (key, m) in [
        ("dot", image_media()),
        ("book", media(SHEET, b"PK book")),
        (
            "note",
            media(
                "application/vnd.openxmlformats-officedocument.oleObject",
                &packed,
            ),
        ),
    ] {
        doc.apply(&DocOp::SetMedia {
            key: key.into(),
            media: Some(m),
        })
        .unwrap();
    }
    let embedded = |file: &str, program: &str| {
        Stands::File(Embedded {
            file: file.into(),
            program: program.into(),
            icon: true,
        })
    };
    let all = [
        embedded("book", "Excel.Sheet.12"),
        embedded("note", crate::PACKAGE),
        Stands::Signature(SignatureLine {
            signer: "आशा राई".into(),
            date: true,
            id: "{0F2B6D1E-5C3A-4B7D-9E1F-2A3B4C5D6E7F}".into(),
            ..SignatureLine::default()
        }),
    ];
    let mut text = RichText::default();
    for stands in &all {
        let image = Image {
            media: "dot".into(),
            width: 952_500,
            height: 476_250,
            description: "a <file>".into(),
            name: "मेरो object 1".into(),
            stands: Some(Box::new(stands.clone())),
            ..Image::default()
        };
        text.push_object(Inline::Image(image), CharFormat::default());
    }
    doc.apply(&DocOp::InsertText {
        at: Pos::new(first, 0),
        text,
    })
    .unwrap();
    let (again, _) = open(&crate::save_new(&doc).unwrap()).unwrap();
    let found = specials(&again);
    assert_eq!(found.len(), 3);
    for (_, i) in &found {
        assert_eq!((i.width, i.height), (952_500, 476_250));
        assert_eq!(i.description, "a <file>");
        assert_eq!(i.name, "मेरो object 1");
        assert_eq!(&again.media[&i.media].bytes[..], PNG);
    }
    let bytes = |i: &Image| again.media[&file(i).file].bytes.to_vec();
    assert_eq!(bytes(&found[0].1), b"PK book");
    assert_eq!(file(&found[1].1).program, "Package");
    assert_eq!(
        crate::unwrap_file(&bytes(&found[1].1)),
        Some(("चिठी.txt".to_string(), b"hello".to_vec()))
    );
    let Stands::Signature(signed) = &all[2] else {
        unreachable!()
    };
    assert_eq!(line(&found[2].1), *signed);
}
