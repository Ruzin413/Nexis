//! PDF files that Word wrote, without the structure it can add. What is in
//! them is said in `tests/support/samples.ps1`.

use std::sync::Arc;

use ed_model::doc::{Align, Block, Color, Container, Doc, Inline, NoteKind, NoteRestart, Wrap};
use ed_pdf_read::Document;
use ed_pdf_word::{Options, convert};

/// The document, after it was saved and opened again.
fn made(name: &str) -> Doc {
    let path = format!("{}/tests/data/{name}.pdf", env!("CARGO_MANIFEST_DIR"));
    let document = Arc::new(Document::open(std::fs::read(path).unwrap()).unwrap());
    let doc = convert(&document, &Options::default(), &|_| true).unwrap();
    let bytes = ed_docx::save_new(&doc).unwrap();
    if let Some(folder) = std::env::var_os("NEXIS_TEMPLATES") {
        std::fs::create_dir_all(&folder).unwrap();
        let file = std::path::Path::new(&folder).join(format!("pdf-{name}.docx"));
        std::fs::write(file, &bytes).unwrap();
    }
    ed_docx::open(&bytes).unwrap().0
}

fn text_of(doc: &Doc, container: Container) -> Vec<String> {
    let ids = doc.children(container).unwrap_or(&[]);
    let texts = ids.iter().filter_map(|id| doc.paragraph(*id));
    texts
        .map(|p| p.text.text.replace('\u{FFFC}', "").trim().to_string())
        .collect()
}

/// What the notes are called by, and their paragraphs.
fn notes(doc: &Doc, kind: NoteKind) -> Vec<(String, Vec<String>)> {
    let notes = doc.note_refs(kind).into_iter();
    notes
        .map(|note| (note.label, text_of(doc, Container::Note(note.id))))
        .collect()
}

#[test]
fn footnotes_count_anew_on_each_page_and_go_on_over_pages() {
    let doc = made("notes");
    let found = notes(&doc, NoteKind::Footnote);
    let starts: Vec<&str> = found.iter().map(|note| note.1[0].as_str()).collect();
    assert_eq!(found.len(), 5, "{starts:?}");
    for (at, part) in [(0, 1), (1, 3), (3, 8), (4, 9)] {
        let text = format!("Note to part {part}, as told by the farmers.");
        assert_eq!(found[at].1, [text]);
    }
    // One paragraph of sixteen parts, whatever page they are on.
    assert_eq!(found[2].1.len(), 1, "{:?}", found[2].1);
    assert_eq!(found[2].1[0].matches("The committee met on").count(), 4);
    assert!(found[2].1[0].ends_with("to all members within two weeks."));
    assert_eq!(doc.note_numbers.footnotes.restart, NoteRestart::Page);
    // Raised letters of other kinds stay in the text.
    let body = text_of(&doc, Container::Body);
    let fields = body
        .iter()
        .filter(|text| text.contains("The field has 20 m2 and is the 1st of its kind."));
    assert_eq!(fields.count(), 12);
    assert!(!body.iter().any(|text| text.contains("told by the farmers")));
}

#[test]
fn footnotes_have_signs_and_nepali_digits() {
    let found = notes(&made("signs"), NoteKind::Footnote);
    let expected = ["*", "†", "‡"].into_iter().enumerate().map(|(n, sign)| {
        // The sign is text in the note too.
        (
            sign.to_string(),
            vec![format!("{sign} Sung in village {n}.")],
        )
    });
    assert_eq!(found, expected.collect::<Vec<_>>());

    // The letters need a font that is not here; the digits do not.
    let labels = notes(&made("nepalinotes"), NoteKind::Footnote);
    let labels: Vec<String> = labels.into_iter().map(|note| note.0).collect();
    assert_eq!(labels, ["१", "२", "३"]);
}

