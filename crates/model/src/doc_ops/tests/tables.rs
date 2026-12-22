//! Tracked rows, cells and links.

use super::*;

type Kind = ChangeKind;

fn by(author: &str) -> Revision {
    Revision::new(author, "2026-12-22T10:05:00Z")
}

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

/// "before", a table with a text per cell, "after".
fn doc_with(rows: &[&[&str]]) -> (Doc, BlockId) {
    let mut doc = Doc::default();
    doc.append(Container::Body, para("before")).unwrap();
    let mut table = Table {
        grid: vec![1000; rows[0].len()],
        ..Table::default()
    };
    let mut texts = Vec::new();
    for r in rows {
        let mut row = Row::default();
        for t in *r {
            let id = doc.new_cell_id();
            row.cells.push(Cell::new(id));
            texts.push((id, *t));
        }
        table.rows.push(row);
    }
    let id = doc.append(Container::Body, Block::Table(table)).unwrap();
    for (c, t) in texts {
        doc.append(Container::Cell(c), para(t)).unwrap();
    }
    doc.append(Container::Body, para("after")).unwrap();
    (doc, id)
}

fn new_row(doc: &mut Doc, texts: &[&str]) -> RowContent {
    let mut out = RowContent {
        row: Row::default(),
        blocks: Vec::new(),
    };
    for t in texts {
        let mut cell = Cell::new(doc.new_cell_id());
        cell.blocks = vec![doc.new_block_id()];
        out.blocks.push((cell.blocks[0], para(t)));
        out.row.cells.push(cell);
    }
    out
}

fn new_column(doc: &mut Doc, texts: &[&str]) -> (Vec<Cell>, Vec<(BlockId, Block)>) {
    let r = new_row(doc, texts);
    (r.row.cells, r.blocks)
}

/// The body with `|` between cells and `/` after rows. Paragraphs end with
/// `¶`; text and cells that `hide` picks are left out.
fn visible(doc: &Doc, hide: &dyn Fn(bool, bool) -> bool) -> String {
    fn list(doc: &Doc, ids: &[BlockId], hide: &dyn Fn(bool, bool) -> bool, out: &mut String) {
        let hidden = |f: &CharFormat| hide(f.inserted.is_some(), f.deleted.is_some());
        for id in ids {
            match doc.block(*id).unwrap() {
                Block::Paragraph(p) => {
                    let mut at = 0;
                    for s in &p.text.spans {
                        if !hidden(&s.format) {
                            out.push_str(&p.text.text[at..at + s.len]);
                        }
                        at += s.len;
                    }
                    if !p.format.mark.as_deref().is_some_and(hidden) {
                        out.push('¶');
                    }
                }
                Block::Table(t) => {
                    for r in &t.rows {
                        let mut some = false;
                        for c in &r.cells {
                            if !hide(c.inserted().is_some(), c.deleted().is_some()) {
                                list(doc, &c.blocks, hide, out);
                                out.push('|');
                                some = true;
                            }
                        }
                        out.push_str(if some { "/" } else { "" });
                    }
                }
                Block::Opaque(_) => out.push('?'),
            }
        }
    }
    let mut out = String::new();
    list(doc, doc.body(), hide, &mut out);
    out
}

fn shown(doc: &Doc) -> String {
    visible(doc, &|_, _| false)
}

fn kinds(doc: &Doc) -> Vec<Kind> {
    doc.changes().iter().map(|c| c.kind).collect()
}

fn settled(doc: &Doc, ops: Vec<DocOp>) -> Doc {
    let mut d = doc.clone();
    run(&mut d, ops);
    d
}

