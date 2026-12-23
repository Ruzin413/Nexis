//! Copies into other documents, saved there and read again.

use ed_model::doc::{
    Anchor, BlockId, CHART_TYPE, CharFormat, CharProp, Color, Container, Doc, Image, Inline, Level,
    Link, ListPreset, Media, NoteKind, OBJECT, ParaProp, Pos, RichText, Style, StyleKind,
    workbook_key,
};
use ed_model::doc_ops::DocOp;
use ed_model::history::Document;
use ed_text::FakeShaper;

use super::tests::editor;
use super::*;

type Ed = DocEditor<FakeShaper>;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x04\0\0\0\x02\x08\x02\0\0\0rest";
const OTHER: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x09\0\0\0\x09\x08\x02\0\0\0more";

fn chart() -> String {
    let c = "http://schemas.openxmlformats.org/drawingml/2006/chart";
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><c:chartSpace xmlns:c=\"{c}\"><c:chart>\
         <c:plotArea><c:layout/></c:plotArea></c:chart></c:chartSpace>"
    )
}

fn media(kind: &str, bytes: &[u8]) -> Option<Media> {
    Some(Media {
        content_type: kind.into(),
        bytes: bytes.into(),
    })
}

fn put(doc: &mut Doc, op: DocOp) {
    doc.apply(&op).unwrap();
}

fn words(doc: &Doc) -> Vec<String> {
    let one = |b: &BlockId| doc.paragraph(*b).map(|p| p.text.text.replace(OBJECT, "*"));
    doc.body()
        .iter()
        .map(|b| one(b).unwrap_or_else(|| "[table]".into()))
        .collect()
}

/// A picture and a chart in a line, a style of its own, a list of its own, a
/// link, an equation and a footnote.
fn source() -> Ed {
    let mut doc = editor(&["Mine", "a b", "one", "two", "end"]).doc().clone();
    let ids = doc.body().to_vec();
    for (key, media) in [
        ("image1.png".to_string(), media("image/png", PNG)),
        ("c.chart.xml".into(), media(CHART_TYPE, chart().as_bytes())),
        (
            workbook_key("c.chart.xml"),
            media(ed_model::doc::BOOK_TYPE, b"PK book"),
        ),
    ] {
        put(&mut doc, DocOp::SetMedia { key, media });
    }
    let mut style = Style::new("Mine", "My own style", StyleKind::Paragraph);
    style.based_on = Some("Deeper".into());
    style.chars.color = Some(Color::Rgb(0x123456));
    let mut deeper = Style::new("Deeper", "Deeper style", StyleKind::Paragraph);
    deeper.chars.size = Some(50);
    for s in [style, deeper] {
        let id = s.id.clone();
        put(&mut doc, DocOp::SetStyle { id, style: Some(s) });
    }
    let mut levels: Vec<Level> = ListPreset::Numbers.levels();
    levels[0].text = "§%1:".into();
    let (num, ops) = doc.add_list(levels);
    ops.into_iter().for_each(|op| put(&mut doc, op));
    let style = |block, props| DocOp::FormatParagraph { block, props };
    put(
        &mut doc,
        style(ids[0], vec![ParaProp::Style(Some("Mine".into()))]),
    );
    for id in &ids[2..4] {
        let props = vec![ParaProp::List(Some(num)), ParaProp::ListLevel(Some(0))];
        put(&mut doc, style(*id, props));
    }
    let mut text = RichText::default();
    for (key, width) in [("image1.png", 381_000), ("c.chart.xml", 3_000_000)] {
        let image = Image {
            media: key.into(),
            width,
            height: 190_500,
            ..Image::default()
        };
        text.push_object(Inline::Image(image), CharFormat::default());
    }
    let m = "http://schemas.openxmlformats.org/officeDocument/2006/math";
    let raw = format!("<m:oMath xmlns:m=\"{m}\"><m:r><m:t>x</m:t></m:r></m:oMath>");
    text.push_object(
        Inline::new_equation("x".into(), &raw),
        CharFormat::default(),
    );
    let link = Link {
        url: Some("https://a.example/".into()),
        ..Link::default()
    };
    let linked = CharFormat {
        link: Some(link),
        ..CharFormat::default()
    };
    text.push_str("link", linked);
    put(
        &mut doc,
        DocOp::InsertText {
            at: Pos::new(ids[1], 1),
            text,
        },
    );
    let bold = DocOp::FormatText {
        at: Pos::new(ids[1], 0),
        len: 1,
        props: vec![CharProp::Bold(Some(true))],
    };
    put(&mut doc, bold);
    let note = doc.add_note(NoteKind::Footnote, Pos::new(ids[4], 3), "what it says");
    note.unwrap().1.into_iter().for_each(|op| put(&mut doc, op));
    DocEditor::new(FakeShaper, doc)
}

