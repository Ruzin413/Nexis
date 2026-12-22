//! Tracked rows, cells and table formatting, and tracked links.

use super::*;
use crate::DocxFile;

type Kind = ChangeKind;

const WHO: &str = r#"w:author="Sita" w:date="2026-01-02T03:04:00Z""#;

fn cell(props: &str, text: &str) -> String {
    format!(
        r#"<w:tc><w:tcPr>{props}</w:tcPr><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>"#
    )
}

/// The document part of a file around `body`.
pub(super) fn with_body(body: &str) -> Vec<u8> {
    let ns = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
    let mut p = Package::open(&super::fixture()).unwrap();
    let text = format!("<w:document {ns}><w:body>{body}</w:body></w:document>");
    p.set_part("/word/document.xml", crate::MAIN_CT, text)
        .unwrap();
    p.save().unwrap()
}

/// A table with one tracked change of each kind.
fn sample() -> Vec<u8> {
    let w = r#"<w:tcW w:w="2000" w:type="dxa"/>"#;
    let table = [
        format!(r#"<w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/><w:tblW w:w="0" w:type="auto"/><w:jc w:val="center"/><w:tblPrChange w:id="1" {WHO}><w:tblPr><w:tblW w:w="0" w:type="auto"/><w:jc w:val="right"/></w:tblPr></w:tblPrChange></w:tblPr>"#),
        r#"<w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/><w:tblGridChange w:id="2"><w:tblGrid><w:gridCol w:w="1500"/><w:gridCol w:w="2500"/></w:tblGrid></w:tblGridChange></w:tblGrid>"#.into(),
        format!(r#"<w:tr w:rsidR="00AA"><w:trPr><w:cantSplit/><w:trPrChange w:id="3" {WHO}><w:trPr><w:tblHeader/></w:trPr></w:trPrChange></w:trPr>"#),
        cell(&format!(r#"{w}<w:shd w:val="clear" w:color="auto" w:fill="FFFF00"/><w:tcPrChange w:id="4" {WHO}><w:tcPr><w:tcW w:w="1500" w:type="dxa"/></w:tcPr></w:tcPrChange>"#), "पहिलो"),
        cell(w, "b"),
        "</w:tr>".into(),
        format!(r#"<w:tr><w:tblPrEx><w:jc w:val="left"/></w:tblPrEx><w:trPr><w:trHeight w:val="400"/><w:ins w:id="5" {WHO}/></w:trPr>"#),
        cell(w, "new"),
        cell(w, "row"),
        "</w:tr>".into(),
        r#"<w:tr><w:trPr><w:del w:id="6" w:author="Ram"/></w:trPr>"#.into(),
        cell(w, "old"),
        cell(w, "row"),
        "</w:tr><w:tr>".into(),
        cell(&format!(r#"{w}<w:cellIns w:id="7" {WHO}/>"#), "ins"),
        cell(&format!(r#"{w}<w:cellDel w:id="8" {WHO}/>"#), "del"),
        "</w:tr></w:tbl>".into(),
    ]
    .concat();
    with_body(&format!("{table}<w:p><w:r><w:t>end</w:t></w:r></w:p>"))
}

fn run(doc: &mut Doc, ops: Vec<DocOp>) {
    for op in ops {
        doc.apply(&op).unwrap();
    }
}

fn who(r: &Option<Arc<Revision>>) -> String {
    let r = r.as_deref();
    r.map_or("-".into(), |r| format!("{} {:?}", r.author, r.date))
}

/// All that is tracked, and the text, without the markup it came from.
fn state(doc: &Doc) -> Vec<String> {
    let mut out = Vec::new();
    for id in doc.blocks_within(Container::Body) {
        match doc.block(id).unwrap() {
            Block::Table(t) => {
                let old = |c: Option<&TableChange>| {
                    c.map(|c| (c.revision.author.clone(), c.grid.clone(), c.cell))
                };
                out.push(format!("table {:?} {:?}", t.grid, old(t.change())));
                for r in &t.rows {
                    out.push(format!("row {:?}", old(r.change())));
                    for c in &r.cells {
                        let t = c.tracked.as_deref().cloned().unwrap_or_default();
                        let text: String = [
                            &t.row_inserted,
                            &t.row_deleted,
                            &t.inserted,
                            &t.deleted,
                        ]
                        .map(who)
                        .join(" ");
                        let old = old(c.change(TableLevel::Cell));
                        out.push(format!("cell {} {:?} {text} {old:?}", c.span, c.v_merge));
                    }
                }
            }
            Block::Paragraph(p) => {
                let mut at = 0;
                for s in &p.text.spans {
                    let f = &s.format;
                    let text = &p.text.text[at..at + s.len];
                    let url = f.link.as_ref().and_then(|l| l.url.clone());
                    let look = format!("{url:?} {} {}", who(&f.inserted), who(&f.deleted));
                    match out.last_mut() {
                        Some(l) if at > 0 && l.starts_with(&look) => l.push_str(text),
                        _ => out.push(format!("{look} {text}")),
                    }
                    at += s.len;
                }
                out.push("¶".into());
            }
            Block::Opaque(o) => out.push(o.kind.clone()),
        }
    }
    out
}

fn saves(file: &DocxFile, doc: &Doc) -> String {
    let bytes = file.save(doc).unwrap();
    let (again, file) = open(&bytes).unwrap();
    assert_eq!(state(&again), state(doc));
    assert!(changed_parts(&bytes, &file.save(&again).unwrap()).is_empty());
    part_text(&bytes, "/word/document.xml")
}

fn kinds(doc: &Doc) -> Vec<Kind> {
    doc.changes().iter().map(|c| c.kind).collect()
}

/// `text` without the ids of tracked changes, which are given out anew.
fn without_ids(text: &str) -> String {
    let mut parts = text.split(r#" w:id=""#);
    let mut out = parts.next().unwrap_or_default().to_string();
    for p in parts {
        out.push_str(p.split_once('"').map_or("", |p| p.1));
    }
    out
}

#[test]
fn reads_tracked_tables() {
    let bytes = sample();
    let (doc, file) = open(&bytes).unwrap();
    assert!(changed_parts(&bytes, &file.save(&doc).unwrap()).is_empty());
    let t = doc.table(doc.body()[0]).unwrap();
    assert_eq!(
        kinds(&doc),
        [
            Kind::TableFormatted,
            Kind::TableFormatted,
            Kind::TableFormatted,
            Kind::RowInserted,
            Kind::RowDeleted,
            Kind::CellInserted,
            Kind::CellDeleted,
        ]
    );
    let r = t.rows[1].cells[1].inserted().unwrap();
    assert_eq!(r.author, "Sita");
    assert_eq!(r.date.as_deref(), Some("2026-01-02T03:04:00Z"));
    assert_eq!(t.rows[2].cells[0].deleted().unwrap().author, "Ram");
    let first = &t.rows[0].cells[0];
    let table = first.change(TableLevel::Table).unwrap();
    assert_eq!(table.grid.as_deref(), Some(&[1500, 2500][..]));
    let c = first.change(TableLevel::Cell).unwrap();
    assert_eq!(c.cell, Some((1, None, Some(1500))));
}

#[test]
fn an_edit_in_a_tracked_table_keeps_all_of_it() {
    let bytes = sample();
    let before = part_text(&bytes, "/word/document.xml");
    let (mut doc, file) = open(&bytes).unwrap();
    let cell = doc.table(doc.body()[0]).unwrap().rows[0].cells[1].blocks[0];
    let look = doc.paragraph(cell).unwrap().text.format_at(0).unwrap();
    let op = DocOp::insert_text(Pos::new(cell, 1), "!", look.clone());
    run(&mut doc, vec![op]);
    let text = saves(&file, &doc);
    assert_eq!(
        without_ids(&text),
        without_ids(&before).replace("<w:t>b</w:t>", "<w:t>b!</w:t>")
    );
}

#[test]
fn tracked_tables_are_accepted_and_rejected() {
    let (doc, file) = open(&sample()).unwrap();
    let settled = |accept| {
        let mut doc = doc.clone();
        let ops = doc.settle_all_changes(accept);
        run(&mut doc, ops);
        let text = saves(&file, &doc);
        for gone in ["Change", "w:ins", "w:del ", "cellIns", "cellDel"] {
            assert!(!text.contains(gone), "{gone} in {text}");
        }
        (texts(&doc), text)
    };
    let (shown, text) = settled(true);
    assert_eq!(shown.concat(), "पहिलोbnewrowinsend");
    assert!(text.contains(r#"<w:jc w:val="center"/>"#) && text.contains("<w:cantSplit/>"));
    assert!(text.contains(r#"<w:trHeight w:val="400"/>"#));
    let (shown, text) = settled(false);
    assert_eq!(shown.concat(), "पहिलोboldrowdelend");
    assert!(text.contains(r#"<w:tblPr><w:tblW w:w="0" w:type="auto"/><w:jc w:val="right"/></w:tblPr><w:tblGrid><w:gridCol w:w="1500"/><w:gridCol w:w="2500"/></w:tblGrid><w:tr w:rsidR="00AA"><w:trPr><w:tblHeader/></w:trPr><w:tc><w:tcPr><w:tcW w:w="1500" w:type="dxa"/></w:tcPr><w:p>"#), "{text}");
}

fn new_row(doc: &mut Doc, texts: &[&str]) -> ed_model::doc_ops::RowContent {
    let mut out = ed_model::doc_ops::RowContent {
        row: Row::default(),
        blocks: Vec::new(),
    };
    for t in texts {
        let mut cell = Cell::new(doc.new_cell_id());
        cell.blocks = vec![doc.new_block_id()];
        let p = Paragraph::new(t, ParaFormat::default());
        out.blocks.push((cell.blocks[0], Block::Paragraph(p)));
        out.row.cells.push(cell);
    }
    out
}

/// A new document with a tracked row, deleted row, column and link.
fn made() -> Doc {
    let by = |a: &str| Revision::new(a, "2026-12-22T10:05:00Z");
    let mut doc = blank();
    let first = doc.body()[0];
    let text = RichText::plain("see the link", CharFormat::default());
    let at = Pos::new(first, 0);
    run(&mut doc, vec![DocOp::InsertText { at, text }]);
    let mut table = Table {
        grid: vec![3000, 3000],
        ..Table::default()
    };
    let rows = [["एक", "two"], ["three", "चार"], ["five", "six"]];
    let mut blocks = Vec::new();
    for r in rows {
        let r = new_row(&mut doc, &r);
        table.rows.push(r.row);
        blocks.extend(r.blocks);
    }
    let id = doc.new_block_id();
    blocks.push((id, Block::Table(table)));
    let after = doc.new_block_id();
    let p = Paragraph::new("after", ParaFormat::default());
    blocks.push((after, Block::Paragraph(p)));
    let op = DocOp::InsertBlocks {
        parent: Container::Body,
        after: Some(first),
        blocks: ed_model::doc::Fragment {
            top: vec![id, after],
            blocks,
        },
    };
    run(&mut doc, vec![op]);
    let row = new_row(&mut doc, &["new", "नयाँ"]);
    let ops = doc.tracked_insert_row(id, 1, row, &by("Ram"));
    run(&mut doc, ops);
    let ops = doc.tracked_delete_rows(id, 2..3, &by("Sita")).unwrap();
    run(&mut doc, ops);
    let column = new_row(&mut doc, &["c1", "c2", "c3", "c4"]);
    let ops =
        doc.tracked_insert_column(id, 2, 1500, column.row.cells, column.blocks, &by("Gita"));
    run(&mut doc, ops);
    let link = Link {
        url: Some("https://example.com/".into()),
        ..Link::default()
    };
    let (a, b) = (Pos::new(first, 8), Pos::new(first, 12));
    let ops = doc.tracked_format(a, b, &[CharProp::Link(Some(link))], &by("Ram"));
    run(&mut doc, ops.unwrap());
    doc
}

#[test]
fn a_new_document_with_tracked_rows_reads_back() {
    let doc = made();
    let bytes = save_new(&doc).unwrap();
    let (again, _) = open(&bytes).unwrap();
    assert_eq!(state(&again), state(&doc));
    let text = part_text(&bytes, "/word/document.xml");
    assert_eq!(text.matches("<w:cellIns ").count(), 4);
    let row = r#"<w:tr><w:trPr><w:ins w:id=""#;
    assert_eq!(text.matches(row).count(), 1, "{text}");
}

pub(super) fn write_samples(dir: &std::path::Path) {
    let write = |name: &str, bytes: Vec<u8>| std::fs::write(dir.join(name), bytes).unwrap();
    write("tables.docx", save_new(&made()).unwrap());
    let mut yes = made();
    let ops = yes.settle_all_changes(true);
    run(&mut yes, ops);
    write("tables-accepted.docx", save_new(&yes).unwrap());
    let (mut doc, file) = open(&sample()).unwrap();
    write("tables-word.docx", file.save(&doc).unwrap());
    let table = doc.body()[0];
    let ops = doc.tracked_delete_rows(table, 0..1, &Revision::new("Ram", "2026-12-22T10:05:00Z"));
    run(&mut doc, ops.unwrap());
    write("tables-edited.docx", file.save(&doc).unwrap());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(150))]

    #[test]
    fn corrupted_tables_never_panic(
        offset in any::<usize>(),
        junk in proptest::collection::vec(any::<u8>(), 1..12),
        accept in any::<bool>(),
    ) {
        let mut p = Package::open(&sample()).unwrap();
        let mut data = p.part("/word/document.xml").unwrap().to_vec();
        let start = offset % data.len();
        for (i, b) in junk.iter().enumerate() {
            if let Some(d) = data.get_mut(start + i) {
                *d = *b;
            }
        }
        if p.set_part("/word/document.xml", crate::MAIN_CT, data).is_err() {
            return Ok(());
        }
        if let Ok((mut doc, file)) = p.save().map_err(crate::Error::from).and_then(|b| open(&b)) {
            touch_all(&mut doc);
            let _ = file.save(&doc);
            let ops = doc.settle_all_changes(accept);
            run(&mut doc, ops);
            let _ = file.save(&doc);
        }
    }

    /// Random tracked edits of the sample read back as the edited model.
    #[test]
    fn edited_tables_read_back(
        edits in proptest::collection::vec((0..5u8, 0..64usize, 0..64usize, any::<bool>()), 1..8),
    ) {
        let (mut doc, file) = open(&sample()).unwrap();
        let table = doc.body()[0];
        for (what, a, b, who) in edits {
            let by = Revision::new(if who { "Ram" } else { "Gita" }, "2026-12-22T10:05:00Z");
            let Some(t) = doc.table(table) else { break };
            let (rows, columns, simple) = (t.rows.len(), t.grid.len(), t.is_simple());
            let ops = match what {
                0 => {
                    let row = new_row(&mut doc, &vec!["नयाँ"; columns]);
                    doc.tracked_insert_row(table, a % (rows + 1), row, &by)
                }
                1 => doc.tracked_delete_rows(table, a % rows..a % rows + 1, &by).unwrap(),
                2 if simple => {
                    let c = new_row(&mut doc, &vec!["c"; rows]);
                    doc.tracked_insert_column(table, a % (columns + 1), 500, c.row.cells, c.blocks, &by)
                }
                3 if simple => doc.tracked_delete_column(table, a % columns, &by).unwrap(),
                _ => {
                    let changes = doc.changes();
                    match changes.get(a % changes.len().max(1)) {
                        Some(c) => doc.settle_change(c, b % 2 == 0).unwrap(),
                        None => Vec::new(),
                    }
                }
            };
            run(&mut doc, ops);
        }
        saves(&file, &doc);
    }
}