#[test]
fn rows_are_tracked() {
    let (mut doc, table) = doc_with(&[&["a", "b"], &["c", "d"], &["e", "f"]]);
    let original = doc.clone();
    let row = new_row(&mut doc, &["नया", "x"]);
    let ops = doc.tracked_insert_row(table, 1, row, &by("Ram"));
    run(&mut doc, ops);
    let ops = doc.tracked_delete_rows(table, 2..4, &by("Ram")).unwrap();
    run(&mut doc, ops);
    assert_eq!(
        shown(&doc),
        "before¶a¶|b¶|/नया¶|x¶|/c¶|d¶|/e¶|f¶|/after¶",
        "deleted rows stay until that is accepted"
    );
    // The text goes with its row and is no change of its own.
    assert_eq!(kinds(&doc), [Kind::RowInserted, Kind::RowDeleted]);
    let t = doc.table(table).unwrap();
    let who = |r: Option<&Revision>| r.map(|r| r.author.clone());
    assert_eq!(who(t.rows[1].cells[1].inserted()), Some("Ram".into()));
    assert_eq!(who(t.rows[2].cells[0].deleted()), Some("Ram".into()));
    assert_eq!(who(t.rows[0].cells[0].deleted()), None);

    let yes = settled(&doc, doc.settle_all_changes(true));
    assert_eq!(shown(&yes), "before¶a¶|b¶|/नया¶|x¶|/after¶");
    assert!(yes.changes().is_empty());
    let no = settled(&doc, doc.settle_all_changes(false));
    assert_eq!(shown(&no), shown(&original));
    assert_eq!(no.table(table), original.table(table));

    // One change at a time.
    let changes = doc.changes();
    let one = settled(&doc, doc.settle_change(&changes[1], true).unwrap());
    assert_eq!(shown(&one), "before¶a¶|b¶|/नया¶|x¶|/after¶");
    assert_eq!(kinds(&one), [Kind::RowInserted]);
    let one = settled(&doc, doc.settle_change(&changes[1], false).unwrap());
    assert_eq!(kinds(&one), [Kind::RowInserted]);
    let one = settled(&doc, doc.settle_change(&changes[0], true).unwrap());
    assert_eq!(kinds(&one), [Kind::RowDeleted]);

    // Who inserted a row takes it back without a trace.
    let ops = doc.tracked_delete_rows(table, 1..2, &by("Ram")).unwrap();
    assert_eq!(ops.len(), 1);
    run(&mut doc, ops);
    assert_eq!(shown(&doc), shown(&original));
    let too_many = doc.tracked_delete_rows(table, 1..9, &by("Ram"));
    assert_eq!(too_many, Err(DocError::NoRowOrColumn(9)));
}

#[test]
fn text_of_others_in_a_deleted_row_is_a_change_of_its_own() {
    let (mut doc, table) = doc_with(&[&["a"], &["c"]]);
    let cell = doc.table(table).unwrap().rows[1].cells[0].blocks[0];
    let text = RichText::plain("Sita", CharFormat::default());
    let ops = doc.tracked_insert(Pos::new(cell, 1), text, &by("Sita"));
    run(&mut doc, ops);
    let ops = doc.tracked_delete_rows(table, 1..2, &by("Ram")).unwrap();
    run(&mut doc, ops);
    assert_eq!(kinds(&doc), [Kind::RowDeleted, Kind::Inserted]);
    // Keeping the row leaves what Sita wrote as it was before.
    let c = doc.changes();
    let one = settled(&doc, doc.settle_change(&c[0], false).unwrap());
    assert_eq!(shown(&one), "before¶a¶|/cSita¶|/after¶");
    assert_eq!(kinds(&one), [Kind::Inserted]);
}

#[test]
fn columns_are_tracked() {
    let (mut doc, table) = doc_with(&[&["a", "b"], &["c", "d"]]);
    let original = doc.clone();
    let (cells, blocks) = new_column(&mut doc, &["x", "y"]);
    let ops = doc.tracked_insert_column(table, 1, 700, cells, blocks, &by("Ram"));
    run(&mut doc, ops);
    let ops = doc.tracked_delete_column(table, 0, &by("Ram")).unwrap();
    run(&mut doc, ops);
    assert_eq!(shown(&doc), "before¶a¶|x¶|b¶|/c¶|y¶|d¶|/after¶");
    let row = [Kind::CellDeleted, Kind::CellInserted];
    assert_eq!(kinds(&doc), [row, row].concat());
    let yes = settled(&doc, doc.settle_all_changes(true));
    assert_eq!(shown(&yes), "before¶x¶|b¶|/y¶|d¶|/after¶");
    assert_eq!(yes.table(table).unwrap().grid, [700, 1000]);
    let no = settled(&doc, doc.settle_all_changes(false));
    assert_eq!(no.table(table), original.table(table));
    // Ram's own column goes at once.
    let ops = doc.tracked_delete_column(table, 1, &by("Ram")).unwrap();
    assert_eq!(ops, [DocOp::DeleteColumn { table, index: 1 }]);
    let ops = doc.tracked_delete_column(table, 1, &by("Sita")).unwrap();
    run(&mut doc, ops);
    assert_eq!(doc.changes().len(), 4 + 2, "their texts go with the cells");
}

