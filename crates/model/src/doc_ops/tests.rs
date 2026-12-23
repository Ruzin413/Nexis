use std::sync::Arc;

use proptest::prelude::*;

use super::*;
use crate::history::History;
use crate::suggest::{SuggestError, Suggestions};

mod compare;
mod drawing;
mod forms;
mod lists;
mod refs;
mod refs_merge;
mod review;
mod sections;
mod sources;
mod styles;
mod tables;

fn bold() -> CharFormat {
    CharFormat {
        bold: Some(true),
        ..CharFormat::default()
    }
}

fn image(media: &str) -> Inline {
    Inline::Image(Image {
        media: media.into(),
        width: 914_400,
        height: 457_200,
        description: "a picture".into(),
        ..Image::default()
    })
}

fn opaque(text: &str) -> Inline {
    Inline::Opaque(Opaque {
        kind: "field".into(),
        text: text.into(),
        raw: Arc::from("<w:fldSimple/>"),
    })
}

fn para(text: &str) -> Block {
    Block::Paragraph(Paragraph::new(text, ParaFormat::default()))
}

fn text_of(doc: &Doc, id: BlockId) -> &str {
    &doc.paragraph(id).unwrap().text.text
}

/// Body: "Hello नमस्ते 😀", a paragraph with a picture and a field, a 2x2
/// table, an opaque block, "last". Styles, numbering and media included.
fn sample() -> Doc {
    let mut doc = Doc::default();
    doc.media.insert(
        "m1".into(),
        Media {
            content_type: "image/png".into(),
            bytes: Arc::from(&b"png"[..]),
        },
    );
    let mut normal = Style::new("Normal", "Normal", StyleKind::Paragraph);
    normal.is_default = true;
    normal.chars.size = Some(22);
    normal.chars.font = Some(FontRef::Theme(ThemeFont::MinorHAnsi));
    normal.para.space_after = Some(160);
    let mut heading = Style::new("Heading1", "heading 1", StyleKind::Paragraph);
    heading.based_on = Some("Normal".into());
    heading.chars.size = Some(32);
    heading.chars.bold = Some(true);
    heading.para.space_before = Some(240);
    let mut strong = Style::new("Strong", "Strong", StyleKind::Character);
    strong.chars.bold = Some(true);
    for s in [normal, heading, strong] {
        doc.styles.insert(s.id.clone(), s);
    }
    let mut levels = vec![
        Level::new(NumFormat::Decimal, "%1."),
        Level::new(NumFormat::LowerLetter, "%1.%2)"),
        Level::new(NumFormat::LowerRoman, "(%3)"),
    ];
    levels[1].para.indent_left = Some(1440);
    doc.numbering.abstracts.insert(
        0,
        AbstractNum {
            levels,
            ..AbstractNum::default()
        },
    );
    doc.numbering.nums.insert(
        1,
        Num {
            abstract_id: 0,
            ..Num::default()
        },
    );

    let mut first = Paragraph::new("Hello ", ParaFormat::default());
    first.text.push_str("नमस्ते 😀", bold());
    doc.append(Container::Body, Block::Paragraph(first))
        .unwrap();
    let mut second = Paragraph::new("pic ", ParaFormat::default());
    second.text.push_object(image("m1"), CharFormat::default());
    second.text.push_str(" and ", CharFormat::default());
    second.text.push_object(opaque("7"), bold());
    second.text.push_str(" end", CharFormat::default());
    doc.append(Container::Body, Block::Paragraph(second))
        .unwrap();
    let mut table = Table {
        grid: vec![2000, 3000],
        ..Table::default()
    };
    let mut ids = Vec::new();
    for _ in 0..2 {
        let mut row = Row::default();
        for _ in 0..2 {
            let id = doc.new_cell_id();
            ids.push(id);
            row.cells.push(Cell::new(id));
        }
        table.rows.push(row);
    }
    doc.append(Container::Body, Block::Table(table)).unwrap();
    for (i, id) in ids.iter().enumerate() {
        doc.append(Container::Cell(*id), para(&format!("cell {i} क्ष")))
            .unwrap();
    }
    doc.append(
        Container::Body,
        Block::Opaque(Opaque {
            kind: "content control".into(),
            text: "kept".into(),
            raw: Arc::from("<w:sdt/>"),
        }),
    )
    .unwrap();
    let mut last = Paragraph::new("last", ParaFormat::default());
    last.format.list = Some(1);
    doc.append(Container::Body, Block::Paragraph(last)).unwrap();
    doc
}

/// The sample with a section break after its first paragraph, a header with
/// a page number in the first section and a footer in the last. Returns the
/// first section too.
fn with_headers() -> (Doc, Section) {
    let mut doc = sample();
    let end = doc.body()[0];
    doc.add_section_break(end, PageSetup::a4()).unwrap();
    let first = Section::EndedBy(end);
    let mut text = RichText::plain("पृष्ठ ", CharFormat::default());
    text.push_object(PageField::Page.inline(), bold());
    let header = Block::Paragraph(Paragraph {
        text,
        format: ParaFormat::default(),
    });
    doc.append(place(first, HeaderPages::Default), header)
        .unwrap();
    let footer = HeaderPlace::new(Section::Last, HeaderKind::Footer, HeaderPages::Default);
    doc.append(Container::Header(footer), para("Footer"))
        .unwrap();
    (doc, first)
}

fn place(section: Section, pages: HeaderPages) -> Container {
    Container::Header(HeaderPlace::new(section, HeaderKind::Header, pages))
}