/// A new document that has another picture under the same name.
fn target() -> Ed {
    let mut doc = ed_docx::blank();
    let key = "image1.png".to_string();
    put(
        &mut doc,
        DocOp::SetMedia {
            key,
            media: media("image/png", OTHER),
        },
    );
    let mut e = DocEditor::new(FakeShaper, doc);
    e.set_viewport(700.0);
    e
}

fn saved(doc: &Doc) -> Doc {
    ed_docx::open(&ed_docx::save_new(doc).unwrap()).unwrap().0
}

fn check(doc: &Doc) {
    assert_eq!(words(doc), ["Mine", "a***link b", "one", "two", "end*", ""]);
    let ids = doc.body();
    let p = |i: usize| doc.paragraph(ids[i]).unwrap();
    // The style came with the one below it.
    let look = doc.effective_char(&doc.resolve_char(&p(0).format, &CharFormat::default()));
    assert_eq!((look.color, look.size), (Some(0x123456), 50));
    let style = doc.styles.get(p(0).format.style.as_ref().unwrap()).unwrap();
    assert_eq!(style.name, "My own style");
    // Picture and chart, with their own bytes.
    let images: Vec<&Image> = p(1)
        .text
        .objects
        .iter()
        .filter_map(|o| match o {
            Inline::Image(i) => Some(i),
            _ => None,
        })
        .collect();
    assert_eq!(images.len(), 2);
    assert_eq!(&doc.media[&images[0].media].bytes[..], PNG);
    assert_eq!((images[0].width, images[0].height), (381_000, 190_500));
    assert!(doc.media[&images[1].media].is_chart());
    assert_eq!(
        &doc.media[&workbook_key(&images[1].media)].bytes[..],
        b"PK book"
    );
    assert!(p(1).text.objects[2].equation().is_some());
    assert_eq!(p(1).text.format_at(0).unwrap().bold, Some(true));
    let at = p(1).text.text.find("link").unwrap();
    let link = p(1).text.format_at(at).unwrap().link.clone().unwrap();
    assert_eq!(link.url.as_deref(), Some("https://a.example/"));
    let labels = doc.list_labels();
    assert_eq!([&labels[&ids[2]], &labels[&ids[3]]], ["§1:", "§2:"]);
    let Some(Anchor::Note(id)) = p(4).text.objects[0].anchor() else {
        panic!("no note")
    };
    let note = doc.children(Container::Note(id)).unwrap()[0];
    let note = &doc.paragraph(note).unwrap().text.text;
    assert!(note.ends_with("what it says"), "{note}");
}

#[test]
fn everything_comes_along_to_another_document() {
    let mut from = source();
    from.select_all();
    let part = from.copy_along().unwrap();
    // From memory, and as another window reads it.
    let file = saved(&part_to_save(&part).unwrap());
    for part in [part, file] {
        let mut e = target();
        let clean = e.doc().clone();
        assert!(e.paste_along(&part, false));
        check(e.doc());
        check(&saved(e.doc()));
        e.display_list();
        e.undo();
        assert_eq!(*e.doc(), clean);
        e.redo();
        check(e.doc());
    }
}

#[test]
fn a_style_of_the_same_name_keeps_the_look_it_has_here() {
    let mut from = source();
    from.select_all();
    let part = from.copy_along().unwrap();
    let mut doc = ed_docx::blank();
    let mut own = Style::new("Own", "my OWN style", StyleKind::Paragraph);
    own.chars.color = Some(Color::Rgb(0xFF0000));
    put(
        &mut doc,
        DocOp::SetStyle {
            id: "Own".into(),
            style: Some(own),
        },
    );
    let count = doc.styles.len();
    let mut e = DocEditor::new(FakeShaper, doc);
    e.paste_along(&part, false);
    let doc = e.doc();
    let first = doc.paragraph(doc.body()[0]).unwrap();
    assert_eq!(first.format.style.as_deref(), Some("Own"));
    // The one below it is not needed then.
    assert!(!doc.styles.contains_key("Deeper") && doc.styles.len() <= count + 1);
}