#[test]
fn a_whole_table_is_deleted_and_put_back() {
    let (mut doc, table) = doc_with(&[&["a", "b"], &["c", "d"]]);
    let original = doc.clone();
    let (first, last) = (doc.body()[0], doc.body()[2]);
    let (a, b) = (Pos::new(first, 3), Pos::new(last, 2));
    let ops = doc.tracked_delete(a, b, &by("Ram")).unwrap();
    run(&mut doc, ops);
    let kinds = kinds(&doc);
    assert_eq!(kinds, [Kind::Deleted, Kind::RowDeleted, Kind::Deleted]);
    let yes = settled(&doc, doc.settle_all_changes(true));
    assert_eq!(shown(&yes), "bef¶ter¶", "the mark before a table stays");
    let no = settled(&doc, doc.settle_all_changes(false));
    assert_eq!(no.table(table), original.table(table));
    assert_eq!(shown(&no), shown(&original));
    // The only block of a cell leaves an empty paragraph.
    let (mut doc, _) = doc_with(&[&["a"]]);
    let table = doc.body()[1];
    for b in [doc.body()[2], doc.body()[0]] {
        doc.apply(&DocOp::DeleteBlocks { first: b, count: 1 })
            .unwrap();
    }
    let ops = doc.tracked_delete_rows(table, 0..1, &by("Ram")).unwrap();
    run(&mut doc, ops);
    let yes = settled(&doc, doc.settle_all_changes(true));
    assert_eq!(shown(&yes), "¶");
}

#[test]
fn table_formatting_goes_back() {
    let (mut doc, table) = doc_with(&[&["a", "b"]]);
    let original = doc.table(table).unwrap().clone();
    let change = |level, origin: &str| TableChange {
        level,
        revision: by("Ram"),
        origin: Some(origin.into()),
        grid: (level == TableLevel::Table).then(|| vec![5, 6]),
        cell: (level == TableLevel::Cell).then_some((1, None, Some(77))),
    };
    let mut t = original.clone();
    t.rows[0].cells[0].tracked = Some(Arc::new(CellTrack {
        changes: vec![
            change(TableLevel::Table, "T"),
            change(TableLevel::Row, "R"),
            change(TableLevel::Cell, "C"),
        ],
        ..CellTrack::default()
    }));
    let blocks = t.rows[0].cells.iter().flat_map(|c| &c.blocks);
    let blocks: Vec<_> = blocks
        .map(|b| (*b, doc.block(*b).unwrap().clone()))
        .collect();
    let ops = vec![
        DocOp::DeleteBlocks {
            first: table,
            count: 1,
        },
        DocOp::InsertBlocks {
            parent: Container::Body,
            after: Some(doc.body()[0]),
            blocks: Fragment {
                top: vec![table],
                blocks: [blocks, vec![(table, Block::Table(t))]].concat(),
            },
        },
    ];
    run(&mut doc, ops);
    assert_eq!(kinds(&doc), [Kind::TableFormatted; 3]);
    let yes = settled(&doc, doc.settle_all_changes(true));
    assert_eq!(yes.table(table), Some(&original));
    let no = settled(&doc, doc.settle_all_changes(false));
    let t = no.table(table).unwrap();
    assert!(!t.is_tracked());
    assert_eq!((t.origin.as_deref(), &t.grid[..]), (Some("T"), &[5, 6][..]));
    assert_eq!(t.rows[0].origin.as_deref(), Some("R"));
    let c = &t.rows[0].cells[0];
    assert_eq!((c.origin.as_deref(), c.width), (Some("C"), Some(77)));
}

#[test]
fn a_tracked_link_replaces_its_text() {
    let mut doc = Doc::default();
    let mut p = Paragraph::new("see नेपाल now", ParaFormat::default());
    p.text.push_object(opaque("7"), CharFormat::default());
    let id = doc.append(Container::Body, Block::Paragraph(p)).unwrap();
    let original = doc.clone();
    let len = doc.paragraph(id).unwrap().text.len();
    let link = Link {
        url: Some("https://example.com".into()),
        ..Link::default()
    };
    let props = [
        CharProp::Link(Some(link.clone())),
        CharProp::Bold(Some(true)),
    ];
    let from = Pos::new(id, 4);
    let ops = doc
        .tracked_format(from, Pos::new(id, len), &props, &by("Ram"))
        .unwrap();
    run(&mut doc, ops);
    let object = OBJECT.to_string();
    let text = text_of(&doc, id).to_string();
    assert_eq!(text, format!("see नेपाल nowनेपाल now{object}"));
    assert_eq!(
        kinds(&doc),
        [Kind::Deleted, Kind::Inserted, Kind::Formatted]
    );
    let yes = settled(&doc, doc.settle_all_changes(true));
    let text = &yes.paragraph(id).unwrap().text;
    assert_eq!(text.text, format!("see नेपाल now{object}"));
    let f = text.format_at(4).unwrap();
    assert_eq!((f.link.as_ref(), f.bold), (Some(&link), Some(true)));
    assert_eq!(text.spans.len(), 3);
    let no = settled(&doc, doc.settle_all_changes(false));
    assert_eq!(no, original);
    // Taking the link off again: Ram's own text just changes.
    let at = Pos::new(id, 4 + "नेपाल now".len());
    let end = Pos::new(id, at.offset + 3);
    let off = [CharProp::Link(None)];
    let ops = doc.tracked_format(at, end, &off, &by("Ram")).unwrap();
    assert_eq!(ops.len(), 1);
    run(&mut doc, ops);
    assert_eq!(text_of(&doc, id), format!("see नेपाल nowनेपाल now{object}"));
}