fn fragment(doc: &mut Doc, texts: &[&str]) -> Fragment {
    let mut f = Fragment::default();
    for t in texts {
        let id = doc.new_block_id();
        f.top.push(id);
        f.blocks.push((id, para(t)));
    }
    f
}

#[test]
fn headers_are_set_replaced_and_removed_with_exact_undo() {
    let mut doc = sample();
    let original = doc.clone();
    let at = HeaderPlace::new(Section::Last, HeaderKind::Header, HeaderPages::Default);
    assert_eq!(doc.children(Container::Header(at)), None);
    assert!(doc.remove_header(at).is_empty());
    let mut undo = Vec::new();
    for texts in [&["Report", "प्रतिवेदन"][..], &["नयाँ"]] {
        let f = fragment(&mut doc, texts);
        for op in doc.set_header(at, f) {
            undo.push(doc.apply(&op).unwrap());
        }
        let ids = doc.children(Container::Header(at)).unwrap().to_vec();
        let now: Vec<&str> = ids.iter().map(|b| text_of(&doc, *b)).collect();
        assert_eq!(now, texts);
        assert_eq!(doc.story(ids[0]), Some(Container::Header(at)));
    }
    assert_eq!(doc.blocks_in_order(), original.blocks_in_order());
    for op in doc.remove_header(at) {
        undo.push(doc.apply(&op).unwrap());
    }
    assert_eq!(doc.children(Container::Header(at)), None);
    assert!(doc.headers().is_empty());
    assert_eq!(doc, original);
    for op in undo.iter().rev() {
        doc.apply(op).unwrap();
    }
    assert_eq!(doc, original);

    // A section needs a break.
    let body = doc.body()[0];
    let f = fragment(&mut doc, &["x"]);
    let op = DocOp::InsertBlocks {
        parent: place(Section::EndedBy(body), HeaderPages::Default),
        after: None,
        blocks: f,
    };
    assert_eq!(doc.apply(&op), Err(DocError::NoSection(body)));
}

#[test]
fn sections_inherit_headers_and_pick_them_by_page() {
    use HeaderPages::{Default, Even, First};
    let (mut doc, first) = with_headers();
    let last = Section::Last;
    let header = HeaderKind::Header;
    let own = HeaderPlace::new(first, header, Default);
    assert_eq!(doc.sections(), [first, last]);
    assert_eq!(doc.header_for(last, header, Default), Some(own));
    assert_eq!(doc.header_for(first, HeaderKind::Footer, Default), None);
    // Not switched on: first and even pages use the default header.
    assert_eq!(doc.header_on_page(last, header, true, 2), Some(own));
    doc.apply(&DocOp::SetPage(PageSetup {
        first_page: true,
        even_and_odd: true,
        ..doc.page
    }))
    .unwrap();
    assert_eq!(doc.header_on_page(last, header, true, 3), None);
    assert_eq!(doc.header_on_page(last, header, false, 4), None);
    assert_eq!(doc.header_on_page(last, header, false, 5), Some(own));
    // The switch for the first page is the section's own.
    assert_eq!(doc.header_on_page(first, header, true, 1), Some(own));
    doc.append(place(last, First), para("f")).unwrap();
    doc.append(place(first, Even), para("e")).unwrap();
    let on = |first, n| doc.header_on_page(last, header, first, n).map(|p| p.pages);
    assert_eq!([on(true, 2), on(false, 2)], [Some(First), Some(Even)]);

    // Without its break the section is gone, and its header with it; undo
    // brings both back.
    let Section::EndedBy(end) = first else {
        unreachable!()
    };
    let before = doc.clone();
    let undo = doc
        .apply(&DocOp::DeleteBlocks {
            first: end,
            count: 1,
        })
        .unwrap();
    assert_eq!(doc.sections(), [last]);
    assert_eq!(doc.header_for(last, header, Default), None);
    doc.apply(&undo).unwrap();
    assert_eq!(doc, before);
}

#[test]
fn header_text_is_edited_like_body_text() {
    let (mut doc, first) = with_headers();
    let id = doc.children(place(first, HeaderPages::Default)).unwrap()[0];
    let text = &doc.paragraph(id).unwrap().text;
    let field = text.object_at("पृष्ठ ".len()).unwrap();
    assert_eq!(field.page_field(), Some(PageField::Page));
    assert_eq!(opaque("x").page_field(), None);
    let before = doc.clone();
    let end = Pos::new(id, text.len());
    let undo: Vec<DocOp> = doc
        .format_range(Pos::new(id, 0), end, &[CharProp::Italic(Some(true))])
        .unwrap()
        .iter()
        .map(|op| doc.apply(op).unwrap())
        .collect();
    assert!(doc.char_format(Pos::new(id, 0)).unwrap().italic);
    for op in undo.iter().rev() {
        doc.apply(op).unwrap();
    }
    assert_eq!(doc, before);
    // A selection cannot run from a header into the body.
    let body = Pos::new(doc.body()[0], 0);
    assert!(doc.format_range(Pos::new(id, 0), body, &[]).is_err());
}

#[test]
fn a_suggested_header_conflicts_with_one_added_meanwhile() {
    let mut doc = sample();
    let at = place(Section::Last, HeaderPages::Default);
    let f = fragment(&mut doc, &["one"]);
    let add = |blocks| DocOp::InsertBlocks {
        parent: at,
        after: None,
        blocks,
    };
    let seen: Vec<_> = doc
        .targets(&add(f.clone()))
        .iter()
        .map(|t| doc.read(t))
        .collect();
    assert_eq!(seen, [DocValue::First(None)]);
    let targets = doc.targets(&add(f));
    let g = fragment(&mut doc, &["two"]);
    doc.apply(&add(g)).unwrap();
    let now: Vec<_> = targets.iter().map(|t| doc.read(t)).collect();
    assert_ne!(now, seen);
}

