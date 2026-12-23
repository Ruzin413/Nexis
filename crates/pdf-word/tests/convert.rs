//! Small pages made by hand, with known answers, and damaged ones.

use std::sync::Arc;

use ed_model::doc::{Align, Block, Container, Doc, LineSpacing, NoteKind};
use ed_pdf_read::Document;
use ed_pdf_word::{CellValue, Error, Options, convert, tables};
use proptest::prelude::*;

/// A file with these page contents. The fonts F, B (bold) and H (another
/// family) have letters that are 0.6 of their size wide.
fn file(pages: &[String]) -> Vec<u8> {
    let widths = vec!["600"; 95].join(" ");
    let font = |name: &str| {
        format!(
            "<</Type/Font/Subtype/TrueType/BaseFont/{name}/FirstChar 32/LastChar 126\
             /Widths[{widths}]/Encoding/WinAnsiEncoding>>"
        )
    };
    let kids: Vec<String> = (0..pages.len())
        .map(|i| format!("{} 0 R", 6 + i * 2))
        .collect();
    let mut objects = vec![
        "<</Type/Catalog/Pages 2 0 R>>".to_string(),
        format!(
            "<</Type/Pages/Count {}/Kids[{}]>>",
            pages.len(),
            kids.join(" ")
        ),
        font("Calibri"),
        font("Calibri-Bold"),
        font("Arial"),
    ];
    for (index, content) in pages.iter().enumerate() {
        objects.push(format!(
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents {} 0 R\
             /Resources<</Font<</F 3 0 R/B 4 0 R/H 5 0 R>>>>>>",
            7 + index * 2
        ));
        objects.push(format!(
            "<</Length {}>>stream\n{content}\nendstream",
            content.len()
        ));
    }
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut places = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        places.push(out.len());
        out.extend(format!("{} 0 obj{object}endobj\n", index + 1).bytes());
    }
    let start = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
    for place in places {
        out.extend(format!("{place:010} 00000 n \n").bytes());
    }
    out.extend(
        format!(
            "trailer<</Size {}/Root 1 0 R>>\nstartxref\n{start}\n%%EOF",
            objects.len() + 1
        )
        .bytes(),
    );
    out
}

/// A line of text; `y` counts from the top of the page.
fn line(font: &str, size: f32, x: f32, y: f32, text: &str) -> String {
    let text = text.replace('(', "\\(").replace(')', "\\)");
    format!(
        "BT /{font} {size} Tf 1 0 0 1 {x} {} Tm ({text}) Tj ET\n",
        792.0 - y
    )
}

fn open(pages: &[String]) -> Arc<Document> {
    Arc::new(Document::open(file(pages)).unwrap())
}

fn made(pages: &[String]) -> Doc {
    convert(&open(pages), &Options::default(), &|_| true).unwrap()
}

fn texts(doc: &Doc) -> Vec<(String, String)> {
    let paragraphs = doc.body().iter().filter_map(|id| doc.paragraph(*id));
    let texts = paragraphs.map(|p| {
        (
            p.format.style.clone().unwrap_or_default(),
            p.text.text.clone(),
        )
    });
    texts.collect()
}

/// Two paragraphs over the whole width; a letter is 6.6 points wide.
fn page(heading: &str) -> String {
    let mut out = line("B", 18.0, 72.0, 90.0, heading);
    for (index, text) in [
        "The first line of the text goes on until there is no room for exam-",
        "ples of the next word, and the last line is short.",
        "Another paragraph starts here because the line above it had room at its",
        "end, and it knows that examples are written without a hyphen.",
    ]
    .iter()
    .enumerate()
    {
        let extra = if index > 1 { 8.0 } else { 0.0 };
        out += &line("F", 11.0, 72.0, 120.0 + index as f32 * 13.43 + extra, text);
    }
    out
}

#[test]
fn lines_become_paragraphs_and_headings() {
    let doc = made(&[page("Results")]);
    assert_eq!(
        texts(&doc),
        [
            ("Heading1".into(), "Results".to_string()),
            (
                String::new(),
                "The first line of the text goes on until there is no room for examples of the \
                 next word, and the last line is short."
                    .into()
            ),
            (
                String::new(),
                "Another paragraph starts here because the line above it had room at its end, \
                 and it knows that examples are written without a hyphen."
                    .into()
            ),
        ]
    );
    let normal = &doc.styles["Normal"];
    assert_eq!(normal.para.space_after, Some(160));
    // 13.43 points is one line of Calibri.
    assert_eq!(normal.para.line_spacing, Some(LineSpacing::Auto(240)));
    assert_eq!(normal.chars.size, Some(22));
    assert_eq!((doc.page.left, doc.page.width), (1440, 12240));
}

