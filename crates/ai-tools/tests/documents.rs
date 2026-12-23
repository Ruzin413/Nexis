//! The Word and slide tools against known values: what they read, what
//! accepting their suggestions does, and what they refuse.

use ed_ai_tools::{SlideTools, WordSelection, WordTools};
use ed_model::doc::{
    Align, Block, BlockId, Cell, CharFormat, Container, Doc, Inline, Opaque, ParaFormat, Paragraph,
    Pos, RichText, Row, Style, StyleKind, Table, Theme,
};
use ed_model::doc_ops::DocOp;
use ed_model::history::{Document, History};
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    AutoShape, Background, Geometry, Layout, Master, Placeholder, PlaceholderKind, Presentation,
    Shape, ShapeId, ShapeKind, SlideId, SlideSize, TextBody, TextLoc,
};
use ed_model::suggest::{SuggestError, Suggestions};
use proptest::prelude::*;
use serde_json::{Map, Value, json};

fn bold() -> CharFormat {
    CharFormat {
        bold: Some(true),
        ..CharFormat::default()
    }
}

fn styled(id: &str) -> ParaFormat {
    ParaFormat {
        style: Some(id.into()),
        ..ParaFormat::default()
    }
}

/// Heading, "Pay **now** please", Devanagari, a paragraph with a field, a
/// table with one cell, and a last line.
fn document() -> (Doc, Vec<BlockId>) {
    let mut doc = Doc::new();
    let first = doc.body()[0];
    for (id, name, default) in [
        ("Normal", "Normal", true),
        ("H1", "heading 1", false),
        ("H2", "heading 2", false),
    ] {
        let mut s = Style::new(id, name, StyleKind::Paragraph);
        s.is_default = default;
        doc.styles.insert(id.into(), s);
    }
    let mut add = |c: Container, p: Paragraph| doc.append(c, Block::Paragraph(p)).unwrap();
    let mut ids = vec![add(Container::Body, Paragraph::new("Bills", styled("H1")))];
    let mut text = RichText::plain("Pay ", CharFormat::default());
    text.push_str("now", bold());
    text.push_str(" please", CharFormat::default());
    let format = ParaFormat {
        align: Some(Align::Justify),
        ..ParaFormat::default()
    };
    ids.push(add(Container::Body, Paragraph { text, format }));
    ids.push(add(
        Container::Body,
        Paragraph::new("नमस्ते संसार, नमस्ते नेपाल", ParaFormat::default()),
    ));
    let mut text = RichText::plain("Page ", CharFormat::default());
    text.push_object(
        Inline::Opaque(Opaque {
            kind: "field".into(),
            text: "3".into(),
            raw: "<x/>".into(),
        }),
        CharFormat::default(),
    );
    ids.push(add(
        Container::Body,
        Paragraph {
            text,
            format: ParaFormat::default(),
        },
    ));
    let cell = doc.new_cell_id();
    let table = Table {
        grid: vec![2000],
        rows: vec![Row {
            cells: vec![Cell::new(cell)],
            origin: None,
        }],
        origin: None,
    };
    ids.push(
        doc.append(Container::Body, Block::Table(table.clone()))
            .unwrap(),
    );
    let mut add = |c: Container, p: Paragraph| doc.append(c, Block::Paragraph(p)).unwrap();
    ids.push(add(
        Container::Cell(cell),
        Paragraph::new("चिया", ParaFormat::default()),
    ));
    ids.push(add(
        Container::Body,
        Paragraph::new("The end", ParaFormat::default()),
    ));
    doc.apply(&DocOp::DeleteBlocks { first, count: 1 }).unwrap();
    (doc, ids)
}

fn body_texts(doc: &Doc) -> Vec<String> {
    doc.body()
        .iter()
        .map(|b| {
            doc.paragraph(*b)
                .map_or("(table)".into(), |p| p.text.text.clone())
        })
        .collect()
}