#[test]
fn deleting_text_carries_its_objects_and_undo_restores_them() {
    let mut doc = sample();
    let before = doc.clone();
    let id = doc.body()[1];
    // "pic \u{FFFC} and \u{FFFC} end": delete from the picture to " end".
    let start = "pic ".len();
    let end = text_of(&doc, id).find(" end").unwrap();
    let undo = doc
        .apply(&DocOp::DeleteText {
            at: Pos::new(id, start),
            len: end - start,
        })
        .unwrap();
    let p = doc.paragraph(id).unwrap();
    assert_eq!(p.text.text, "pic  end");
    assert!(p.text.objects.is_empty());
    assert_eq!(p.text.spans.len(), 1);
    let DocOp::InsertText { text, .. } = &undo else {
        panic!("{undo:?}")
    };
    assert_eq!(text.objects, vec![image("m1"), opaque("7")]);
    doc.apply(&undo).unwrap();
    assert_eq!(doc, before);
}

#[test]
fn pasting_text_with_objects_elsewhere_moves_them() {
    let mut doc = sample();
    let from = doc.body()[1];
    let to = doc.body()[0];
    let cut = doc.paragraph(from).unwrap().text.slice(4..7);
    assert_eq!(cut.objects, vec![image("m1")]);
    doc.apply(&DocOp::DeleteText {
        at: Pos::new(from, 4),
        len: 3,
    })
    .unwrap();
    doc.apply(&DocOp::InsertText {
        at: Pos::new(to, 0),
        text: cut,
    })
    .unwrap();
    let p = doc.paragraph(to).unwrap();
    assert_eq!(p.text.text, "\u{FFFC}Hello नमस्ते 😀");
    assert_eq!(p.text.object_at(0), Some(&image("m1")));
    assert_eq!(doc.paragraph(from).unwrap().text.objects, vec![opaque("7")]);
}

#[test]
fn offsets_must_be_on_character_boundaries() {
    let mut doc = sample();
    let id = doc.body()[0];
    let inside_na = "Hello न".len() - 1;
    let before = doc.clone();
    for op in [
        DocOp::insert_text(Pos::new(id, inside_na), "x", CharFormat::default()),
        DocOp::DeleteText {
            at: Pos::new(id, 6),
            len: 2,
        },
        DocOp::FormatText {
            at: Pos::new(id, 0),
            len: 1000,
            props: vec![CharProp::Italic(Some(true))],
        },
        DocOp::Split {
            at: Pos::new(id, "Hello नमस्ते ".len() + 1),
            new_id: BlockId(999),
            format: None,
        },
    ] {
        assert!(
            matches!(doc.apply(&op), Err(DocError::BadOffset { .. })),
            "{op:?}"
        );
        assert_eq!(doc, before);
    }
    let bad = DocOp::insert_text(Pos::new(id, 0), "a\u{1}b", CharFormat::default());
    assert_eq!(doc.apply(&bad), Err(DocError::BadChar('\u{1}')));
    let fake_object = DocOp::insert_text(Pos::new(id, 0), "\u{FFFC}", CharFormat::default());
    assert!(matches!(
        doc.apply(&fake_object),
        Err(DocError::ObjectCount { .. })
    ));
    assert_eq!(clean_text("a\r\nb\u{1}\u{FFFC}"), "a\nb\u{FFFD}\u{FFFD}");
}

#[test]
fn typing_keeps_runs_merged() {
    let mut doc = sample();
    let id = doc.body()[0];
    let end = text_of(&doc, id).len();
    doc.apply(&DocOp::insert_text(Pos::new(id, end), " अ", bold()))
        .unwrap();
    let p = doc.paragraph(id).unwrap();
    assert_eq!(p.text.text, "Hello नमस्ते 😀 अ");
    assert_eq!(
        p.text.spans.iter().map(|s| s.len).collect::<Vec<_>>(),
        vec![6, "नमस्ते 😀 अ".len()]
    );
    // Formatting part of a run splits it; undoing merges it again.
    let undo = doc
        .apply(&DocOp::FormatText {
            at: Pos::new(id, 1),
            len: 2,
            props: vec![CharProp::Italic(Some(true)), CharProp::Size(Some(28))],
        })
        .unwrap();
    assert_eq!(doc.paragraph(id).unwrap().text.spans.len(), 4);
    doc.apply(&undo).unwrap();
    assert_eq!(doc.paragraph(id).unwrap().text.spans.len(), 2);
}

#[test]
fn split_and_join_are_inverses() {
    let mut doc = sample();
    let before = doc.clone();
    let id = doc.body()[0];
    let new_id = doc.new_block_id();
    let join = doc
        .apply(&DocOp::Split {
            at: Pos::new(id, 6),
            new_id,
            format: None,
        })
        .unwrap();
    assert_eq!(join, DocOp::Join { first: id });
    assert_eq!(text_of(&doc, id), "Hello ");
    assert_eq!(text_of(&doc, new_id), "नमस्ते 😀");
    assert_eq!(doc.body()[1], new_id);
    doc.apply(&join).unwrap();
    assert_eq!(doc, before);
    // Joining a paragraph followed by a table is refused.
    let second = doc.body()[1];
    assert_eq!(
        doc.apply(&DocOp::Join { first: second }),
        Err(DocError::NothingToJoin(second))
    );
}

