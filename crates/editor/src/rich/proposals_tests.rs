use ed_model::doc::{BlockId, CharFormat, Container, ParaFormat, Paragraph, Pos};
use ed_model::doc_ops::DocOp;
use ed_model::suggest::Suggestions;
use ed_render::{Item, Point};
use ed_text::FakeShaper;

use super::super::columns_tests::{Ed, text};
use super::*;

/// Proposes `ops`, each as a card of its own.
fn waiting(doc: &Doc, all: &[Vec<DocOp>]) -> (Waiting, Suggestions<Doc>) {
    let mut list = Suggestions::new();
    let mut new = doc.clone();
    let mut cards = Vec::new();
    for (i, ops) in all.iter().enumerate() {
        let id = list
            .propose(&mut new, "Change", "AI", ops.clone())
            .expect("it fits");
        let made = list.get(id).unwrap();
        cards.push((i as u64, made.ops().iter().flat_map(blocks_of).collect()));
        for op in ops {
            new.apply(op).unwrap();
        }
    }
    let touched: Vec<BlockId> = cards
        .iter()
        .flat_map(|c: &(u64, Vec<_>)| c.1.clone())
        .collect();
    let doc = new.marked_since(doc, &touched, &proposer());
    (Waiting { doc, cards }, list)
}

fn show(e: &mut Ed, all: &[Vec<DocOp>]) -> Suggestions<Doc> {
    let (w, list) = waiting(e.doc(), all);
    e.show_proposals(w, || FakeShaper);
    list
}

fn replace(b: BlockId, from: usize, len: usize, new: &str) -> Vec<DocOp> {
    let at = Pos::new(b, from);
    vec![
        DocOp::DeleteText { at, len },
        DocOp::insert_text(at, new, CharFormat::default()),
    ]
}

fn line(after: BlockId, id: u64, said: &str) -> Vec<DocOp> {
    vec![DocOp::insert_paragraph(
        Container::Body,
        Some(after),
        BlockId(id),
        Paragraph::new(said, ParaFormat::default()),
    )]
}

fn colors(e: &mut Ed) -> usize {
    let list = e.display_list();
    let want = ed_render::Color((PROPOSED << 8) | 0xFF);
    let own = |i: &&Item| matches!(i, Item::Glyphs { color, .. } if *color == want);
    list.items.iter().filter(own).count()
}

#[test]
fn proposals_show_and_the_document_has_nothing_of_them() {
    let mut e = text(5);
    e.set_viewport(600.0);
    let ids = e.doc().body().to_vec();
    let before = e.doc().clone();
    assert_eq!(colors(&mut e), 0);
    let ops = [replace(ids[1], 0, 1, "New"), line(ids[2], 5000, "Extra")];
    show(&mut e, &ops);
    assert!(e.has_proposals() && !e.proposals_are_stale());
    assert!(colors(&mut e) > 0);
    assert_eq!(e.doc().body(), before.body());
    for b in &ids {
        assert_eq!(e.doc().paragraph(*b), before.paragraph(*b));
    }
    assert_eq!(e.shown_doc().body().len(), ids.len() + 1);
    e.select_all();
    assert!(!e.selected_text().contains("Extra"));
    // As it is and as it would be.
    e.set_proposal_look(ProposalLook::Before);
    assert_eq!(colors(&mut e), 0);
    assert_eq!(e.shown_doc().body(), before.body());
    e.set_proposal_look(ProposalLook::After);
    assert_eq!(colors(&mut e), 0);
    assert_eq!(e.shown_doc().body().len(), ids.len() + 1);
    e.hide_proposals();
    assert!(!e.has_proposals());
    assert_eq!(colors(&mut e), 0);
}

#[test]
fn typing_beside_a_proposal_goes_on_in_both() {
    let mut e = text(5);
    e.set_viewport(600.0);
    let ids = e.doc().body().to_vec();
    let ops = [replace(ids[1], 0, 1, "New"), line(ids[3], 5000, "Extra")];
    show(&mut e, &ops);
    let said = |d: &Doc, b: BlockId| d.paragraph(b).map(|p| p.text.text.clone());
    let first = said(e.doc(), ids[2]);
    let at = Pos::new(ids[2], 0);
    e.select_range(at, at);
    e.type_text("यहाँ ");
    e.newline();
    e.type_text("x");
    e.backspace();
    assert!(!e.proposals_are_stale());
    for b in e.doc().body().to_vec() {
        if b != ids[1] {
            assert_eq!(said(e.shown_doc(), b), said(e.doc(), b));
        }
    }
    assert_eq!(e.shown_doc().body().len(), e.doc().body().len() + 1);
    while said(e.doc(), ids[2]) != first || e.doc().body().len() != 5 {
        assert!(e.undo());
    }
    assert!(!e.proposals_are_stale());
    assert_eq!(said(e.shown_doc(), ids[2]), said(e.doc(), ids[2]));
    // In the paragraph itself the proposal has to go.
    let at = Pos::new(ids[1], 2);
    e.select_range(at, at);
    assert!(!e.proposals_are_stale());
    e.type_text("y");
    assert!(e.proposals_are_stale());
    assert_eq!(colors(&mut e), 0);
}