#[test]
fn endnotes_are_no_text() {
    let doc = made("endnotes");
    let found = notes(&doc, NoteKind::Endnote);
    let labels: Vec<&str> = found.iter().map(|note| note.0.as_str()).collect();
    assert_eq!(labels, ["i", "ii", "iii", "iv"]);
    assert_eq!(found[0].1, ["In the old atlas."]);
    assert!(found[1].1[0].starts_with("Volunteers will check"));
    assert!(found[1].1[0].ends_with("within two weeks."));
    let body = text_of(&doc, Container::Body);
    assert_eq!(body.last().unwrap(), "All rivers end in the sea.");
    assert!(notes(&doc, NoteKind::Footnote).is_empty());
}

#[test]
fn text_goes_around_pictures_and_boxes() {
    let doc = made("pictures");
    let mut pictures = Vec::new();
    let mut boxes = Vec::new();
    for id in doc.body() {
        for object in &doc.paragraph(*id).unwrap().text.objects {
            match object {
                Inline::Image(image) => {
                    let wrap = image.placement.map(|placement| placement.wrap);
                    pictures.push((image.width / 12_700, wrap));
                }
                Inline::Shape(shape) => {
                    let id = shape.text.unwrap();
                    boxes.push(text_of(&doc, Container::Box(id)));
                }
                _ => {}
            }
        }
    }
    let widths: Vec<bool> = pictures.iter().map(|p| p.1 == Some(Wrap::Square)).collect();
    assert_eq!(widths, [true, true, false], "{pictures:?}");
    assert_eq!(boxes, [["Boats go every hour until five."]]);
    // Two headings, and five paragraphs that are whole though parts of
    // their lines are short; the picture in the line stands alone.
    let body = text_of(&doc, Container::Body);
    let texts: Vec<&String> = body.iter().filter(|text| !text.is_empty()).collect();
    assert_eq!(texts.len(), 8, "{texts:?}");
}

#[test]
fn tables_keep_lines_colours_and_the_side_of_numbers() {
    let doc = made("colours");
    let tables: Vec<_> = doc.body().iter().filter_map(|id| doc.table(*id)).collect();
    assert_eq!(tables.len(), 3);
    // The head of the last one has no lines between its cells.
    assert_eq!(tables[2].rows[0].cells.len(), 4);
    assert_eq!(tables[2].rows.len(), 34);

    let doc = made("invoice");
    let tables: Vec<_> = doc.body().iter().filter_map(|id| doc.table(*id)).collect();
    let table = tables.iter().find(|table| table.rows.len() == 5).unwrap();
    for row in &table.rows {
        let aligns = row.cells.iter().map(|cell| {
            let Some(Block::Paragraph(p)) = doc.block(cell.blocks[0]) else {
                panic!("no text");
            };
            p.format.align.clone().unwrap_or(Align::Left)
        });
        assert_eq!(
            aligns.collect::<Vec<_>>(),
            [
                Align::Left,
                Align::Left,
                Align::Right,
                Align::Right,
                Align::Right
            ]
        );
    }
    let color = |doc: &Doc, id| {
        doc.paragraph(id).unwrap().text.spans[0]
            .format
            .color
            .clone()
    };
    let title = doc.body().iter().find(|id| {
        doc.paragraph(**id)
            .is_some_and(|p| p.text.text.contains("INVOICE"))
    });
    let title = *title.unwrap();
    let style = doc.paragraph(title).unwrap().format.style.clone();
    let of_style = style.and_then(|style| doc.styles[&style].chars.color.clone());
    // 0x993300 as Word counts, blue first.
    assert_eq!(color(&doc, title).or(of_style), Some(Color::Rgb(0x00_3399)));
}

#[test]
fn contents_are_a_field() {
    let doc = made("contents");
    let fields = doc.fields();
    let contents = fields.iter().find(|field| field.name() == "TOC").unwrap();
    let lines = doc
        .body()
        .iter()
        .skip_while(|id| **id != contents.start.block)
        .filter_map(|id| doc.paragraph(*id))
        .take(9);
    let styles: Vec<_> = lines.map(|p| p.format.style.clone().unwrap()).collect();
    assert_eq!(styles, ["TOC1", "TOC2", "TOC3"].repeat(3));
    assert!(doc.note_refs(NoteKind::Footnote).is_empty());
}