#[test]
fn blocks_move_into_cells_but_not_into_themselves() {
    let mut doc = sample();
    let before = doc.clone();
    let table = doc.body()[2];
    let cell = doc.table(table).unwrap().rows[1].cells[0].id;
    let first = doc.body()[0];
    let undo = doc
        .apply(&DocOp::MoveBlocks {
            first,
            count: 2,
            parent: Container::Cell(cell),
            after: None,
        })
        .unwrap();
    assert_eq!(doc.children(Container::Cell(cell)).unwrap().len(), 3);
    assert_eq!(doc.parent(first), Some(Container::Cell(cell)));
    assert_eq!(doc.body()[0], table);
    doc.apply(&undo).unwrap();
    assert_eq!(doc, before);
    assert_eq!(
        doc.apply(&DocOp::MoveBlocks {
            first: table,
            count: 1,
            parent: Container::Cell(cell),
            after: None,
        }),
        Err(DocError::MoveIntoSelf)
    );
    assert_eq!(doc, before);
}

#[test]
fn deleting_a_table_removes_its_cells_and_comes_back() {
    let mut doc = sample();
    let before = doc.clone();
    let table = doc.body()[2];
    let cell = doc.table(table).unwrap().rows[0].cells[0].id;
    let undo = doc
        .apply(&DocOp::DeleteBlocks {
            first: table,
            count: 2,
        })
        .unwrap();
    assert_eq!(doc.block_count(), before.block_count() - 6);
    assert!(doc.cell(cell).is_none());
    doc.apply(&undo).unwrap();
    assert_eq!(doc, before);
}

#[test]
fn rows_and_columns() {
    let mut doc = sample();
    let before = doc.clone();
    let table = doc.body()[2];
    let undo = doc.apply(&DocOp::DeleteColumn { table, index: 0 }).unwrap();
    let t = doc.table(table).unwrap();
    assert_eq!(t.grid, vec![3000]);
    assert_eq!(text_of(&doc, t.rows[1].cells[0].blocks[0]), "cell 3 क्ष");
    doc.apply(&undo).unwrap();
    assert_eq!(doc, before);
    let undo = doc.apply(&DocOp::DeleteRow { table, index: 1 }).unwrap();
    assert_eq!(doc.table(table).unwrap().rows.len(), 1);
    doc.apply(&undo).unwrap();
    assert_eq!(doc, before);
    // A row whose cells reuse a live id is refused.
    let used = doc.table(table).unwrap().rows[0].cells[0].clone();
    let op = DocOp::InsertRow {
        table,
        index: 0,
        row: RowContent {
            row: Row {
                cells: vec![used],
                origin: None,
            },
            blocks: Vec::new(),
        },
    };
    assert!(matches!(doc.apply(&op), Err(DocError::IdInUse(_))));
    assert_eq!(doc, before);
}

#[test]
fn effective_formatting_follows_styles() {
    let mut doc = sample();
    let id = doc.body()[0];
    doc.apply(&DocOp::FormatParagraph {
        block: id,
        props: vec![ParaProp::Style(Some("Heading1".into()))],
    })
    .unwrap();
    let p = doc.para_format(id).unwrap();
    assert_eq!(p.space_before, Some(240));
    assert_eq!(p.space_after, Some(160), "inherited from Normal");
    assert_eq!(p.style.as_deref(), Some("Heading1"));
    let c = doc.char_format(Pos::new(id, 0)).unwrap();
    assert!(c.bold);
    assert_eq!(c.size, 32);
    assert_eq!(c.font, "Calibri", "the theme's minor font");
    // Direct formatting wins, and "off" differs from "not set".
    doc.apply(&DocOp::FormatText {
        at: Pos::new(id, 0),
        len: 5,
        props: vec![CharProp::Bold(Some(false))],
    })
    .unwrap();
    assert!(!doc.char_format(Pos::new(id, 0)).unwrap().bold);
    assert!(doc.char_format(Pos::new(id, 5)).unwrap().bold);
    // The default paragraph style applies without a style.
    let other = doc.body()[1];
    assert_eq!(doc.char_format(Pos::new(other, 0)).unwrap().size, 22);
    // A character style applies over the paragraph style.
    doc.apply(&DocOp::FormatText {
        at: Pos::new(other, 0),
        len: 3,
        props: vec![CharProp::Style(Some("Strong".into()))],
    })
    .unwrap();
    assert!(doc.char_format(Pos::new(other, 0)).unwrap().bold);
    assert!(!doc.char_format(Pos::new(other, 3)).unwrap().bold);
    // Numbering indents sit between the style and direct formatting.
    let last = *doc.body().last().unwrap();
    doc.apply(&DocOp::FormatParagraph {
        block: last,
        props: vec![ParaProp::ListLevel(Some(1))],
    })
    .unwrap();
    assert_eq!(doc.para_format(last).unwrap().indent_left, Some(1440));
}

#[test]
fn theme_colours_with_tint_and_shade() {
    let doc = sample();
    let accent = |tint, shade| {
        doc.color_rgb(&Color::Theme {
            color: ThemeColor::Accent1,
            tint,
            shade,
        })
    };
    assert_eq!(accent(None, None), 0x4472C4);
    // Word's "Accent 1, Darker 25%" is shade BF: 4472C4 -> 2F5496.
    assert_eq!(accent(None, Some(0xBF)), 0x2F5496);
    // "Lighter 60%" is tint 66: 4472C4 -> B4C6E7.
    assert_eq!(accent(Some(0x66), None), 0xB4C6E7);
}

