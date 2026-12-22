//! Bookmarks, cross-references, captions and tables of contents.

use super::*;

fn run(doc: &mut Doc, ops: Vec<DocOp>) {
    let before = doc.clone();
    let mut after = doc.clone();
    let inverses: Vec<DocOp> = ops.iter().map(|op| after.apply(op).unwrap()).collect();
    *doc = after.clone();
    for i in inverses.iter().rev() {
        after.apply(i).unwrap();
    }
    assert_eq!(after, before);
}

fn styled(text: &str, style: &str) -> Block {
    let format = ParaFormat {
        style: Some(style.into()),
        ..ParaFormat::default()
    };
    Block::Paragraph(Paragraph::new(text, format))
}

/// Paragraphs of (style, text). Heading 1 to 3 exist, and Normal.
fn body(lines: &[(&str, &str)]) -> (Doc, Vec<BlockId>) {
    let mut doc = Doc::default();
    let mut normal = Style::new("Normal", "Normal", StyleKind::Paragraph);
    normal.is_default = true;
    doc.styles.insert(normal.id.clone(), normal);
    for n in 1..=3 {
        let s = doc.builtin_style(&format!("heading {n}")).unwrap();
        doc.styles.insert(s.id.clone(), s);
    }
    let ids = lines
        .iter()
        .map(|(s, t)| doc.append(Container::Body, styled(t, s)).unwrap())
        .collect();
    (doc, ids)
}

/// The text of the body without objects, a string per paragraph.
fn shown(doc: &Doc) -> Vec<String> {
    let ids = doc.blocks_in_order();
    let texts = ids.iter().filter_map(|b| doc.paragraph(*b));
    texts.map(|p| p.text.text.replace(OBJECT, "")).collect()
}

/// The page label of a place: its paragraph's place in the body.
fn page_of(doc: &Doc) -> impl Fn(Pos) -> Option<String> + use<> {
    let order = doc.body().to_vec();
    move |p: Pos| Some((order.iter().position(|b| *b == p.block)? + 1).to_string())
}

const NONE: PageLabels = &|_| None;