#[test]
fn headers_and_page_numbers_are_told_from_the_text() {
    let pages: Vec<String> = (1..=4)
        .map(|n| {
            page(&format!("Part {}", ["one", "two", "three", "four"][n - 1]))
                + &line("F", 9.0, 72.0, 40.0, "Yearly report")
                + &line("F", 9.0, 292.5, 760.0, &format!("{n} / 4"))
        })
        .collect();
    let doc = made(&pages);
    assert!(
        texts(&doc)
            .iter()
            .all(|(_, text)| !text.contains("Yearly") && !text.contains('/'))
    );
    let headers: Vec<(String, usize, Option<Align>)> = doc
        .headers()
        .into_iter()
        .flat_map(|place| doc.children(Container::Header(place)).unwrap().to_vec())
        .map(|id| {
            let paragraph = doc.paragraph(id).unwrap();
            let text = paragraph.text.text.replace('\u{FFFC}', "#");
            let align = paragraph.format.align.clone();
            (text, paragraph.text.objects.len(), align)
        })
        .collect();
    assert_eq!(
        headers,
        [
            ("Yearly report".to_string(), 0, None),
            ("# / #".to_string(), 2, Some(Align::Center))
        ]
    );
}

#[test]
fn lists_get_numbers_that_count() {
    let mut content = line("F", 11.0, 72.0, 80.0, "What to do:");
    for (index, (x, label, text)) in [
        (90.0, "1.", "Open the door"),
        (90.0, "2.", "Look around"),
        (108.0, "a\\)", "to the left"),
        (108.0, "b\\)", "to the right"),
        (90.0, "3.", "Close it"),
    ]
    .iter()
    .enumerate()
    {
        let y = 80.0 + 14.0 * (index + 1) as f32;
        let label = label.replace('\\', "");
        content += &line("F", 11.0, *x, y, &label);
        content += &line("F", 11.0, x + 18.0, y, text);
    }
    content += &line("F", 11.0, 72.0, 164.0, "2024. was a good year.");
    let doc = made(&[content]);
    let labels = doc.list_labels();
    let lines: Vec<(Option<String>, String)> = doc
        .body()
        .iter()
        .map(|id| {
            (
                labels.get(id).cloned(),
                doc.paragraph(*id).unwrap().text.text.clone(),
            )
        })
        .collect();
    let label = |label: &str, text: &str| (Some(label.to_string()), text.to_string());
    assert_eq!(
        lines,
        [
            (None, "What to do:".into()),
            label("1.", "Open the door"),
            label("2.", "Look around"),
            label("a)", "to the left"),
            label("b)", "to the right"),
            label("3.", "Close it"),
            (None, "2024. was a good year.".into()),
        ]
    );
}

fn ruled_table() -> String {
    let mut content = String::new();
    // Three rows and columns; the first row is one cell.
    for y in [100.0, 120.0, 140.0, 160.0] {
        content += &format!("72 {} 300 0.5 re f\n", 792.0 - y);
    }
    for (x, from) in [
        (72.0, 100.0),
        (172.0, 120.0),
        (272.0, 120.0),
        (372.0, 100.0),
    ] {
        content += &format!("{x} {} 0.5 {} re f\n", 792.0 - 160.0, 160.0 - from);
    }
    let cells = [
        (78.0, 114.0, "Accounts"),
        (78.0, 134.0, "Water"),
        (178.0, 134.0, "1,200.50"),
        (278.0, 134.0, "(12%)"),
        (78.0, 154.0, "007"),
        (278.0, 154.0, "Rs. 1,20,000"),
    ];
    for (x, y, text) in cells {
        content += &line("F", 11.0, x, y, text);
    }
    content
}

#[test]
fn tables_become_cells() {
    let found = tables(&open(&[ruled_table()]), &Options::default(), &|_| true).unwrap();
    assert_eq!(found.len(), 1);
    let text = |text: &str| CellValue::Text(text.into());
    let number = |value, text: &str| CellValue::Number {
        value,
        text: text.into(),
    };
    assert_eq!(
        found[0].rows,
        [
            [text("Accounts"), CellValue::Empty, CellValue::Empty],
            [
                text("Water"),
                number(1200.5, "1,200.50"),
                number(-0.12, "(12%)")
            ],
            [
                text("007"),
                CellValue::Empty,
                number(120_000.0, "Rs. 1,20,000")
            ],
        ]
    );
    assert_eq!(found[0].joined, [[0, 0, 1, 3]]);

    let doc = made(&[ruled_table()]);
    let Some(Block::Table(table)) = doc.block(doc.body()[0]) else {
        panic!("no table");
    };
    let spans: Vec<Vec<u32>> = table
        .rows
        .iter()
        .map(|row| row.cells.iter().map(|cell| cell.span).collect())
        .collect();
    assert_eq!(spans, [vec![3], vec![1; 3], vec![1; 3]]);
}