#[test]
fn list_labels_count_like_word() {
    let mut doc = Doc::default();
    let levels = vec![
        Level::new(NumFormat::Decimal, "%1."),
        Level::new(NumFormat::LowerLetter, "%1.%2)"),
        Level::new(NumFormat::UpperRoman, "%3"),
    ];
    doc.numbering.abstracts.insert(
        5,
        AbstractNum {
            levels,
            ..AbstractNum::default()
        },
    );
    doc.numbering.nums.insert(
        1,
        Num {
            abstract_id: 5,
            ..Num::default()
        },
    );
    // Another instance of the same list that restarts at 10.
    doc.numbering.nums.insert(
        2,
        Num {
            abstract_id: 5,
            start_overrides: [(0, 10)].into(),
            ..Num::default()
        },
    );
    let mut bullet = Level::new(NumFormat::Bullet, "\u{F0B7}");
    bullet.chars.font = Some(FontRef::Name("Symbol".into()));
    doc.numbering.abstracts.insert(
        6,
        AbstractNum {
            levels: vec![bullet],
            ..AbstractNum::default()
        },
    );
    doc.numbering.nums.insert(
        3,
        Num {
            abstract_id: 6,
            ..Num::default()
        },
    );
    let items: [(Option<u32>, u8); 9] = [
        (Some(1), 0),
        (Some(1), 1),
        (Some(1), 1),
        (Some(1), 2),
        (None, 0),
        (Some(1), 0),
        (Some(1), 1),
        (Some(2), 0),
        (Some(3), 0),
    ];
    let mut ids = Vec::new();
    for (list, level) in items {
        let format = ParaFormat {
            list,
            list_level: Some(level),
            ..ParaFormat::default()
        };
        ids.push(
            doc.append(
                Container::Body,
                Block::Paragraph(Paragraph::new("x", format)),
            )
            .unwrap(),
        );
    }
    let labels = doc.list_labels();
    let got: Vec<Option<&str>> = ids
        .iter()
        .map(|id| labels.get(id).map(String::as_str))
        .collect();
    assert_eq!(
        got,
        [
            Some("1."),
            Some("1.a)"),
            Some("1.b)"),
            Some("I"),
            None,
            Some("2."),
            Some("2.a)"),
            Some("10."),
            Some("•"),
        ]
    );
    assert_eq!(format_number(1994, &NumFormat::UpperRoman), "MCMXCIV");
    assert_eq!(format_number(28, &NumFormat::LowerLetter), "bb");
    assert_eq!(format_number(102, &NumFormat::Devanagari), "१०२");
    assert_eq!(format_number(12, &NumFormat::Ordinal), "12th");
    assert_eq!(format_number(22, &NumFormat::Ordinal), "22nd");
}

#[test]
fn styles_cannot_form_cycles_and_media_in_use_stays() {
    let mut doc = sample();
    let mut normal = doc.styles["Normal"].clone();
    normal.based_on = Some("Heading1".into());
    assert_eq!(
        doc.apply(&DocOp::SetStyle {
            id: "Normal".into(),
            style: Some(normal),
        }),
        Err(DocError::StyleCycle("Normal".into()))
    );
    assert_eq!(
        doc.apply(&DocOp::SetMedia {
            key: "m1".into(),
            media: None,
        }),
        Err(DocError::MediaInUse("m1".into()))
    );
    assert_eq!(
        doc.apply(&DocOp::SetAbstractNum { id: 0, def: None }),
        Err(DocError::NumberingInUse(0))
    );
}

#[test]
fn suggestions_conflict_when_the_paragraph_changed() {
    let mut doc = sample();
    let mut history = History::new();
    let mut suggestions = Suggestions::new();
    let id = doc.body()[0];
    let s = suggestions
        .propose(
            &mut doc,
            "rewrite",
            "ai",
            vec![
                DocOp::DeleteText {
                    at: Pos::new(id, 0),
                    len: 5,
                },
                DocOp::insert_text(Pos::new(id, 0), "Namaste", CharFormat::default()),
            ],
        )
        .unwrap();
    assert_eq!(doc, sample());
    history
        .apply(
            &mut doc,
            "typing",
            &DocOp::insert_text(Pos::new(id, 0), ">", CharFormat::default()),
        )
        .unwrap();
    let err = suggestions.accept(s, &mut doc, &mut history).unwrap_err();
    assert!(matches!(err, SuggestError::Conflict(_)), "{err:?}");
    history.undo(&mut doc).unwrap();
    suggestions.accept(s, &mut doc, &mut history).unwrap();
    assert_eq!(text_of(&doc, id), "Namaste नमस्ते 😀");
    // Inserting after a block conflicts if something was put there since.
    let first = doc.body()[0];
    let new = doc.new_block_id();
    let s = suggestions
        .propose(
            &mut doc,
            "add",
            "ai",
            vec![DocOp::insert_paragraph(
                Container::Body,
                Some(first),
                new,
                Paragraph::new("new", ParaFormat::default()),
            )],
        )
        .unwrap();
    let other = doc.new_block_id();
    history
        .apply(
            &mut doc,
            "enter",
            &DocOp::Split {
                at: Pos::new(first, 3),
                new_id: other,
                format: None,
            },
        )
        .unwrap();
    assert!(suggestions.accept(s, &mut doc, &mut history).is_err());
}