/// Makes the calls, all of which must work, then accepts every suggestion
/// and checks that one undo brings the document back.
fn accept_word(calls: &[(&str, Value)]) -> (Doc, Vec<String>) {
    let (mut doc, _) = document();
    let before = doc.clone();
    let mut list = Suggestions::new();
    let mut tools = WordTools::new(doc.clone(), &mut list, "AI");
    for (name, args) in calls {
        tools
            .call(name, &args.to_string())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    let labels = tools.proposals().iter().map(|p| p.label.clone()).collect();
    let expected = tools.scratch().clone();
    let mut history = History::new();
    list.accept_all(&mut doc, &mut history).unwrap();
    assert_eq!(doc, expected);
    let after = doc.clone();
    assert!(history.undo(&mut doc).unwrap());
    assert_eq!(doc, before);
    (after, labels)
}

fn word_error(name: &str, args: Value) -> String {
    let (doc, _) = document();
    let mut list = Suggestions::new();
    let mut tools = WordTools::new(doc.clone(), &mut list, "AI");
    let e = tools.call(name, &args.to_string()).unwrap_err();
    assert_eq!(tools.scratch(), &doc, "{name} changed the copy");
    assert!(tools.proposals().is_empty() && list.is_empty());
    e
}

#[test]
fn the_document_is_read_with_ids() {
    let (doc, ids) = document();
    let mut list = Suggestions::new();
    let mut tools = WordTools::new(doc, &mut list, "AI");
    let outline = tools.call("get_outline", "").unwrap();
    assert_eq!(outline["blocks"], 6);
    // Bills; Pay now please; four Devanagari words; Page and its field;
    // the cell; The end.
    assert_eq!(outline["words"], 13);
    assert_eq!(
        outline["headings"],
        json!([{"id": ids[0].0, "level": 1, "text": "Bills"}])
    );
    assert_eq!(
        outline["paragraph_styles"],
        json!(["heading 1", "heading 2", "Normal"])
    );

    let all = tools.call("read_blocks", "{}").unwrap();
    assert_eq!(all["blocks"].as_array().unwrap().len(), 6);
    assert_eq!(all.get("next_block"), None);
    assert_eq!(all["blocks"][0]["style"], "heading 1");
    assert_eq!(
        all["blocks"][1]["formatting"],
        json!([{"bold": true, "text": "now"}])
    );
    assert_eq!(all["blocks"][3]["text"], "Page \u{FFFC}");
    assert_eq!(
        all["blocks"][4]["table_rows"],
        json!([[[{"id": ids[5].0, "text": "चिया"}]]])
    );

    let some = tools
        .call(
            "read_blocks",
            &json!({"from": ids[1].0, "count": 1}).to_string(),
        )
        .unwrap();
    assert_eq!(some["blocks"][0]["text"], "Pay now please");
    assert_eq!(some["next_block"], ids[2].0);

    let found = tools.call("find", r#"{"query": "नमस्ते"}"#).unwrap();
    assert_eq!(found["matches"][0]["id"], ids[2].0);
    assert_eq!(found["matches"][0]["count"], 2);
    let found = tools.call("find", r#"{"query": "PAY"}"#).unwrap();
    assert_eq!(found["blocks_with_matches"], 1);
    let found = tools
        .call("find", r#"{"query": "PAY", "match_case": true}"#)
        .unwrap();
    assert_eq!(found["blocks_with_matches"], 0);
}

#[test]
fn the_selection_is_described_not_the_whole_text() {
    let (doc, ids) = document();
    let mut list = Suggestions::new();
    let tools = WordTools::new(doc, &mut list, "AI");
    let sel = |a: Pos, b: Pos| tools.selection_json(&WordSelection { from: a, to: b });
    assert_eq!(
        sel(Pos::new(ids[1], 4), Pos::new(ids[2], 18)),
        json!({"blocks": [ids[1].0, ids[2].0], "text": "now please\nनमस्ते"})
    );
    let caret = Pos::new(ids[0], 2);
    assert_eq!(sel(caret, caret), json!({"cursor_in_block": ids[0].0}));
    let gone = Pos::new(BlockId(999), 0);
    assert_eq!(sel(gone, gone), Value::Null);
}

#[test]
fn replaced_text_keeps_the_formatting_of_the_rest() {
    let (_, ids) = document();
    let (doc, labels) = accept_word(&[(
        "replace_text",
        json!({"block": ids[1].0, "text": "Pay now, or pay now please thanks"}),
    )]);
    assert_eq!(labels, ["Change text in “Pay now please”"]);
    let p = doc.paragraph(ids[1]).unwrap();
    assert_eq!(p.text.text, "Pay now, or pay now please thanks");
    assert_eq!(p.format.align, Some(Align::Justify));
    p.text.check().unwrap();

    let (doc, _) = accept_word(&[(
        "replace_text",
        json!({"block": ids[1].0, "text": "Send now thanks"}),
    )]);
    let p = doc.paragraph(ids[1]).unwrap();
    assert_eq!(p.text.text, "Send now thanks");
    let mut expected = RichText::plain("Send ", CharFormat::default());
    expected.push_str("now", bold());
    expected.push_str(" thanks", CharFormat::default());
    assert_eq!(p.text, expected);

    // Only the second word of the Devanagari line, in a table cell too.
    let (doc, _) = accept_word(&[
        (
            "replace_text",
            json!({"block": ids[2].0, "find": "संसार", "text": "साथी"}),
        ),
        ("replace_text", json!({"block": ids[5].0, "text": "कफी"})),
        (
            "replace_text",
            json!({"block": ids[3].0, "text": "On page \u{FFFC}"}),
        ),
    ]);
    assert_eq!(
        doc.paragraph(ids[2]).unwrap().text.text,
        "नमस्ते साथी, नमस्ते नेपाल"
    );
    assert_eq!(doc.paragraph(ids[5]).unwrap().text.text, "कफी");
    assert_eq!(doc.paragraph(ids[3]).unwrap().text.objects.len(), 1);
}

#[test]
fn paragraphs_are_inserted_styled_formatted_and_deleted() {
    let (_, ids) = document();
    let (doc, labels) = accept_word(&[
        (
            "insert_paragraphs",
            json!({"after": ids[1].0, "paragraphs": [{"text": "Next", "style": "Heading 2"}, "पहिलो\nदोस्रो"]}),
        ),
        (
            "insert_paragraphs",
            json!({"before": ids[0].0, "paragraphs": ["Top"]}),
        ),
        ("insert_paragraphs", json!({"paragraphs": ["Bottom"]})),
        ("delete_blocks", json!({"blocks": [ids[3].0, ids[2].0]})),
        (
            "set_paragraph_style",
            json!({"blocks": [ids[6].0], "style": "heading 1", "align": "center"}),
        ),
        (
            "format_text",
            json!({"blocks": [ids[1].0, ids[5].0], "italic": true, "size": 10.5, "color": "#C00000"}),
        ),
        (
            "format_text",
            json!({"blocks": [ids[1].0], "find": "please", "highlight": "yellow"}),
        ),
    ]);
    assert_eq!(
        labels[0..4],
        [
            "Insert 3 paragraphs after “Pay now please”",
            "Insert a paragraph before “Bills”",
            "Insert a paragraph after “The end”",
            "Delete 2 blocks",
        ]
    );
    assert_eq!(
        body_texts(&doc),
        [
            "Top",
            "Bills",
            "Pay now please",
            "Next",
            "पहिलो",
            "दोस्रो",
            "(table)",
            "The end",
            "Bottom"
        ]
    );
    let format = |i: usize| doc.paragraph(doc.body()[i]).unwrap().format.clone();
    assert_eq!(format(3), styled("H2"));
    // Beside justified text, new text is justified; beside a heading, plain.
    assert_eq!(format(4).align, Some(Align::Justify));
    assert_eq!(format(0), ParaFormat::default());
    assert_eq!(format(7).style.as_deref(), Some("H1"));
    assert_eq!(format(7).align, Some(Align::Center));
    let p = &doc.paragraph(ids[1]).unwrap().text;
    let now = p.format_at(4).unwrap();
    assert_eq!((now.bold, now.italic), (Some(true), Some(true)));
    assert_eq!((now.size, now.size_cs), (Some(21), Some(21)));
    assert_eq!(p.format_at(0).unwrap().bold, None);
    assert_eq!(p.format_at(0).unwrap().highlight, None);
    assert!(p.format_at(8).unwrap().highlight.is_some());
    // Devanagari takes the complex-script half of the property.
    let tea = &doc.paragraph(ids[5]).unwrap().text;
    assert_eq!(tea.format_at(0).unwrap().italic_cs, Some(true));
}

#[test]
fn text_takes_the_place_of_a_blank_document() {
    let mut doc = Doc::new();
    let mut list = Suggestions::new();
    let mut tools = WordTools::new(doc.clone(), &mut list, "AI");
    tools
        .call("insert_paragraphs", r#"{"paragraphs": ["एक", "दुई"]}"#)
        .unwrap();
    list.accept_all(&mut doc, &mut History::new()).unwrap();
    assert_eq!(body_texts(&doc), ["एक", "दुई"]);
}

#[test]
fn a_stale_word_suggestion_is_a_conflict() {
    let (mut doc, ids) = document();
    let mut list = Suggestions::new();
    let mut tools = WordTools::new(doc.clone(), &mut list, "AI");
    let args = |v: Value| v.to_string();
    tools
        .call(
            "replace_text",
            &args(json!({"block": ids[1].0, "text": "Pay later"})),
        )
        .unwrap();
    tools
        .call(
            "insert_paragraphs",
            &args(json!({"after": ids[0].0, "paragraphs": ["New"]})),
        )
        .unwrap();
    let (change, insert) = (tools.proposals()[0].id, tools.proposals()[1].id);
    let mut history = History::new();
    // The user types in the paragraph, and adds one of their own elsewhere.
    history
        .apply(
            &mut doc,
            "Typing",
            &DocOp::insert_text(Pos::new(ids[1], 0), "Do ", CharFormat::default()),
        )
        .unwrap();
    let own = doc.new_block_id();
    history
        .apply(
            &mut doc,
            "Enter",
            &DocOp::insert_paragraph(Container::Body, Some(ids[6]), own, Paragraph::default()),
        )
        .unwrap();
    let before = doc.clone();
    let e = list.accept(change, &mut doc, &mut history).unwrap_err();
    assert!(matches!(e, SuggestError::Conflict(_)), "{e}");
    assert_eq!(doc, before);
    // The other suggestion's ids do not meet the user's.
    list.accept(insert, &mut doc, &mut history).unwrap();
    assert_eq!(body_texts(&doc)[..3], ["Bills", "New", "Do Pay now please"]);
}

#[test]
fn bad_word_arguments_are_explained() {
    let (_, ids) = document();
    let has = |name: &str, args: Value, part: &str| {
        let e = word_error(name, args);
        assert!(e.contains(part), "{name}: {e}");
    };
    let b = ids[1].0;
    has(
        "replace_text",
        json!({"block": 999, "text": "x"}),
        "no block with id 999",
    );
    has(
        "replace_text",
        json!({"block": ids[4].0, "text": "x"}),
        "is a table",
    );
    has(
        "replace_text",
        json!({"block": b, "text": "a\nb"}),
        "insert_paragraphs",
    );
    has(
        "replace_text",
        json!({"block": b, "text": "Pay now please"}),
        "already reads so",
    );
    has(
        "replace_text",
        json!({"block": b, "text": "a\u{1}"}),
        "U+0001",
    );
    has(
        "replace_text",
        json!({"block": ids[3].0, "text": "Page"}),
        "U+FFFC",
    );
    has(
        "replace_text",
        json!({"block": b, "find": "zebra", "text": "x"}),
        "not found",
    );
    has(
        "replace_text",
        json!({"block": ids[2].0, "find": "नमस्ते", "text": "x"}),
        "2 times",
    );
    // Half a letter is not found.
    has(
        "replace_text",
        json!({"block": ids[2].0, "find": "संस", "text": "x"}),
        "not found",
    );
    has("replace_text", json!({"block": b}), "missing field `text`");
    has(
        "insert_paragraphs",
        json!({"paragraphs": [{"text": "x", "style": "Fancy"}]}),
        "heading 1, heading 2, Normal",
    );
    has("insert_paragraphs", json!({"paragraphs": []}), "empty");
    has(
        "insert_paragraphs",
        json!({"paragraphs": ["x"], "after": b, "before": b}),
        "not both",
    );
    let body: Vec<u64> = [0, 1, 2, 3, 6].map(|i: usize| ids[i].0).to_vec();
    has(
        "delete_blocks",
        json!({"blocks": body}),
        "at least one paragraph",
    );
    has(
        "delete_blocks",
        json!({"blocks": [ids[5].0]}),
        "at least one paragraph",
    );
    has(
        "set_paragraph_style",
        json!({"blocks": [b]}),
        "Give a style",
    );
    has(
        "format_text",
        json!({"blocks": [b]}),
        "at least one property",
    );
    has(
        "format_text",
        json!({"blocks": [b], "size": 0}),
        "from 1 to 1638",
    );
    has(
        "format_text",
        json!({"blocks": [b], "color": "reddish"}),
        "#RRGGBB",
    );
    has("set_cells", json!({}), "no tool named");
}

#[test]
fn many_changes_in_one_call() {
    let (_, ids) = document();
    let [bills, pay, hello, _, _, tea, end] = ids[..] else {
        panic!()
    };
    let (doc, labels) = accept_word(&[
        (
            "replace_text",
            json!({"changes": [
                {"block": pay.0, "find": "Pay", "text": "Send"},
                {"block": tea.0, "text": "कफी"},
                {"block": pay.0, "find": "please", "text": "today"},
            ]}),
        ),
        (
            "set_paragraph_style",
            json!({"changes": [
                {"blocks": [hello.0, end.0], "style": "Heading2"},
                {"blocks": [bills.0], "align": "center"},
            ]}),
        ),
        (
            "format_text",
            json!({"changes": [
                {"blocks": [end.0], "bold": true},
                {"blocks": [hello.0], "find": "नेपाल", "italic": true},
            ]}),
        ),
    ]);
    assert_eq!(labels.len(), 6);
    assert_eq!(labels[0], "Change text in “Pay now please”");
    let mut expected = RichText::plain("Send ", CharFormat::default());
    expected.push_str("now", bold());
    expected.push_str(" today", CharFormat::default());
    assert_eq!(doc.paragraph(pay).unwrap().text, expected);
    assert_eq!(doc.paragraph(tea).unwrap().text.text, "कफी");
    for id in [hello, end] {
        assert_eq!(doc.paragraph(id).unwrap().format, styled("H2"));
    }
    let bills = &doc.paragraph(bills).unwrap().format;
    assert_eq!(
        (bills.style.as_deref(), bills.align.clone()),
        (Some("H1"), Some(Align::Center))
    );
}

#[test]
fn a_change_that_cannot_be_made_does_not_stop_the_others() {
    let (doc, ids) = document();
    let mut list = Suggestions::new();
    let mut tools = WordTools::new(doc, &mut list, "AI");
    let args = json!({"changes": [
        {"block": ids[1].0, "find": "zebra", "text": "x"},
        {"block": ids[6].0, "text": "Finish"},
        {"block": 999, "text": "x"},
    ]});
    let done = tools.call("replace_text", &args.to_string()).unwrap();
    assert_eq!(done["suggestions"].as_array().unwrap().len(), 1);
    assert_eq!(done["suggestions"][0]["reads_now"], "Finish");
    let failed = done["not_done"].as_array().unwrap();
    assert!(
        failed[0].as_str().unwrap().starts_with("Change 1: "),
        "{done}"
    );
    assert!(failed[1].as_str().unwrap().contains("no block with id 999"));
    assert_eq!(tools.proposals().len(), 1);
}

// ---------------------------------------------------------------------------
// Slides

fn placeholder(kind: PlaceholderKind, index: u32) -> Shape {
    let mut s = Shape::new(
        ShapeId(0),
        "",
        ShapeKind::Auto(AutoShape {
            geometry: Geometry::Rect,
            text: Some(TextBody::default()),
            text_box: false,
            connector: false,
        }),
    );
    s.placeholder = Some(Placeholder { kind, index });
    s
}

/// Two slides, "Plan" and "अन्त्य", on a layout with a title and a body. The
/// first body reads "One **now**" and, one level in, "दुई".
fn deck() -> (Presentation, Vec<SlideId>, u64) {
    let mut pres = Presentation::new(SlideSize::WIDESCREEN);
    let master = pres.add_master(Master::new(Theme::default()));
    let mut shapes = vec![
        placeholder(PlaceholderKind::Title, 0),
        placeholder(PlaceholderKind::Body, 1),
        placeholder(PlaceholderKind::Footer, 2),
    ];
    for (i, s) in shapes.iter_mut().enumerate() {
        s.id = ShapeId(500 + i as u64);
    }
    let layout = pres
        .add_layout(Layout {
            name: "Title and Content".into(),
            kind: None,
            master,
            background: Background::Inherit,
            shapes,
            show_master_shapes: true,
            color_map: None,
            source: None,
        })
        .unwrap();
    let mut slides = Vec::new();
    for title in ["Plan", "अन्त्य"] {
        let op = pres.add_slide(layout, slides.len()).unwrap();
        let SlideOp::InsertSlide { id, slide, .. } = &op else {
            panic!()
        };
        let (id, shape) = (*id, slide.shapes[0].id);
        pres.apply(&op).unwrap();
        pres.apply(&SlideOp::SetText {
            loc: TextLoc::shape(id, shape),
            body: Some(Box::new(TextBody::plain(title))),
        })
        .unwrap();
        slides.push(id);
    }
    let shape = pres.slide(slides[0]).unwrap().shapes[1].id;
    let mut body = TextBody::plain("One \nदुई");
    body.paragraphs[0].text.push_str("now", bold());
    body.paragraphs[1].format.level = Some(1);
    pres.apply(&SlideOp::SetText {
        loc: TextLoc::shape(slides[0], shape),
        body: Some(Box::new(body)),
    })
    .unwrap();
    (pres, slides, layout.0)
}

fn shape_of(pres: &Presentation, slide: SlideId, i: usize) -> u64 {
    pres.slide(slide).unwrap().shapes[i].id.0
}

fn titles(pres: &Presentation) -> Vec<String> {
    pres.slide_ids()
        .iter()
        .map(|id| pres.slide(*id).unwrap().title().unwrap())
        .collect()
}

#[test]
fn slides_are_read_with_ids() {
    let (pres, slides, layout) = deck();
    let body = shape_of(&pres, slides[0], 1);
    let mut list = Suggestions::new();
    let mut tools = SlideTools::new(pres, &mut list, "AI");
    let outline = tools.call("get_outline", "{}").unwrap();
    assert_eq!(
        outline["slides"][1],
        json!({"id": slides[1].0, "number": 2, "title": "अन्त्य", "shapes": 2})
    );
    assert_eq!(
        outline["layouts"],
        json!([{"id": layout, "name": "Title and Content", "places": ["title", "text"]}])
    );
    let slide = tools
        .call("read_slide", &json!({"slide": slides[0].0}).to_string())
        .unwrap();
    assert_eq!(
        slide["shapes"][1],
        json!({"shape": body, "name": "", "place": "text",
               "paragraphs": ["One now", {"text": "दुई", "level": 1}]})
    );
    let found = tools.call("find", r#"{"query": "दुई"}"#).unwrap();
    assert_eq!(found["matches"][0]["shape"], body);
    assert_eq!(
        tools.place_json(Some(slides[1]), &[ShapeId(body)]),
        json!({"slide": slides[1].0, "number": 2})
    );
}

#[test]
fn slides_are_added_changed_and_deleted_as_suggestions() {
    let (mut pres, slides, layout) = deck();
    let before = pres.clone();
    let body = shape_of(&pres, slides[0], 1);
    let mut list = Suggestions::new();
    let mut tools = SlideTools::new(pres.clone(), &mut list, "AI");
    let mut call = |name: &str, args: Value| tools.call(name, &args.to_string()).unwrap();
    let added = call(
        "add_slide",
        json!({"layout": layout, "after": slides[0].0, "title": "नयाँ योजना",
               "content": [["First", {"text": "Detail", "level": 1}]]}),
    );
    call(
        "set_text",
        json!({"slide": slides[0].0, "shape": body, "paragraphs": ["Zero", "Once now", "दुई", "तीन"]}),
    );
    call("delete_slide", json!({"slide": slides[1].0}));
    let labels: Vec<&str> = tools.proposals().iter().map(|p| p.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "Add slide 2 “नयाँ योजना”",
            "Change text on slide 1",
            "Delete slide 3 “अन्त्य”"
        ]
    );
    let expected = tools.scratch().clone();
    assert_eq!(pres, before);
    let mut history = History::new();
    list.accept_all(&mut pres, &mut history).unwrap();
    assert_eq!(pres, expected);
    assert_eq!(titles(&pres), ["Plan", "नयाँ योजना"]);
    let new = pres
        .slide(SlideId(added["slide"].as_u64().unwrap()))
        .unwrap();
    let text = new.shapes[1].text().unwrap();
    assert_eq!(text.to_plain(), "First\nDetail");
    assert_eq!(text.paragraphs[1].format.level, Some(1));

    let text = pres
        .shape(slides[0], ShapeId(body))
        .unwrap()
        .text()
        .unwrap();
    assert_eq!(text.to_plain(), "Zero\nOnce now\nदुई\nतीन");
    // The kept paragraph stays indented.
    assert_eq!(text.paragraphs[2].format.level, Some(1));
    history.undo(&mut pres).unwrap();
    assert_eq!(pres, before);
}

#[test]
fn a_deck_in_one_call_is_one_suggestion() {
    let (mut pres, slides, layout) = deck();
    let before = pres.clone();
    let mut list = Suggestions::new();
    let mut tools = SlideTools::new(pres.clone(), &mut list, "AI");
    let args = json!({"after": slides[0].0, "slides": [
        {"layout": "title and content", "title": "Tea", "content": [["Green", "Black"]], "notes": "Pour some.\nWait."},
        // Points without a list around them, and the usual layout.
        {"title": "कफी", "content": ["Filter", {"text": "Hot", "level": 1}]},
        {"layout": layout.to_string(), "title": "Milk"},
    ]});
    let done = tools.call("add_slide", &args.to_string()).unwrap();
    assert_eq!(done["proposed"], "Add 3 slides, 2 to 4");
    assert_eq!(done["slides"][2]["number"], 4);
    assert_eq!(tools.proposals().len(), 1);
    let expected = tools.scratch().clone();
    let mut history = History::new();
    list.accept_all(&mut pres, &mut history).unwrap();
    assert_eq!(pres, expected);
    assert_eq!(titles(&pres), ["Plan", "Tea", "कफी", "Milk", "अन्त्य"]);
    let ids = pres.slide_ids();
    let slide = |i: usize| pres.slide(ids[i]).unwrap();
    assert_eq!(slide(1).notes.as_deref(), Some("Pour some.\nWait."));
    let body = |i: usize| slide(i).shapes[1].text().unwrap().to_plain();
    assert_eq!(
        (body(1).as_str(), body(2).as_str()),
        ("Green\nBlack", "Filter\nHot")
    );
    history.undo(&mut pres).unwrap();
    assert_eq!(pres, before);

    // One bad slide leaves the others: a real model lost good slides again
    // and again while one of the list was refused.
    let mut tools = SlideTools::new(pres.clone(), &mut list, "AI");
    let args = json!({"slides": [{"title": "Tea"}, {"layout": "Nope"}]});
    let done = tools.call("add_slide", &args.to_string()).unwrap();
    let e = done["not_made"][0].as_str().unwrap();
    assert!(
        e.contains("Slide 2 of the list") && e.contains("Title and Content"),
        "{e}"
    );
    let count = pres.slide_ids().len();
    assert_eq!(tools.scratch().slide_ids().len(), count + 1);
    let args = json!({"slides": [{"layout": "Nope"}, {"layout": "None"}]});
    let e = tools.call("add_slide", &args.to_string()).unwrap_err();
    assert!(e.contains("Slide 1") && e.contains("Slide 2"), "{e}");
}

#[test]
fn slide_words_keep_their_formatting() {
    let (mut pres, slides, _) = deck();
    let body = shape_of(&pres, slides[0], 1);
    let mut list = Suggestions::new();
    let mut tools = SlideTools::new(pres.clone(), &mut list, "AI");
    let args = json!({"slide": slides[0].0, "shape": body, "find": "One", "text": "Begin"});
    tools.call("replace_text", &args.to_string()).unwrap();
    list.accept_all(&mut pres, &mut History::new()).unwrap();
    let text = pres
        .shape(slides[0], ShapeId(body))
        .unwrap()
        .text()
        .unwrap();
    let mut expected = RichText::plain("Begin ", CharFormat::default());
    expected.push_str("now", bold());
    assert_eq!(text.paragraphs[0].text, expected);
    assert_eq!(text.paragraphs[1].text.text, "दुई");
}

#[test]
fn a_stale_slide_suggestion_is_a_conflict() {
    let (mut pres, slides, _) = deck();
    let title = shape_of(&pres, slides[0], 0);
    let mut list = Suggestions::new();
    let mut tools = SlideTools::new(pres.clone(), &mut list, "AI");
    let args = json!({"slide": slides[0].0, "shape": title, "paragraphs": ["Better plan"]});
    tools.call("set_text", &args.to_string()).unwrap();
    let id = tools.proposals()[0].id;
    let loc = TextLoc::shape(slides[0], ShapeId(title));
    pres.apply(&SlideOp::InsertText {
        at: loc.at(0, 4),
        text: RichText::plain(" B", CharFormat::default()),
    })
    .unwrap();
    let e = list.accept(id, &mut pres, &mut History::new()).unwrap_err();
    assert!(matches!(e, SuggestError::Conflict(_)), "{e}");
    assert_eq!(titles(&pres)[0], "Plan B");
}

#[test]
fn bad_slide_arguments_are_explained() {
    let (pres, slides, layout) = deck();
    let (s, title) = (slides[0].0, shape_of(&pres, slides[0], 0));
    let mut list = Suggestions::new();
    let mut tools = SlideTools::new(pres.clone(), &mut list, "AI");
    let mut has = |name: &str, args: Value, part: &str| {
        let e = tools.call(name, &args.to_string()).unwrap_err();
        assert!(e.contains(part), "{name}: {e}");
        assert_eq!(tools.scratch(), &pres);
    };
    has("read_slide", json!({"slide": 1_000_000_000}), "no slide");
    has("add_slide", json!({"layout": 7777}), "Title and Content");
    has(
        "set_text",
        json!({"slide": s, "shape": 4000, "paragraphs": ["x"]}),
        "no shape",
    );
    has(
        "set_text",
        json!({"slide": s, "shape": title, "paragraphs": ["x"], "row": 1, "column": 1}),
        "not a table",
    );
    has(
        "set_text",
        json!({"slide": s, "shape": title, "paragraphs": ["Plan"]}),
        "already reads so",
    );
    has(
        "set_text",
        json!({"slide": s, "shape": title, "paragraphs": [{"text": "x", "level": 9}]}),
        "0 to 8",
    );
    has(
        "set_text",
        json!({"slide": s, "shape": title, "paragraphs": ["a\u{C}"]}),
        "page breaks",
    );
    has(
        "replace_text",
        json!({"slide": s, "shape": title, "find": "zzz", "text": "x"}),
        "not found",
    );
    assert!(list.is_empty());

    // Two lists where there is one place: both go in, in their order.
    let mut tools = SlideTools::new(pres.clone(), &mut list, "AI");
    let args = json!({"layout": layout, "content": [["a"], ["b", "c"]]});
    tools.call("add_slide", &args.to_string()).unwrap();
    let new = *tools.scratch().slide_ids().last().unwrap();
    let shapes = &tools.scratch().slide(new).unwrap().shapes;
    let texts: Vec<String> = shapes
        .iter()
        .filter_map(|s| Some(s.text()?.to_plain()))
        .collect();
    assert!(texts.contains(&"a\nb\nc".to_owned()), "{texts:?}");
}

// ---------------------------------------------------------------------------
// Anything at all

const WORD_NAMES: [&str; 14] = ed_ai_tools::word::WORD_TOOL_NAMES;
const SLIDE_NAMES: [&str; 21] = ed_ai_tools::slides::SLIDE_TOOL_NAMES;

const KEYS: [&str; 26] = [
    "changes",
    "slides",
    "notes",
    "italic",
    "block",
    "blocks",
    "text",
    "find",
    "all",
    "paragraphs",
    "after",
    "before",
    "style",
    "align",
    "bold",
    "size",
    "color",
    "from",
    "count",
    "query",
    "slide",
    "shape",
    "layout",
    "title",
    "content",
    "row",
];

fn value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(|n| json!(n)),
        (0u64..20).prop_map(|n| json!(n)),
        (0u64..20).prop_map(|n| json!([n])),
        prop::sample::select(vec![
            "",
            "now",
            "Pay",
            "नमस्ते",
            "स्",
            "Plan",
            "heading 1",
            "center",
            "\u{FFFC}",
            "a\nb",
            "#FF0000",
        ])
        .prop_map(|s| json!(s)),
        "\\PC{0,8}".prop_map(Value::String),
    ];
    leaf.prop_recursive(2, 8, 3, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..3).prop_map(Value::Array),
            prop::collection::vec((prop::sample::select(KEYS.to_vec()), inner), 0..3)
                .prop_map(|kv| Value::Object(kv.into_iter().map(|(k, v)| (k.into(), v)).collect())),
        ]
    })
}