#[test]
fn stopping_ends_with_an_error() {
    let pages = vec![page("Results"); 3];
    let result = convert(&open(&pages), &Options::default(), &|done| done < 2);
    assert_eq!(result, Err(Error::Stopped));
}

#[test]
fn an_empty_page_is_an_empty_document() {
    let doc = made(&[String::new()]);
    assert_eq!(texts(&doc), [(String::new(), String::new())]);
}

fn operator() -> impl Strategy<Value = String> {
    let number = prop_oneof![
        4 => (-50i32..800).prop_map(|v| v.to_string()),
        1 => prop::sample::select(vec!["1e9", "-99999999999", "0.0001", "nan"]).prop_map(String::from),
    ];
    let font = prop::sample::select(vec!["F", "B", "H", "none"]);
    let text = prop::sample::select(vec![
        "1.",
        "a\\)",
        "-",
        "\\225",
        "Word",
        "word- ",
        " ",
        "12,5",
        "x\\001",
        "....................",
    ]);
    prop_oneof![
        6 => (font, 1..40, prop::collection::vec(number.clone(), 2), prop::collection::vec(text, 1..5))
            .prop_map(|(font, size, at, text)| format!(
                "BT /{font} {size} Tf {} {} Td ({}) Tj ET", at[0], at[1], text.join(" ")
            )),
        3 => prop::collection::vec(number.clone(), 4)
            .prop_map(|v| format!("{} re f", v.join(" "))),
        2 => (prop::collection::vec(number.clone(), 2), 1..500)
            .prop_map(|(v, w)| format!("{} {w} 0.5 re f", v.join(" "))),
        2 => (prop::collection::vec(number.clone(), 2), 1..500)
            .prop_map(|(v, h)| format!("{} 0.5 {h} re f", v.join(" "))),
        1 => (prop::collection::vec(number, 2)).prop_map(|at| format!(
            "q {TURNED} BT /F 12 Tf {} {} Td (Word) Tj ET Q", at[0], at[1]
        )),
    ]
}

const TURNED: &str = "0.7 -0.7 0.7 0.7 0 0 cm";

/// What makes a drawing of a page: a curve, or areas that are not upright.
fn drawing() -> impl Strategy<Value = String> {
    prop_oneof![
        prop::collection::vec(-50i32..800, 8).prop_map(|v| {
            let to: Vec<String> = v[2..].iter().map(i32::to_string).collect();
            format!("{} {} m {} c S", v[0], v[1], to.join(" "))
        }),
        Just(TURNED.to_string()),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(100))]

    #[test]
    fn any_page_makes_a_document(
        pages in prop::collection::vec(prop::collection::vec(operator(), 0..40), 1..4),
        // Painting drawings takes long without optimization, so few have one.
        drawing in prop::option::weighted(0.1, (drawing(), any::<prop::sample::Index>())),
    ) {
        let mut pages = pages;
        if let Some((drawing, at)) = drawing {
            let at = at.index(pages[0].len() + 1);
            pages[0].insert(at, drawing);
        }
        let pages: Vec<String> = pages.iter().map(|page| page.join("\n")).collect();
        let doc = made(&pages);
        // It can be saved and opened again.
        let bytes = ed_docx::save_new(&doc).unwrap();
        ed_docx::open(&bytes).unwrap();
        tables(&open(&pages), &Options::default(), &|_| true).unwrap();
    }

    #[test]
    fn damaged_files_do_no_harm(cuts in prop::collection::vec((0usize..6000, any::<u8>()), 1..20)) {
        let mut data = file(&[page("Results"), ruled_table()]);
        for (at, byte) in cuts {
            let at = at % data.len();
            data[at] = byte;
        }
        if let Ok(document) = Document::open(data) {
            let document = Arc::new(document);
            let _ = convert(&document, &Options::default(), &|_| true);
        }
    }
}

/// Small raised letters at `x` and the baseline `y` of the others.
fn raised(x: f32, y: f32, text: &str) -> String {
    line("F", 6.5, x, y - 4.0, text)
}

fn rule(y: f32, width: f32) -> String {
    format!("72 {} {width} 0.6 re f\n", 792.0 - y)
}

/// A line of text with a raised part behind it and more text.
fn with_raised(y: f32, before: &str, up: &str, after: &str) -> String {
    let x = 72.0 + before.len() as f32 * 6.6;
    let end = x + up.len() as f32 * 3.9;
    line("F", 11.0, 72.0, y, before) + &raised(x, y, up) + &line("F", 11.0, end, y, after)
}

/// A line of a note.
fn note(y: f32, label: &str, text: &str) -> String {
    let start = if label.is_empty() { 0.0 } else { 6.0 };
    raised(72.0, y, label) + &line("F", 9.0, 72.0 + start, y, text)
}