#[test]
fn range_formatting_spans_paragraphs_and_cells() {
    let mut doc = sample();
    let first = doc.body()[0];
    let table = doc.body()[2];
    let cell_para = doc.table(table).unwrap().rows[0].cells[1].blocks[0];
    let ops = doc
        .format_range(
            Pos::new(cell_para, 4),
            Pos::new(first, 6),
            &[CharProp::Underline(Some(Underline::Single))],
        )
        .unwrap();
    // First paragraph from 6, the second whole, the first cell whole, the
    // second cell up to 4.
    assert_eq!(ops.len(), 4);
    let mut history = History::new();
    history.apply_ops(&mut doc, "underline", &ops).unwrap();
    let u = |pos| doc.char_format(pos).unwrap().underline;
    assert_eq!(u(Pos::new(first, 5)), Underline::None);
    assert_eq!(u(Pos::new(first, 6)), Underline::Single);
    assert_eq!(u(Pos::new(cell_para, 3)), Underline::Single);
    assert_eq!(u(Pos::new(cell_para, 4)), Underline::None);
}

/// 10,000 paragraphs: one keystroke must not depend on the document size.
#[test]
fn typing_in_a_long_document_is_fast() {
    let mut doc = Doc::default();
    let mut ids = Vec::new();
    for i in 0..10_000 {
        ids.push(
            doc.append(
                Container::Body,
                para(&format!("Paragraph {i} with some text नेपाली")),
            )
            .unwrap(),
        );
    }
    let mut history = History::new();
    let id = ids[5_000];
    let start = std::time::Instant::now();
    for i in 0..1_000 {
        history
            .transact_merging(&mut doc, "typing", 1, |tx| {
                tx.apply(&DocOp::insert_text(
                    Pos::new(id, i),
                    "a",
                    CharFormat::default(),
                ))
            })
            .unwrap();
    }
    let per_key = start.elapsed() / 1_000;
    println!("one keystroke among 10,000 paragraphs: {per_key:?}");
    assert!(per_key < std::time::Duration::from_millis(1));
}

// ---------------------------------------------------------------------------
// Random operations

#[derive(Clone, Debug)]
enum Action {
    Insert(usize, usize, usize, bool),
    Delete(usize, usize, usize),
    Format(usize, usize, usize, usize),
    FormatPara(usize, usize),
    Split(usize, usize),
    Join(usize),
    InsertBlock(usize, usize),
    DeleteBlocks(usize, usize),
    Move(usize, usize, usize, usize),
    InsertRow(usize),
    DeleteRow(usize),
    InsertColumn(usize),
    DeleteColumn(usize),
    Style(usize),
    Numbering(usize),
    Page(u16),
    Section(usize, u16),
    Media(bool),
}

fn action() -> impl Strategy<Value = Action> {
    let n = || 0..64usize;
    prop_oneof![
        4 => (n(), n(), n(), any::<bool>()).prop_map(|(a, b, c, d)| Action::Insert(a, b, c, d)),
        3 => (n(), n(), n()).prop_map(|(a, b, c)| Action::Delete(a, b, c)),
        3 => (n(), n(), n(), n()).prop_map(|(a, b, c, d)| Action::Format(a, b, c, d)),
        2 => (n(), n()).prop_map(|(a, b)| Action::FormatPara(a, b)),
        2 => (n(), n()).prop_map(|(a, b)| Action::Split(a, b)),
        2 => n().prop_map(Action::Join),
        2 => (n(), n()).prop_map(|(a, b)| Action::InsertBlock(a, b)),
        1 => (n(), 1..3usize).prop_map(|(a, b)| Action::DeleteBlocks(a, b)),
        2 => (n(), 1..3usize, n(), n()).prop_map(|(a, b, c, d)| Action::Move(a, b, c, d)),
        1 => n().prop_map(Action::InsertRow),
        1 => n().prop_map(Action::DeleteRow),
        1 => n().prop_map(Action::InsertColumn),
        1 => n().prop_map(Action::DeleteColumn),
        1 => n().prop_map(Action::Style),
        1 => n().prop_map(Action::Numbering),
        1 => any::<u16>().prop_map(Action::Page),
        2 => (n(), any::<u16>()).prop_map(|(a, b)| Action::Section(a, b)),
        1 => any::<bool>().prop_map(Action::Media),
    ]
}

const SNIPPETS: [&str; 6] = ["a", "क्ष", "😀 ", "\t", "\n", "नमस्ते world"];

/// Every block: the body, headers and footers, notes and comments.
fn all_blocks(doc: &Doc) -> Vec<BlockId> {
    let mut v = doc.blocks_in_order();
    for place in doc.headers() {
        v.extend(doc.blocks_within(Container::Header(place)));
    }
    for story in doc.stories() {
        if matches!(story, Container::Note(_) | Container::Comment(_)) {
            v.extend(doc.blocks_within(story));
        }
    }
    v
}

fn paragraphs(doc: &Doc) -> Vec<BlockId> {
    all_blocks(doc)
        .into_iter()
        .filter(|b| doc.paragraph(*b).is_some())
        .collect()
}

fn boundary(doc: &Doc, id: BlockId, k: usize) -> usize {
    let t = &doc.paragraph(id).unwrap().text.text;
    let stops: Vec<usize> = t.char_indices().map(|(i, _)| i).chain([t.len()]).collect();
    stops[k % stops.len()]
}