#[test]
fn places_are_found_in_both_ways() {
    let mut e = text(4);
    e.set_viewport(600.0);
    let ids = e.doc().body().to_vec();
    let len = e.doc().paragraph(ids[1]).unwrap().text.len();
    // A word of four letters becomes one of six.
    show(
        &mut e,
        &[replace(ids[1], 0, 3, "abcde"), line(ids[1], 5000, "Extra")],
    );
    e.display_list();
    for offset in [0, 3, len] {
        let there = e.place_shown(Pos::new(ids[1], offset));
        assert_eq!(e.place_behind(there), Pos::new(ids[1], offset));
    }
    assert_eq!(e.place_shown(Pos::new(ids[1], len)).offset, len + 6);
    // Something new is behind what it follows.
    let new = Pos::new(BlockId(5000), 2);
    assert_eq!(e.place_behind(new), Pos::new(ids[1], len));
    // A click selects in the document, and shows the caret where it was.
    let spots = e.proposal_spots();
    assert_eq!(spots.iter().map(|s| s.card).collect::<Vec<_>>(), [0, 1]);
    let y = spots[1].parts[0].1 + 6.0;
    e.click(Point::new(60.0, y), false);
    assert_eq!(e.selection().head.block, ids[2]);
    assert!((e.caret_box().y - y).abs() < 30.0);
}

#[test]
fn the_text_in_view_stays_when_proposals_come_and_go() {
    let mut e = text(300);
    e.set_viewport(600.0);
    let ids = e.doc().body().to_vec();
    e.lay_out_all();
    let at = Pos::new(ids[150], 0);
    e.select_range(at, at);
    e.scroll_by(150.0);
    e.display_list();
    let y = e.caret_box().y;
    assert!((0.0..600.0).contains(&y), "{y}");
    let ops: Vec<Vec<DocOp>> = (0..20)
        .map(|i| line(ids[i * 5], 5000 + i as u64, "One more line"))
        .collect();
    show(&mut e, &ops);
    e.display_list();
    assert!((e.caret_box().y - y).abs() < 1.0, "{} {y}", e.caret_box().y);
    // Another list of them, as when some were accepted.
    show(&mut e, &ops[..3]);
    e.display_list();
    assert!((e.caret_box().y - y).abs() < 1.0);
    e.hide_proposals();
    e.display_list();
    assert!((e.caret_box().y - y).abs() < 1.0);
    show(&mut e, &ops);
    assert!(e.go_to_proposal(0));
    let spots = e.proposal_spots();
    assert!(spots.iter().any(|s| s.card == 0));
}

#[test]
fn an_accepted_one_is_tracked_when_changes_are() {
    let mut e = text(3);
    let ids = e.doc().body().to_vec();
    let before = e.doc().paragraph(ids[1]).unwrap().text.text.clone();
    let ops = [replace(ids[1], 0, 1, "New"), line(ids[1], 5000, "Extra")];
    let (_, list) = waiting(e.doc(), &ops);
    e.set_author("Sita");
    e.set_tracking(true);
    let all: Vec<_> = list.iter().flat_map(|s| s.ops()).collect();
    e.accept_proposed("Change", &all).unwrap();
    let changes = e.doc().changes();
    assert!(!changes.is_empty() && changes.iter().all(|c| c.author == "Sita"));
    let now = e.doc().paragraph(ids[1]).unwrap().text.text.clone();
    assert!(now.contains("New") && now.len() == before.len() + 6);
    e.settle_all(false);
    assert_eq!(e.doc().paragraph(ids[1]).unwrap().text.text, before);
    assert_eq!(e.doc().body(), ids);
}

/// Time and memory of a long document: run by name, alone.
#[test]
#[ignore]
fn speed_of_proposals_in_a_long_document() {
    use std::time::Instant;
    let mut e = text(10_000);
    e.set_viewport(900.0);
    let ids = e.doc().body().to_vec();
    let ops: Vec<Vec<DocOp>> = (0..50)
        .map(|i| match i % 2 {
            0 => replace(ids[i * 100], 0, 1, "New words"),
            _ => line(ids[i * 100], 50_000 + i as u64, "One more line"),
        })
        .collect();
    e.display_list();
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    let copy = e.doc().clone();
    println!("a copy: {:.1} ms", ms(t));
    drop(copy);
    let t = Instant::now();
    let (w, _) = waiting(e.doc(), &ops);
    println!("50 proposals marked: {:.1} ms", ms(t));
    let t = Instant::now();
    e.show_proposals(w, || FakeShaper);
    e.display_list();
    println!("shown: {:.1} ms", ms(t));
    let at = Pos::new(ids[5_001], 3);
    e.select_range(at, at);
    e.display_list();
    let mut most: f64 = 0.0;
    let t = Instant::now();
    for _ in 0..200 {
        let one = Instant::now();
        e.type_text("a");
        e.display_list();
        e.proposal_spots();
        most = most.max(ms(one));
    }
    println!("a key: {:.2} ms, most {most:.2} ms", ms(t) / 200.0);
    let t = Instant::now();
    for _ in 0..200 {
        e.scroll_by(120.0);
        e.display_list();
        e.proposal_spots();
    }
    println!("a scroll: {:.2} ms", ms(t) / 200.0);
}