#[test]
fn field_codes_are_taken_apart() {
    let a = FieldArgs::parse(r#" TOC  \o "1-3" \h \z \t "My Style,2" \* MERGEFORMAT "#);
    assert_eq!(a.name, "TOC");
    let s = |c, v: &str| (c, v.to_string());
    let want = [
        s('o', "1-3"),
        s('h', ""),
        s('z', ""),
        s('t', "My Style,2"),
        s('*', "MERGEFORMAT"),
    ];
    assert_eq!(a.switches, want);
    let a = FieldArgs::parse(r#"hyperlink "a \"b\" \\ c" "#);
    assert_eq!(
        (a.name.as_str(), &a.words[..]),
        ("HYPERLINK", &["a \"b\" \\ c".to_string()][..])
    );
    assert_eq!(FieldArgs::parse("  \\"), FieldArgs::default());
}

#[test]
fn bookmarks_are_put_moved_and_removed() {
    let (mut doc, ids) = body(&[("Normal", "one नेपाल two"), ("Normal", "next")]);
    let original = doc.clone();
    let at = |o| Pos::new(ids[0], o);
    let name = "नेपाल_1";
    let ops = doc
        .insert_bookmark(name, at(4), at(4 + "नेपाल".len()))
        .unwrap();
    run(&mut doc, ops);
    let covered = |doc: &Doc, name: &str| {
        let b = doc.bookmark(name).unwrap();
        assert_eq!(b.start.block, b.end.block);
        text_of(doc, b.start.block)[b.start.offset..b.end.offset].to_string()
    };
    assert_eq!(covered(&doc, name), "नेपाल");
    // The same name again, over two paragraphs, then inside the old one.
    let ops = doc
        .insert_bookmark("Second", at(0), Pos::new(ids[1], 2))
        .unwrap();
    run(&mut doc, ops);
    let all: Vec<_> = doc.bookmarks().into_iter().map(|b| b.name).collect();
    assert_eq!(all, ["Second", name]);
    let ops = doc.insert_bookmark("SECOND", at(10), at(13)).unwrap();
    run(&mut doc, ops);
    assert_eq!(covered(&doc, "second"), "न");
    assert_eq!(doc.bookmarks().len(), 2);
    for n in [name, "Second"] {
        let ops = doc.remove_bookmark(n);
        assert_eq!(ops.len(), 2);
        run(&mut doc, ops);
    }
    assert_eq!(doc, original);
    for bad in ["", "1a", "a b", "a-b", &"x".repeat(41)] {
        let e = doc.insert_bookmark(bad, at(0), at(1));
        assert_eq!(e, Err(DocError::BadBookmark(bad.into())));
    }
}

#[test]
fn captions_number_themselves_and_references_follow() {
    let (mut doc, ids) = body(&[
        ("Normal", "first"),
        ("Normal", "second"),
        ("Normal", "see "),
    ]);
    let decimal = NumFormat::Decimal;
    let (b, ops) = doc
        .insert_caption(ids[1], true, "Figure", &decimal, ": later")
        .unwrap();
    run(&mut doc, ops);
    assert_eq!(text_of(&doc, b).replace(OBJECT, ""), "Figure 1: later");
    let style = doc.paragraph(b).unwrap().format.style.clone().unwrap();
    assert_eq!(doc.styles[&style].name, "caption");
    let end = Pos::new(ids[2], 4);
    let target = RefTarget::Caption(b);
    let ops = doc
        .insert_cross_reference(end, &target, RefShows::Text, NONE)
        .unwrap();
    run(&mut doc, ops);
    assert_eq!(shown(&doc).last().unwrap(), "see Figure 1");
    // Another caption before it, and a page reference to the whole one.
    let (a, ops) = doc
        .insert_caption(ids[0], true, "Figure", &decimal, "")
        .unwrap();
    run(&mut doc, ops);
    let ops = doc
        .insert_cross_reference(
            Pos::new(ids[2], 0),
            &RefTarget::Paragraph(b),
            RefShows::Page,
            NONE,
        )
        .unwrap();
    run(&mut doc, ops);
    let pages = page_of(&doc);
    let ops = doc.update_fields(&pages);
    run(&mut doc, ops);
    assert_eq!(
        shown(&doc),
        [
            "first",
            "Figure 1",
            "second",
            "Figure 2: later",
            "4see Figure 2"
        ]
    );
    assert!(
        doc.update_fields(&pages).is_empty(),
        "nothing is left to do"
    );
    // One bookmark serves both references to the same thing.
    let count = doc.bookmarks().len();
    let ops = doc.insert_cross_reference(Pos::new(ids[0], 0), &target, RefShows::Text, NONE);
    run(&mut doc, ops.unwrap());
    assert_eq!(doc.bookmarks().len(), count);
    assert_eq!(shown(&doc)[0], "Figure 2first");
    // Without the first caption the other is 1 again.
    run(&mut doc, vec![DocOp::DeleteBlocks { first: a, count: 1 }]);
    let ops = doc.update_fields(NONE);
    run(&mut doc, ops);
    assert_eq!(
        shown(&doc),
        [
            "Figure 1first",
            "second",
            "Figure 1: later",
            "4see Figure 1"
        ]
    );
    // Labels and digits of other kinds count on their own.
    let hindi = NumFormat::Devanagari;
    for want in ["चित्र १", "चित्र २"] {
        let last = *doc.body().last().unwrap();
        let (c, ops) = doc.insert_caption(last, true, "चित्र", &hindi, "").unwrap();
        run(&mut doc, ops);
        assert_eq!(text_of(&doc, c).replace(OBJECT, ""), want);
    }
    assert_eq!(doc.caption_labels(), ["Figure", "चित्र"]);
}

#[test]
fn sequences_restart() {
    let (mut doc, _) = body(&[]);
    let codes = [
        ("Heading1", "SEQ Eq \\s 1", "1"),
        ("Normal", "SEQ Eq \\s 1", "2"),
        ("Heading2", "SEQ Eq \\s 1", "3"),
        ("Heading1", "SEQ Eq \\s 1", "1"),
        ("Normal", "SEQ Eq \\r 7 \\* ROMAN", "VII"),
        ("Normal", "SEQ Eq \\c \\* alphabetic", "g"),
        ("Normal", "SEQ Eq \\h", ""),
        ("Normal", "SEQ Eq \\* Ordinal", "9th"),
    ];
    for (style, code, _) in codes {
        let mut b = styled("h ", style);
        if let Block::Paragraph(p) = &mut b {
            p.text.push_object(Inline::field_start(code), bold());
            p.text.push_object(Inline::field_end(), bold());
        }
        doc.append(Container::Body, b).unwrap();
    }
    let ops = doc.update_fields(NONE);
    run(&mut doc, ops);
    let want: Vec<_> = codes.iter().map(|c| format!("h {}", c.2)).collect();
    assert_eq!(shown(&doc), want);
}

#[test]
fn cross_references_to_numbers() {
    let (mut doc, ids) = body(&[("Normal", "item"), ("Normal", "see")]);
    let mut lists = sample();
    std::mem::swap(&mut doc.numbering, &mut lists.numbering);
    run(
        &mut doc,
        vec![DocOp::FormatParagraph {
            block: ids[0],
            props: vec![ParaProp::List(Some(1))],
        }],
    );
    let ops = doc
        .insert_cross_reference(
            Pos::new(ids[1], 3),
            &RefTarget::Paragraph(ids[0]),
            RefShows::Number,
            NONE,
        )
        .unwrap();
    run(&mut doc, ops);
    assert_eq!(shown(&doc)[1], "see1");
    let f = &doc.fields()[0];
    assert_eq!(f.code, "REF _Ref100000001 \\r \\h");
    assert_eq!(f.target().as_deref(), Some("_Ref100000001"));
    // A target in the same paragraph, before the reference.
    let ops = doc
        .insert_cross_reference(
            Pos::new(ids[0], 4),
            &RefTarget::Paragraph(ids[0]),
            RefShows::Text,
            NONE,
        )
        .unwrap();
    assert_eq!(ops.len(), 1, "the bookmark is there");
}

fn report() -> (Doc, Vec<BlockId>) {
    body(&[
        ("Normal", "intro"),
        ("Heading1", "परिचय"),
        ("Normal", "text"),
        ("Heading2", "Second level"),
        ("Heading1", "End"),
    ])
}

#[test]
fn a_table_of_contents_is_built_and_kept_up() {
    let (mut doc, ids) = report();
    let levels: Vec<_> = doc
        .headings()
        .into_iter()
        .map(|h| (h.level, h.text))
        .collect();
    let h = |l, t: &str| (l, t.to_string());
    assert_eq!(levels, [h(1, "परिचय"), h(2, "Second level"), h(1, "End")]);
    let pages = page_of(&doc);
    let code = Doc::toc_code(1..=3);
    assert_eq!(code, r#"TOC \o "1-3" \h \z \u"#);
    let (first, ops) = doc
        .insert_toc(Some(ids[0]), Some("Contents"), &code, &pages)
        .unwrap();
    run(&mut doc, ops);
    assert_eq!(doc.body()[1], first);
    let lines = shown(&doc);
    assert_eq!(
        lines[..6],
        [
            "intro",
            "Contents",
            "परिचय\t2",
            "Second level\t4",
            "End\t5",
            ""
        ]
    );
    let p = doc.paragraph(doc.body()[3]).unwrap();
    let f = doc.resolve_para(&p.format);
    assert_eq!(doc.styles[f.style.as_deref().unwrap()].name, "toc 2");
    assert_eq!(f.indent_left, Some(220));
    let tab = f.tabs.unwrap()[0];
    let width = doc.page.text_width();
    assert_eq!(
        (tab.pos, tab.align, tab.leader),
        (width, TabAlign::Right, TabLeader::Dot)
    );
    let link = p.text.format_at(0).unwrap().link.clone().unwrap();
    let target = doc.bookmark(&link.anchor.unwrap()).unwrap();
    assert_eq!(target.start.block, ids[3]);

    // Pages move: only the numbers change.
    let later = page_of(&doc);
    let ops = doc.update_fields(&later);
    assert_eq!(ops.len(), 6, "{ops:?}");
    run(&mut doc, ops);
    assert_eq!(shown(&doc)[2], "परिचय\t7");
    assert!(doc.update_fields(NONE).is_empty());

    // A heading changes, one goes, and one is new.
    let new = doc.new_block_id();
    let Block::Paragraph(p) = styled("New\none", "Heading3") else {
        unreachable!()
    };
    run(
        &mut doc,
        vec![
            DocOp::insert_text(Pos::new(ids[1], 3), "¹", CharFormat::default()),
            DocOp::DeleteBlocks {
                first: ids[3],
                count: 1,
            },
            DocOp::insert_paragraph(Container::Body, Some(ids[4]), new, p),
        ],
    );
    let ops = doc.update_fields(NONE);
    run(&mut doc, ops);
    assert_eq!(
        shown(&doc),
        [
            "intro",
            "Contents",
            "¹परिचय\t7",
            "End\t10",
            "New one\t1",
            "",
            "¹परिचय",
            "text",
            "End",
            "New\none"
        ]
    );
    assert_eq!(doc.tables_of_contents().len(), 1);
    // No heading is left.
    let body = doc.body().to_vec();
    run(
        &mut doc,
        vec![
            DocOp::DeleteBlocks {
                first: body[6],
                count: 1,
            },
            DocOp::DeleteBlocks {
                first: body[8],
                count: 2,
            },
        ],
    );
    let ops = doc.update_fields(NONE);
    run(&mut doc, ops);
    let nothing = "No table of contents entries found.";
    assert_eq!(shown(&doc), ["intro", "Contents", nothing, "", "text"]);
}

#[test]
fn a_table_of_contents_inside_text_and_a_table_of_figures() {
    let (mut doc, ids) = report();
    for b in [ids[1], ids[4]] {
        let (_, ops) = doc
            .insert_caption(b, true, "Table", &NumFormat::Decimal, " of something")
            .unwrap();
        run(&mut doc, ops);
    }
    // The field starts and ends in one paragraph, between other text.
    let at = Pos::new(ids[0], 2);
    let ops = doc
        .insert_field(at, &Doc::figures_code("Table"), "")
        .unwrap();
    run(&mut doc, ops);
    let ops = doc.update_fields(NONE);
    run(&mut doc, ops);
    let lines = shown(&doc);
    assert_eq!(
        lines[..4],
        [
            "inTable 1 of something\t1",
            "Table 2 of something\t1",
            "tro",
            "परिचय"
        ]
    );
    assert!(doc.update_fields(NONE).is_empty());
    // Numbered headings show their number.
    let mut lists = sample();
    std::mem::swap(&mut doc.numbering, &mut lists.numbering);
    let mut h1 = doc.styles["Heading1"].clone();
    h1.para.list = Some(1);
    run(
        &mut doc,
        vec![DocOp::SetStyle {
            id: "Heading1".into(),
            style: Some(h1),
        }],
    );
    let (first, ops) = doc
        .insert_toc(None, None, &Doc::toc_code(1..=1), NONE)
        .unwrap();
    run(&mut doc, ops);
    assert_eq!(doc.body()[0], first);
    assert_eq!(shown(&doc)[..3], ["1.\tपरिचय\t1", "2.\tEnd\t1", ""]);
    assert!(doc.update_fields(NONE).is_empty());
}

#[test]
fn fields_in_a_long_document_are_updated_fast() {
    let texts: Vec<(&str, String)> = (0..10_000)
        .map(|i| match i % 10 {
            0 => ("Heading1", format!("अध्याय {i}")),
            _ => ("Normal", format!("Paragraph {i} नेपाली text")),
        })
        .collect();
    let refs: Vec<(&str, &str)> = texts.iter().map(|(s, t)| (*s, t.as_str())).collect();
    let (mut doc, ids) = body(&refs);
    let pages = page_of(&doc);
    // `page_of` searches: look pages up at once.
    let table: std::collections::HashMap<BlockId, String> = ids
        .iter()
        .map(|b| (*b, pages(Pos::new(*b, 0)).unwrap()))
        .collect();
    let pages = |p: Pos| table.get(&p.block).cloned();
    let time = |what: &str, start: std::time::Instant| {
        println!("{what}: {:?}", start.elapsed());
        start.elapsed()
    };
    let start = std::time::Instant::now();
    let (_, ops) = doc
        .insert_toc(None, None, &Doc::toc_code(1..=3), &pages)
        .unwrap();
    for op in &ops {
        doc.apply(op).unwrap();
    }
    time("insert contents of 1,000 headings", start);
    let start = std::time::Instant::now();
    assert!(doc.update_fields(&pages).is_empty());
    let same = time("update with nothing to do", start);
    let start = std::time::Instant::now();
    assert_eq!(doc.headings().len(), 1000);
    time("list the headings", start);
    assert!(same < std::time::Duration::from_secs(2));
    let op = DocOp::insert_text(Pos::new(ids[5000], 0), "x", CharFormat::default());
    doc.apply(&op).unwrap();
    let start = std::time::Instant::now();
    let ops = doc.update_fields(&pages);
    for op in &ops {
        doc.apply(op).unwrap();
    }
    time("update after a heading changed", start);
}