fn containers(doc: &Doc) -> Vec<Container> {
    let note = |kind, id| Container::Note(NoteId { kind, id });
    let mut v = vec![
        Container::Body,
        Container::Comment(CommentId(1)),
        Container::Comment(CommentId(2)),
        note(NoteKind::Footnote, 1),
        note(NoteKind::Endnote, 1),
        Container::Box(BoxId(1)),
    ];
    for section in doc.sections() {
        for kind in [HeaderKind::Header, HeaderKind::Footer] {
            for pages in [HeaderPages::Default, HeaderPages::First, HeaderPages::Even] {
                v.push(Container::Header(HeaderPlace::new(section, kind, pages)));
            }
        }
    }
    for id in all_blocks(doc) {
        if let Some(t) = doc.table(id) {
            v.extend(
                t.rows
                    .iter()
                    .flat_map(|r| &r.cells)
                    .map(|c| Container::Cell(c.id)),
            );
        }
    }
    v
}

fn tables(doc: &Doc) -> Vec<BlockId> {
    all_blocks(doc)
        .into_iter()
        .filter(|b| doc.table(*b).is_some())
        .collect()
}

fn char_prop(k: usize) -> CharProp {
    let by = || Arc::new(Revision::new("Sita", "2026-12-22"));
    match k % 11 {
        8 => CharProp::Inserted((k < 40).then(by)),
        9 => CharProp::Deleted((k < 40).then(by)),
        10 => CharProp::Change((k < 40).then(|| {
            Arc::new(FormatChange {
                revision: Revision::new("Ram", ""),
                old: bold(),
            })
        })),
        0 => CharProp::Bold(Some(k % 16 < 8)),
        1 => CharProp::Italic(Some(true)),
        2 => CharProp::Size(Some(20 + k as u32)),
        3 => CharProp::Color(Some(Color::Rgb(0xFF0000))),
        4 => CharProp::Highlight(Some(Highlight::Yellow)),
        5 => CharProp::Vertical(Some(VerticalAlign::Superscript)),
        6 => CharProp::Font(Some(FontRef::Name("Noto Sans Devanagari".into()))),
        _ => CharProp::Bold(None),
    }
}