#[test]
fn a_file_of_a_browser_has_lists_links_and_a_box() {
    let doc = made("browser");
    let labels = doc.list_labels();
    let of = |text: &str| {
        let id = doc.body().iter().copied().find(|id| {
            doc.paragraph(*id)
                .is_some_and(|p| p.text.text.starts_with(text))
        });
        let id = id.unwrap_or_else(|| panic!("no {text}"));
        let level = doc.paragraph(id).unwrap().format.list_level;
        (labels.get(&id).cloned().unwrap_or_default(), level)
    };
    // The browser draws these bullets as circles.
    assert_eq!(of("Peas"), ("•".to_string(), Some(0)));
    assert_eq!(of("early"), ("◦".to_string(), Some(1)));
    assert_eq!(of("Carrots"), ("•".to_string(), Some(0)));
    assert_eq!(of("Draw a line"), ("2.".to_string(), Some(0)));
    let link = doc.body().iter().filter_map(|id| doc.paragraph(*id));
    let link = link
        .flat_map(|p| p.text.spans.iter())
        .find(|span| span.format.link.is_some())
        .unwrap();
    let url = link.format.link.as_ref().unwrap().url.clone();
    assert_eq!(url.as_deref(), Some("https://example.org/garden"));
    let style = &doc.styles[link.format.style.as_ref().unwrap()];
    assert!(style.chars.underline.is_some(), "{style:?}");
    // The table, and the frame around one paragraph.
    let tables = doc.body().iter().filter_map(|id| doc.table(*id));
    let sizes: Vec<_> = tables
        .map(|t| (t.rows.len(), t.rows[0].cells.len()))
        .collect();
    assert_eq!(sizes, [(4, 3), (1, 1)]);
}

/// All words of a document, wherever they are.
fn words_of(doc: &Doc) -> Vec<String> {
    let mut out = Vec::new();
    let stories = doc.stories().into_iter();
    for id in stories.flat_map(|story| doc.paragraphs_of(story)) {
        if let Some(paragraph) = doc.paragraph(id) {
            let text = paragraph.text.text.replace('\u{FFFC}', " ");
            out.extend(text.split_whitespace().map(str::to_string));
        }
    }
    out
}

/// Every letter of the pages is in the document, but for numbers that are
/// made anew there: those of pages, notes and lists.
#[test]
fn no_text_vanishes() {
    for name in [
        "browser",
        "colours",
        "contents",
        "endnotes",
        "invoice",
        "nepalinotes",
        "notes",
        "pictures",
        "signs",
    ] {
        let path = format!("{}/tests/data/{name}.pdf", env!("CARGO_MANIFEST_DIR"));
        let document = Document::open(std::fs::read(path).unwrap()).unwrap();
        let mut renderer = ed_pdf_read::Renderer::new(Arc::new(document.clone()));
        let mut letters: std::collections::BTreeMap<char, i64> = Default::default();
        for page in 0..document.page_count() {
            for part in renderer.parts(page).unwrap().text {
                for c in part.run.text.chars().filter(|c| c.is_alphabetic()) {
                    *letters.entry(c).or_default() += 1;
                }
            }
        }
        for c in words_of(&made(name)).iter().flat_map(|word| word.chars()) {
            if let Some(count) = letters.get_mut(&c) {
                *count -= 1;
            }
        }
        letters.retain(|_, count| *count > 0);
        // Headers and the head of a table come once in the document, and Roman
        // numbers of notes not at all.
        let repeated = matches!(name, "contents" | "endnotes" | "colours");
        assert!(letters.is_empty() || repeated, "{name}: {letters:?}");
    }
}

#[test]
fn nepali_letters_ask_for_their_font() {
    let doc = made("nepalinotes");
    let mut count = 0;
    for paragraph in doc.body().iter().filter_map(|id| doc.paragraph(*id)) {
        let mut from = 0;
        for span in &paragraph.text.spans {
            let text = &paragraph.text.text[from..from + span.len];
            from += span.len;
            if text.chars().any(|c| ('\u{900}'..='\u{97F}').contains(&c)) {
                // Without it Word shows them in a font of its own choice.
                assert_eq!(span.format.complex, Some(true), "{text}");
                count += 1;
            }
        }
    }
    assert!(count > 0);
}