/// The body without ids: paragraphs, and cells with their properties.
fn content(doc: &Doc, ids: &[BlockId]) -> Vec<String> {
    let mut out = Vec::new();
    for id in ids {
        match doc.block(*id).unwrap() {
            Block::Table(t) => {
                for r in &t.rows {
                    out.push("row".into());
                    for c in &r.cells {
                        out.push(format!("cell {:?}", c.tracked));
                        out.extend(content(doc, &c.blocks));
                    }
                }
                out.push("end".into());
            }
            b => out.push(format!("{b:?}")),
        }
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    /// Random tracked edits of a table and its text by two people.
    #[test]
    fn tracked_tables_settle_to_known_text(
        edits in proptest::collection::vec(
            (0..8u8, (0..64usize, 0..64usize), (0..64usize, 0..64usize), any::<bool>()), 1..16),
    ) {
        let (mut doc, table) = doc_with(&[&["एक one", ""], &["two", "क्ष"], &["five", "six"]]);
        let original = content(&doc, doc.body());
        let grid = doc.table(table).unwrap().grid.clone();
        for (what, a, b, who) in edits {
            let ids = doc.paragraphs_within(Container::Body);
            let pos = |(p, o): (usize, usize)| {
                let id = ids[p % ids.len()];
                Pos::new(id, boundary(&doc, id, o))
            };
            let by = by(if who { "Ram" } else { "Sita" });
            let (pa, pb) = (pos(a), pos(b));
            let size = doc.table(table).map(|t| (t.rows.len(), t.grid.len()));
            let ops = match (what, size) {
                (0, Some((rows, columns))) => {
                    let row = new_row(&mut doc, &vec!["r"; columns]);
                    doc.tracked_insert_row(table, a.0 % (rows + 1), row, &by)
                }
                (1, Some((rows, _))) => {
                    let from = a.0 % rows;
                    let to = from + 1 + b.0 % (rows - from);
                    doc.tracked_delete_rows(table, from..to, &by).unwrap()
                }
                (2, Some((rows, columns))) => {
                    let (cells, blocks) = new_column(&mut doc, &vec!["c"; rows]);
                    doc.tracked_insert_column(table, a.0 % (columns + 1), 500, cells, blocks, &by)
                }
                (3, Some((_, columns))) => {
                    doc.tracked_delete_column(table, a.0 % columns, &by).unwrap()
                }
                (4, _) => {
                    let id = doc.new_block_id();
                    doc.tracked_split(pa, id, None, &by).unwrap()
                }
                (5, _) => {
                    let text = RichText::plain("नयाँ", CharFormat::default());
                    doc.tracked_insert(pa, text, &by)
                }
                (6, _) => {
                    let link = Link { url: Some(format!("u{}", b.0 % 2)), ..Link::default() };
                    doc.tracked_format(pa, pb, &[CharProp::Link(Some(link))], &by).unwrap()
                }
                _ => doc.tracked_delete(pa, pb, &by).unwrap(),
            };
            run(&mut doc, ops);
        }
        let last = visible(&doc, &|_, deleted| deleted);
        let mut yes = doc.clone();
        run(&mut yes, doc.settle_all_changes(true));
        prop_assert_eq!(shown(&yes), last);
        prop_assert!(yes.changes().is_empty());
        let mut no = doc.clone();
        run(&mut no, doc.settle_all_changes(false));
        prop_assert_eq!(&content(&no, no.body()), &original);
        prop_assert_eq!(&no.table(table).unwrap().grid, &grid);
        let mut one = doc;
        while let Some(c) = one.changes().pop() {
            let ops = one.settle_change(&c, false).unwrap();
            prop_assert!(!ops.is_empty());
            for op in &ops {
                one.apply(op).unwrap();
            }
        }
        prop_assert_eq!(content(&one, one.body()), original);
    }
}
