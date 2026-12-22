//! The ways to show tracked changes: each must look like the document with
//! the changes accepted or rejected.

use ed_model::doc::{
    Block, Cell, Container, Doc, OBJECT, ParaFormat, Paragraph, Pos, Revision, RichText, Row, Table,
};
use ed_model::doc_ops::RowContent;
use ed_model::history::Document;
use ed_render::{Color, Item};
use ed_text::FakeShaper;
use proptest::prelude::*;

use super::header_tests::editor;
use super::*;

type Ed = DocEditor<FakeShaper>;

fn body(texts: &[&str]) -> Doc {
    let mut doc = Doc::new();
    let blank = doc.body()[0];
    for t in texts {
        let p = Paragraph::new(t, ParaFormat::default());
        doc.append(Container::Body, Block::Paragraph(p)).unwrap();
    }
    let gone = DocOp::DeleteBlocks {
        first: blank,
        count: 1,
    };
    doc.apply(&gone).unwrap();
    doc
}

fn show(e: &mut Ed, show: ShowChanges) {
    let markup = Markup {
        show,
        ..e.markup().clone()
    };
    e.set_markup(markup);
}

/// The lines on the page, without what does not show.
fn lines(e: &mut Ed) -> Vec<String> {
    let mut out = Vec::new();
    for i in 0..e.core.items.len() {
        e.core.ensure_item(i);
        for b in e.core.item_paras(e.core.items[i].id) {
            let Some(l) = e.core.layouts.get(&b).filter(|l| !l.unseen) else {
                continue;
            };
            let text = e.core.para_text(b).to_string();
            let text = l.seen_text().map_or(text, |t| t.to_string());
            for line in &l.lines {
                let shown = text[line.start..line.end].chars();
                let shown = shown.filter(|c| !matches!(c, '\u{2}' | '\n' | &OBJECT));
                out.push(shown.collect::<String>().trim_end().to_string());
            }
        }
    }
    out
}

fn settled(doc: &Doc, accept: bool) -> Ed {
    let mut doc = doc.clone();
    for op in doc.settle_all_changes(accept) {
        doc.apply(&op).unwrap();
    }
    editor(doc)
}

/// Both views show what accepting and rejecting would give, as high.
fn check_views(e: &mut Ed) {
    for (view, accept) in [(ShowChanges::Final, true), (ShowChanges::Original, false)] {
        show(e, view);
        let mut want = settled(e.doc(), accept);
        assert_eq!(lines(e), lines(&mut want), "{view:?}");
        let (is, should) = (e.core.heights.total(), want.core.heights.total());
        assert!((is - should).abs() < 5.0, "{view:?}: {is} and {should}");
    }
    show(e, ShowChanges::All);
}

#[test]
fn text_of_the_other_version_takes_no_room() {
    let long = "word ".repeat(60);
    let mut e = editor(body(&[
        &format!("Start {long}end"),
        "नमस्ते संसार फेरि",
        "last",
    ]));
    e.set_author("Asha");
    e.set_tracking(true);
    let ids = e.doc().body().to_vec();
    // A tab and a line break that go must leave nothing behind.
    e.select_range(Pos::new(ids[0], 6), Pos::new(ids[0], 206));
    e.type_text("new text ");
    let at = "नमस्ते ".len();
    e.select_range(Pos::new(ids[1], at), Pos::new(ids[1], at + "संसार".len()));
    e.type_text("नेपाल");
    e.select_range(Pos::new(ids[2], 0), Pos::new(ids[2], 0));
    e.type_text("Whole new one\n");
    check_views(&mut e);
    show(&mut e, ShowChanges::Final);
    let shown = lines(&mut e);
    assert!(shown[0].starts_with("Start new text word"));
    assert!(shown.contains(&"नमस्ते नेपाल फेरि".to_string()));
    show(&mut e, ShowChanges::Original);
    let shown = lines(&mut e);
    assert!(shown.contains(&"नमस्ते संसार फेरि".to_string()));
    assert!(!shown.contains(&"Whole new one".to_string()));
}

#[test]
fn the_caret_does_not_stop_in_hidden_text() {
    let mut e = editor(body(&["one two three", "gone", "end"]));
    let ids = e.doc().body().to_vec();
    e.set_tracking(true);
    e.select_range(Pos::new(ids[0], 4), Pos::new(ids[0], 8));
    e.delete_selection("Delete");
    e.select_range(Pos::new(ids[1], 0), Pos::new(ids[2], 0));
    e.delete_selection("Delete");
    show(&mut e, ShowChanges::Simple);
    e.select_range(Pos::new(ids[0], 3), Pos::new(ids[0], 3));
    e.move_cursor(Motion::Right, false);
    e.move_cursor(Motion::Right, false);
    // Behind the "t" of "three", which is right after "one ".
    assert_eq!(e.selection().head, Pos::new(ids[0], 9));
    e.move_cursor(Motion::LineEnd, false);
    e.move_cursor(Motion::Right, false);
    assert_eq!(e.selection().head, Pos::new(ids[2], 0));
    e.move_cursor(Motion::Up, false);
    assert_eq!(e.selection().head.block, ids[0]);
}