/// The operation an action stands for in `doc`, if it can make one.
fn concrete(doc: &mut Doc, a: &Action) -> Option<DocOp> {
    let paras = paragraphs(doc);
    let pick = |k: usize| paras.get(k % paras.len().max(1)).copied();
    Some(match a.clone() {
        Action::Insert(p, o, s, object) => {
            let id = pick(p)?;
            let at = Pos::new(id, boundary(doc, id, o));
            let mut text = RichText::plain(SNIPPETS[s % SNIPPETS.len()], CharFormat::default());
            if object {
                text.push_object(if s % 2 == 0 { image("m1") } else { opaque("x") }, bold());
            }
            DocOp::InsertText { at, text }
        }
        Action::Delete(p, o, l) => {
            let id = pick(p)?;
            let a = boundary(doc, id, o);
            let b = boundary(doc, id, o + l % 6);
            let (a, b) = (a.min(b), a.max(b));
            DocOp::DeleteText {
                at: Pos::new(id, a),
                len: b - a,
            }
        }
        Action::Format(p, o, l, k) => {
            let id = pick(p)?;
            let a = boundary(doc, id, o);
            let b = boundary(doc, id, o + l % 8);
            let (a, b) = (a.min(b), a.max(b));
            DocOp::FormatText {
                at: Pos::new(id, a),
                len: b - a,
                props: vec![char_prop(k), char_prop(k / 8)],
            }
        }
        Action::FormatPara(p, k) => DocOp::FormatParagraph {
            block: pick(p)?,
            props: vec![match k % 8 {
                5 => ParaProp::Mark(Some(Arc::new(bold()))),
                6 => ParaProp::Change(Some(Arc::default())),
                7 => ParaProp::Comment(Some(Arc::default())),
                0 => ParaProp::Style(Some("Heading1".into())),
                1 => ParaProp::Align(Some(Align::Center)),
                2 => ParaProp::List(Some(1)),
                3 => ParaProp::ListLevel(Some((k % 12) as u8)),
                _ => ParaProp::IndentFirst(Some(-360)),
            }],
        },
        Action::Split(p, o) => {
            let id = pick(p)?;
            DocOp::Split {
                at: Pos::new(id, boundary(doc, id, o)),
                new_id: doc.new_block_id(),
                format: None,
            }
        }
        Action::Join(p) => DocOp::Join { first: pick(p)? },
        Action::InsertBlock(c, k) => {
            let cs = containers(doc);
            let parent = cs[c % cs.len()];
            let kids = doc.children(parent).unwrap_or_default();
            let after = (k % (kids.len() + 1)).checked_sub(1).map(|i| kids[i]);
            let id = doc.new_block_id();
            if k % 3 == 0 {
                // A one-cell table with a paragraph.
                let cell = doc.new_cell_id();
                let inner = doc.new_block_id();
                let mut c = Cell::new(cell);
                c.blocks.push(inner);
                let table = Table {
                    grid: vec![1000],
                    rows: vec![Row {
                        cells: vec![c],
                        origin: None,
                    }],
                    origin: None,
                };
                DocOp::InsertBlocks {
                    parent,
                    after,
                    blocks: Fragment {
                        top: vec![id],
                        blocks: vec![(id, Block::Table(table)), (inner, para("in"))],
                    },
                }
            } else {
                DocOp::insert_paragraph(
                    parent,
                    after,
                    id,
                    Paragraph::new("new", ParaFormat::default()),
                )
            }
        }
        Action::DeleteBlocks(b, count) => {
            let all = doc.blocks_in_order();
            DocOp::DeleteBlocks {
                first: *all.get(b % all.len().max(1))?,
                count,
            }
        }
        Action::Move(b, count, c, k) => {
            let all = doc.blocks_in_order();
            let cs = containers(doc);
            let parent = cs[c % cs.len()];
            let kids = doc.children(parent).unwrap_or_default();
            let after = (k % (kids.len() + 1)).checked_sub(1).map(|i| kids[i]);
            DocOp::MoveBlocks {
                first: *all.get(b % all.len().max(1))?,
                count,
                parent,
                after,
            }
        }
        Action::InsertRow(k) => {
            let ts = tables(doc);
            let table = *ts.get(k % ts.len().max(1))?;
            let width = doc.table(table)?.grid.len().max(1);
            let rows = doc.table(table)?.rows.len();
            let mut row = Row::default();
            let mut blocks = Vec::new();
            for i in 0..width {
                let mut c = Cell::new(doc.new_cell_id());
                let b = doc.new_block_id();
                c.blocks.push(b);
                blocks.push((b, para(&format!("r{i}"))));
                row.cells.push(c);
            }
            DocOp::InsertRow {
                table,
                index: k % (rows + 1),
                row: RowContent { row, blocks },
            }
        }
        Action::DeleteRow(k) => {
            let ts = tables(doc);
            let table = *ts.get(k % ts.len().max(1))?;
            DocOp::DeleteRow {
                table,
                index: k % 3,
            }
        }
        Action::InsertColumn(k) => {
            let ts = tables(doc);
            let table = *ts.get(k % ts.len().max(1))?;
            let rows = doc.table(table)?.rows.len();
            let cols = doc.table(table)?.grid.len();
            let mut cells = Vec::new();
            let mut blocks = Vec::new();
            for _ in 0..rows {
                let mut c = Cell::new(doc.new_cell_id());
                let b = doc.new_block_id();
                c.blocks.push(b);
                blocks.push((b, para("col")));
                cells.push(c);
            }
            DocOp::InsertColumn {
                table,
                index: k % (cols + 1),
                width: 1500,
                cells,
                blocks,
            }
        }
        Action::DeleteColumn(k) => {
            let ts = tables(doc);
            let table = *ts.get(k % ts.len().max(1))?;
            DocOp::DeleteColumn {
                table,
                index: k % 3,
            }
        }
        Action::Style(k) => {
            let id = ["Normal", "Heading1", "Quote"][k % 3];
            match k % 4 {
                3 => DocOp::SetStyle {
                    id: id.into(),
                    style: None,
                },
                _ => {
                    let mut s = Style::new(id, id, StyleKind::Paragraph);
                    s.chars.italic = Some(k % 2 == 0);
                    s.based_on = (id != "Normal").then(|| "Normal".into());
                    DocOp::SetStyle {
                        id: id.into(),
                        style: Some(s),
                    }
                }
            }
        }
        Action::Numbering(k) => match k % 3 {
            0 => DocOp::SetNum {
                id: 1,
                def: Some(Num {
                    abstract_id: 0,
                    start_overrides: [(0, k as u32)].into(),
                    ..Num::default()
                }),
            },
            1 => DocOp::SetAbstractNum {
                id: 7,
                def: Some(AbstractNum::default()),
            },
            _ => DocOp::SetNum { id: 9, def: None },
        },
        Action::Page(w) => DocOp::SetPage(PageSetup {
            width: i32::from(w),
            first_page: w % 2 == 0,
            even_and_odd: w % 3 == 0,
            ..PageSetup::a4()
        }),
        Action::Section(p, w) => {
            let page = PageSetup {
                width: i32::from(w),
                start: SectionStart::Continuous,
                columns: Columns::equal((w % 47) as u8, 700),
                ..PageSetup::a4()
            };
            let end = (w % 4 != 0).then(|| Arc::new(SectionBreak { page, origin: None }));
            let mut props = vec![ParaProp::Section(end)];
            if w % 3 == 0 {
                props.push(ParaProp::Align(Some(Align::Right)));
            }
            DocOp::FormatParagraph {
                block: pick(p)?,
                props,
            }
        }
        Action::Media(remove) => DocOp::SetMedia {
            key: "m2".into(),
            media: (!remove).then(|| Media {
                content_type: "image/jpeg".into(),
                bytes: Arc::from(&b"jpg"[..]),
            }),
        },
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    /// Random operations, then all their inverses: the document is as it
    /// was. Redoing them gives the edited document again. Failed operations
    /// leave the document untouched.
    #[test]
    fn undo_all_and_redo_all(actions in proptest::collection::vec(action(), 1..40)) {
        let (mut original, _) = with_headers();
        original.append(Container::Box(BoxId(1)), para("boxed")).unwrap();
        let mut doc = original.clone();
        let mut done = Vec::new();
        let mut inverses = Vec::new();
        for a in &actions {
            let Some(op) = concrete(&mut doc, a) else { continue };
            let before = doc.clone();
            match doc.apply(&op) {
                Ok(inverse) => {
                    done.push(op);
                    inverses.push(inverse);
                    for id in paragraphs(&doc) {
                        prop_assert_eq!(doc.paragraph(id).unwrap().text.check(), Ok(()));
                    }
                }
                Err(_) => prop_assert_eq!(&doc, &before, "a failed {:?} changed the document", op),
            }
        }
        let edited = doc.clone();
        for inverse in inverses.iter().rev() {
            doc.apply(inverse).unwrap();
        }
        prop_assert_eq!(&doc, &original);
        for op in &done {
            doc.apply(op).unwrap();
        }
        prop_assert_eq!(&doc, &edited);
    }
}