/// Fields side by side, or in the list a tool takes.
fn arguments() -> impl Strategy<Value = Value> {
    let list = |name: &'static str| {
        prop::collection::vec(one_change(), 1..4).prop_map(move |all| json!({ name: all }))
    };
    prop_oneof![2 => one_change(), 1 => list("changes"), 1 => list("slides")]
}

fn one_change() -> impl Strategy<Value = Value> {
    prop::collection::vec((prop::sample::select(KEYS.to_vec()), value()), 0..5).prop_map(|kv| {
        Value::Object(
            kv.into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect::<Map<_, _>>(),
        )
    })
}

proptest! {
    #[test]
    fn any_word_calls_leave_a_sound_list(
        calls in prop::collection::vec((prop::sample::select(WORD_NAMES.to_vec()), arguments()), 1..8),
        junk in "\\PC{0,20}",
    ) {
        let (mut doc, _) = document();
        let before = doc.clone();
        let mut list = Suggestions::new();
        let mut tools = WordTools::new(doc.clone(), &mut list, "AI");
        for (name, args) in &calls {
            let _ = tools.call(name, &args.to_string());
            let _ = tools.call(name, &junk);
        }
        let expected = tools.scratch().clone();
        let mut history = History::new();
        list.accept_all(&mut doc, &mut history).unwrap();
        prop_assert_eq!(&doc, &expected);
        while history.undo(&mut doc).unwrap() {}
        prop_assert_eq!(doc, before);
    }

    #[test]
    fn any_slide_calls_leave_a_sound_list(
        calls in prop::collection::vec((prop::sample::select(SLIDE_NAMES.to_vec()), arguments()), 1..8),
        junk in "\\PC{0,20}",
    ) {
        let (mut pres, ..) = deck();
        let before = pres.clone();
        let mut list = Suggestions::new();
        let mut tools = SlideTools::new(pres.clone(), &mut list, "AI");
        for (name, args) in &calls {
            let _ = tools.call(name, &args.to_string());
            let _ = tools.call(name, &junk);
        }
        let expected = tools.scratch().clone();
        let mut history = History::new();
        list.accept_all(&mut pres, &mut history).unwrap();
        prop_assert_eq!(&pres, &expected);
        while history.undo(&mut pres).unwrap() {}
        prop_assert_eq!(pres, before);
    }

    #[test]
    fn word_edits_make_the_new_text(old in "[ab नस्\u{94D} ]{0,12}", new in "[ab नस्\u{94D} ]{0,12}") {
        let mut text = old.clone();
        for e in ed_ai_tools::diff_words(&old, &new).into_iter().rev() {
            text.replace_range(e.range, &e.text);
        }
        prop_assert_eq!(text, new);
    }
}