#[test]
fn in_the_same_document_lists_go_on_and_notes_are_doubled() {
    let mut e = source();
    e.set_viewport(700.0);
    e.select_all();
    let part = e.copy_along().unwrap();
    assert!(has_stories(&part));
    let last = *e.doc().body().last().unwrap();
    let end = e.doc().paragraph(last).unwrap().text.len();
    e.select_range(Pos::new(last, end), Pos::new(last, end));
    let styles = e.doc().styles.len();
    let files = e.doc().media.len();
    assert!(e.paste_along(&part, true));
    let doc = e.doc();
    assert_eq!((doc.styles.len(), doc.media.len()), (styles, files));
    let mut labels: Vec<String> = doc.list_labels().into_values().collect();
    labels.sort();
    assert_eq!(labels, ["§1:", "§2:", "§3:", "§4:"]);
    let notes = |id| doc.children(Container::Note(id)).is_some();
    let all: Vec<_> = doc
        .body()
        .iter()
        .filter_map(|b| doc.paragraph(*b))
        .flat_map(|p| &p.text.objects)
        .filter_map(|o| match o.anchor() {
            Some(Anchor::Note(id)) => Some(id),
            _ => None,
        })
        .collect();
    assert_eq!(all.len(), 2);
    assert!(all[0] != all[1] && all.iter().all(|id| notes(*id)));
}

#[test]
fn a_part_of_a_line_goes_into_the_line() {
    let mut from = source();
    let id = from.doc().body()[0];
    from.select_range(Pos::new(id, 1), Pos::new(id, 3));
    let part = from.copy_along().unwrap();
    let mut e = editor(&["xy"]);
    let id = e.doc().body()[0];
    e.select_range(Pos::new(id, 1), Pos::new(id, 1));
    assert!(e.paste_along(&part, false));
    assert_eq!(words(e.doc()), ["xiny"]);
    // Its look comes from a style that stayed behind.
    let p = e.doc().paragraph(id).unwrap();
    assert_eq!(
        p.text.format_at(1).unwrap().color,
        Some(Color::Rgb(0x123456))
    );
}

/// Files made by Word: with groups, shapes with text, tables and fields.
#[test]
fn files_of_word_travel_whole() {
    for name in [
        "shapes.docx",
        "groups.docx",
        "word.docx",
        "note-numbers.docx",
        "python-docx.docx",
    ] {
        let path = format!("{}/../docx/tests/data/{name}", env!("CARGO_MANIFEST_DIR"));
        let (doc, _) = ed_docx::open(&std::fs::read(path).unwrap()).unwrap();
        let mut from = DocEditor::new(FakeShaper, doc);
        from.set_viewport(700.0);
        from.select_all();
        let Some(part) = from.copy_along() else {
            panic!("{name}: nothing")
        };
        let file = saved(&part_to_save(&part).unwrap());
        for part in [&part, &file] {
            let mut e = target();
            assert!(e.paste_along(part, false), "{name}");
            e.display_list();
            let back = saved(e.doc());
            assert_eq!(words(&back), words(e.doc()), "{name}");
            let objects = |doc: &Doc| -> usize {
                let all = doc.body().iter().filter_map(|b| doc.paragraph(*b));
                all.flat_map(|p| &p.text.objects)
                    .filter(|o| matches!(o, Inline::Image(_) | Inline::Shape(_)))
                    .count()
            };
            assert_eq!(objects(&back), objects(from.doc()), "{name}");
            let raw = ed_docx::save_new(e.doc()).unwrap();
            assert!(!raw.is_empty());
        }
    }
}

#[test]
fn a_table_brings_the_style_that_draws_it() {
    let mut from = editor(&["x"]);
    from.insert_table(2, 2);
    from.select_all();
    let part = from.copy_along().unwrap();
    let mut e = target();
    assert!(e.paste_along(&part, false));
    let doc = saved(e.doc());
    let table = doc.body().iter().find_map(|b| doc.table(*b)).unwrap();
    let origin = table.origin.as_deref().unwrap_or_default();
    assert!(origin.contains("TableGrid"), "{origin}");
    assert!(
        doc.styles
            .values()
            .any(|s| s.kind == StyleKind::Table && s.id == "TableGrid")
    );
}

#[test]
fn all_of_a_text_that_begins_with_a_table_is_copied() {
    let mut from = editor(&[""]);
    from.insert_table(1, 2);
    let first = from.doc().body()[0];
    assert!(from.doc().table(first).is_some());
    from.select_all();
    assert!(from.copy().unwrap().blocks.is_some());
    let mut e = target();
    assert!(e.paste_along(&from.copy_along().unwrap(), false));
    assert_eq!(words(e.doc())[0], "[table]");
}