#[test]
fn footnotes_are_told_from_powers_and_go_on_over_a_page() {
    let first = with_raised(90.0, "The field is 20 m", "2", " wide and the 1") // 1st
        + &with_raised(118.0, "Others saw it too", "1", ", in the spring.")
        + &with_raised(150.0, "Nobody asked them", "2", " why it was so.")
        + &line("F", 11.0, 72.0, 180.0, "The page ends here.")
        + &rule(640.0, 144.0)
        + &note(655.0, "1", "Told by a farmer.")
        + &note(
            667.0,
            "2",
            "This note is long and goes on over the end of the page because there is much to say",
        );
    let second = line("F", 11.0, 72.0, 90.0, "More text stands on the next page.")
        + &with_raised(118.0, "It has a note too", "3", ".")
        + &line("F", 11.0, 72.0, 150.0, "Then it ends.")
        + &rule(640.0, 468.0)
        + &note(655.0, "", "and no more room there.")
        + &note(667.0, "3", "Seen later.");
    let doc = made(&[first, second]);
    let doc = ed_docx::open(&ed_docx::save_new(&doc).unwrap()).unwrap().0;
    let notes = doc.note_refs(NoteKind::Footnote);
    let notes: Vec<(String, Vec<String>)> = notes
        .into_iter()
        .map(|note| {
            let ids = doc.children(Container::Note(note.id)).unwrap();
            let texts = ids.iter().map(|id| {
                let text = &doc.paragraph(*id).unwrap().text.text;
                text.replace('\u{FFFC}', "").trim().to_string()
            });
            (note.label, texts.collect())
        })
        .collect();
    let long = "This note is long and goes on over the end of the page because there is much to \
                say and no more room there.";
    assert_eq!(
        notes,
        [
            ("1".to_string(), vec!["Told by a farmer.".to_string()]),
            ("2".into(), vec![long.into()]),
            ("3".into(), vec!["Seen later.".into()]),
        ]
    );
    let body: Vec<String> = texts(&doc).into_iter().map(|text| text.1).collect();
    assert_eq!(body[0], "The field is 20 m2 wide and the 1");
    assert_eq!(body[1], "Others saw it too\u{FFFC}, in the spring.");
    assert_eq!(body.last().unwrap(), "Then it ends.");
}

#[test]
fn raised_numbers_without_a_note_stay_text() {
    let doc = made(&[with_raised(90.0, "Take 5 cm", "3", " of water.")
        + &line("F", 11.0, 72.0, 120.0, "Then wait.")
        + &line("F", 9.0, 72.0, 700.0, "Small print without a number.")]);
    assert!(doc.note_refs(NoteKind::Footnote).is_empty());
    assert_eq!(texts(&doc)[0].1, "Take 5 cm3 of water.");
}

/// The limit is for GitHub's computer and unoptimised code; what users have
/// takes about a second.
#[test]
fn three_hundred_pages_take_less_than_twenty_seconds() {
    // Numbers as letters: lines that differ in their numbers only and stand
    // at one place are headers.
    let word = |number: usize| -> String {
        let digits = number.to_string().into_bytes().into_iter();
        digits
            .map(|digit| char::from(digit - b'0' + b'k'))
            .collect()
    };
    let pages: Vec<String> = (0..300)
        .map(|page| {
            let lines = (0..46).map(|index| {
                let text = format!(
                    "Page {} has line {} with words that say little, as others do",
                    word(page),
                    word(index)
                );
                line("F", 11.0, 72.0, 80.0 + index as f32 * 13.43, &text)
            });
            lines.collect()
        })
        .collect();
    let document = open(&pages);
    let start = std::time::Instant::now();
    let doc = convert(&document, &Options::default(), &|_| true).unwrap();
    let took = start.elapsed();
    println!("300 pages in {took:.1?}");
    let all: String = texts(&doc).into_iter().map(|text| text.1 + " ").collect();
    let last = format!("Page {} has line {} with", word(299), word(45));
    assert!(all.contains(&last));
    assert_eq!(all.matches("words that say little").count(), 300 * 46);
    assert!(took.as_secs() < 20, "{took:?}");
}

#[test]
fn letters_that_stand_apart_are_still_words() {
    let spaced = line("F", 11.0, 72.0, 90.0, "VALLEY NEWS").replace("BT ", "BT 3 Tc ");
    let plain = line("F", 11.0, 72.0, 130.0, "Then the text goes on.").replace("BT ", "BT 0 Tc ");
    let doc = made(&[spaced + &plain]);
    let found = texts(&doc);
    assert_eq!(found[0].1, "VALLEY NEWS");
    let spacings = doc.body().iter().filter_map(|id| doc.paragraph(*id));
    let spacings: Vec<_> = spacings.map(|p| p.text.spans[0].format.spacing).collect();
    assert_eq!(spacings, [Some(60), None]);
}