#[test]
fn colours_and_bars_follow_the_view() {
    let mut e = editor(body(&["one two"]));
    e.set_author("Asha");
    e.set_tracking(true);
    let id = e.doc().body()[0];
    e.select_range(Pos::new(id, 7), Pos::new(id, 7));
    e.type_text(" three");
    let color = Color((author_color("Asha") << 8) | 0xFF);
    let mut seen = |e: &mut Ed| {
        let list = e.display_list().items;
        let colored = list
            .iter()
            .any(|i| matches!(i, Item::Glyphs { color: c, .. } if *c == color));
        let up = |i: &Item| matches!(i, Item::Line { from, to, .. } if from.x == to.x);
        (colored, list.iter().any(up))
    };
    assert_eq!(seen(&mut e), (true, true));
    show(&mut e, ShowChanges::Simple);
    assert_eq!(seen(&mut e), (false, true));
    show(&mut e, ShowChanges::Final);
    assert_eq!(seen(&mut e), (false, false));
    // One kind, or one person, can be left out.
    let without = Markup {
        without: ["Asha".to_string()].into(),
        ..Markup::default()
    };
    e.set_markup(without);
    assert_eq!(seen(&mut e), (false, false));
    let text = Markup {
        text: false,
        ..Markup::default()
    };
    e.set_markup(text);
    assert_eq!(seen(&mut e), (false, false));
    e.set_markup(Markup::default());
    assert_eq!(seen(&mut e), (true, true));
    assert_eq!(e.reviewers(), ["Asha"]);
}

#[test]
fn rows_that_come_or_go_are_left_out() {
    let mut doc = body(&["before", "after"]);
    let row = |doc: &mut Doc, texts: [&str; 2]| {
        let mut row = RowContent {
            row: Row::default(),
            blocks: Vec::new(),
        };
        for t in texts {
            let mut cell = Cell::new(doc.new_cell_id());
            let id = doc.new_block_id();
            cell.blocks.push(id);
            let p = Paragraph::new(t, ParaFormat::default());
            row.row.cells.push(cell);
            row.blocks.push((id, Block::Paragraph(p)));
        }
        row
    };
    let first = row(&mut doc, ["a", "b"]);
    let table = doc.new_block_id();
    let blocks = ed_model::doc::Fragment {
        top: vec![table],
        blocks: std::iter::once((
            table,
            Block::Table(Table {
                grid: vec![3000, 3000],
                rows: vec![first.row],
                origin: None,
            }),
        ))
        .chain(first.blocks)
        .collect(),
    };
    let after = Some(doc.body()[0]);
    doc.apply(&DocOp::InsertBlocks {
        parent: Container::Body,
        after,
        blocks,
    })
    .unwrap();
    let second = row(&mut doc, ["c", "d"]);
    doc.apply(&DocOp::InsertRow {
        table,
        index: 1,
        row: second,
    })
    .unwrap();
    let by = Revision::new("Asha", "2026-12-22T10:00:00Z");
    let new = row(&mut doc, ["e", "f"]);
    for op in doc.tracked_insert_row(table, 1, new, &by) {
        doc.apply(&op).unwrap();
    }
    for op in doc.tracked_delete_rows(table, 0..1, &by).unwrap() {
        doc.apply(&op).unwrap();
    }
    let mut e = editor(doc);
    for (view, accept) in [(ShowChanges::Final, true), (ShowChanges::Original, false)] {
        show(&mut e, view);
        let mut want = settled(e.doc(), accept);
        lines(&mut e);
        lines(&mut want);
        let (is, should) = (e.core.heights.total(), want.core.heights.total());
        assert!((is - should).abs() < 1.0, "{view:?}: {is} and {should}");
    }
}

proptest! {
    #[test]
    fn views_look_like_accepting_and_rejecting(
        edits in prop::collection::vec((any::<prop::sample::Index>(), 0usize..40, 0usize..30, 0usize..4), 1..8),
    ) {
        let mut e = editor(body(&[
            "The first paragraph has words",
            "दोस्रो अनुच्छेद नेपालीमा छ",
            "",
            "Another one\nwith a line\tbreak",
            "The end",
        ]));
        e.set_author("Asha");
        e.set_tracking(true);
        for (para, at, len, what) in edits {
            let ids = e.doc().body().to_vec();
            let id = ids[para.index(ids.len())];
            let text = e.doc().paragraph(id).unwrap().text.text.clone();
            let place = |n: usize| {
                let all: Vec<usize> = text.char_indices().map(|c| c.0).chain([text.len()]).collect();
                all[n % all.len()]
            };
            let (a, b) = (place(at), place(at + len));
            // Text within one paragraph: joined ones are shown apart.
            e.select_range(Pos::new(id, a.min(b)), Pos::new(id, a.max(b)));
            match what {
                0 => e.type_text("xy z"),
                1 => e.type_text("नयाँ "),
                _ => e.delete_selection("Delete"),
            }
        }
        check_views(&mut e);
    }
}

/// `measure ed-editor -- views_speed`
#[test]
#[ignore = "a measurement"]
fn views_speed() {
    let mut doc = Doc::new();
    let by = std::sync::Arc::new(Revision::new("Asha", "2026-12-22T10:00:00Z"));
    for i in 0..10_000 {
        let mut text = RichText::plain("Some words that stay as they are, ", CharFormat::default());
        let deleted = CharFormat {
            deleted: Some(by.clone()),
            ..CharFormat::default()
        };
        text.push_str("some that go ", deleted);
        text.push_str(&format!("and more of them in {i}"), CharFormat::default());
        let format = ParaFormat::default();
        let p = Block::Paragraph(Paragraph { text, format });
        doc.append(Container::Body, p).unwrap();
    }
    let mut e = editor(doc);
    e.set_viewport(1000.0);
    e.display_list();
    for view in [ShowChanges::Final, ShowChanges::Original, ShowChanges::All] {
        let start = std::time::Instant::now();
        show(&mut e, view);
        e.display_list();
        println!("{view:?}: {:?}", start.elapsed());
    }
}
