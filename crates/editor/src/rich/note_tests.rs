//! Footnotes at the bottom of their page, endnotes after the text.

use ed_model::doc::{Container, NoteKind, Pos};
use ed_render::{Item, Point};

use super::header_tests::{doc, editor, printed};
use super::*;

type Ed = DocEditor<ed_text::FakeShaper>;

fn note(e: &mut Ed, para: usize, kind: NoteKind, text: &str) -> ed_model::doc::NoteId {
    e.close_header();
    let block = e.doc().body()[para];
    let end = e.doc().paragraph(block).unwrap().text.len();
    e.select_range(Pos::new(block, end), Pos::new(block, end));
    let id = e.add_note(kind).unwrap();
    e.type_text(text);
    id
}

/// y of the line holding `text`, by page.
fn find(e: &mut Ed, text: &str) -> Vec<(usize, i32)> {
    e.lay_out_all();
    let pages = printed(e);
    let on = |(p, lines): (usize, &Vec<(i32, String)>)| {
        let hits = lines.iter().filter(|l| l.1.contains(text));
        hits.map(|l| (p, l.0)).collect::<Vec<_>>()
    };
    pages.iter().enumerate().flat_map(on).collect()
}

/// Whether the line holding `text` has `number` raised in it.
fn has_number(e: &mut Ed, number: &str, text: &str) -> bool {
    let (page, y) = find(e, text)[0];
    let lines = &printed(e)[page];
    let raised = |l: &&(i32, String)| l.0 < y && l.0 > y - 9;
    lines.iter().filter(raised).any(|l| l.1 == number)
}

#[test]
fn a_footnote_is_at_the_bottom_of_the_page_it_is_referred_to_on() {
    let mut e = editor(doc(200));
    let before = find(&mut e, "Body 150")[0];
    note(&mut e, 3, NoteKind::Footnote, "First note");
    note(&mut e, 5, NoteKind::Footnote, "Second note");
    note(&mut e, 150, NoteKind::Footnote, "Far note");
    let (first, second) = (find(&mut e, "First note"), find(&mut e, "Second note"));
    assert_eq!((first.len(), second.len()), (1, 1));
    assert_eq!((first[0].0, second[0].0), (0, 0));
    // One under the other, right above the margin: 1122.5 - 96 px.
    assert!(first[0].1 < second[0].1 && second[0].1 < 1027 && second[0].1 > 1000);
    // No line of the text is among them.
    let pages = printed(&mut e);
    let body = pages[0].iter().filter(|l| l.1.starts_with("Body"));
    assert!(body.map(|l| l.0).max().unwrap() < first[0].1 - 14);
    let far = find(&mut e, "Far note");
    let reference = find(&mut e, "Body 149");
    assert_eq!((far.len(), far[0].0), (1, reference[0].0));
    assert!(before.0 <= reference[0].0);
    // Every paragraph is still there once.
    let lines = pages.iter().flatten().filter(|l| l.1.starts_with("Body"));
    assert_eq!(lines.count(), 200);
}

#[test]
fn notes_are_numbered_edited_and_deleted_with_their_numbers() {
    let mut e = editor(doc(4));
    let later = note(&mut e, 3, NoteKind::Footnote, "Later");
    assert_eq!(e.note_open(), Some(later));
    note(&mut e, 1, NoteKind::Footnote, "Earlier");
    assert!(has_number(&mut e, "1", "Earlier"));
    assert!(has_number(&mut e, "2", "Later"));
    assert!(has_number(&mut e, "1", "Body 0") && has_number(&mut e, "2", "Body 2"));
    // Back to the reference, whose deletion takes the note along.
    assert!(e.go_to_reference() && e.note_open().is_none());
    e.backspace();
    assert_eq!(find(&mut e, "Earlier").len(), 0);
    assert!(has_number(&mut e, "1", "Later"));
    e.undo();
    assert!(has_number(&mut e, "1", "Earlier"));
    // A click in a note edits it, a click in the text goes back.
    e.scroll_by(-1e9);
    let y = find(&mut e, "Later")[0].1 as f32;
    e.set_viewport(1200.0);
    e.scroll_by(-1e9);
    e.click(
        Point {
            x: 200.0,
            y: y + 20.0 - 4.0,
        },
        false,
    );
    assert_eq!(e.note_open(), Some(later));
    e.type_text("!");
    e.click(Point { x: 200.0, y: 140.0 }, false);
    assert_eq!(e.note_open(), None);
    while e.undo() {}
    assert_eq!(e.doc(), &doc(4));
}

#[test]
fn endnotes_follow_the_text_and_go_on_over_pages() {
    let mut e = editor(doc(30));
    for k in 0..60 {
        note(&mut e, 1 + k / 3, NoteKind::Endnote, "End");
    }
    let last = find(&mut e, "Body 29")[0];
    let notes = find(&mut e, "End");
    assert_eq!(notes.len(), 60);
    assert!(notes[0] > last && notes.windows(2).all(|w| w[0] < w[1]));
    assert!(notes.iter().all(|n| n.1 < 1027 && n.1 > 96));
    assert_eq!(notes[59].0 + 1, e.page_list().len());
    let ends = printed(&mut e);
    let fourth = ends.iter().flatten().filter(|l| l.1 == "iv");
    // Its reference is in a row with two others.
    assert_eq!(fourth.count(), 1);
    assert!(matches!(
        e.doc().story(e.selection().head.block),
        Some(Container::Note(_))
    ));
}

#[test]
fn a_footnote_in_a_table_stays_clear_of_the_rows() {
    let mut e = editor(doc(2));
    assert!(e.insert_table(50, 2));
    let id = {
        let d = e.doc();
        let t = d.body().iter().find_map(|b| d.table(*b)).unwrap();
        t.rows[4].cells[1].blocks[0]
    };
    e.select_range(Pos::new(id, 0), Pos::new(id, 0));
    e.type_text("Cell");
    e.add_note(NoteKind::Footnote).unwrap();
    e.type_text("In a table");
    let (cell, note) = (find(&mut e, "Cell")[0], find(&mut e, "In a table"));
    assert_eq!((note.len(), note[0].0), (1, cell.0));
    let list = e.page_list();
    let items = e.print_page(&list[0]).items;
    let lowest = items.iter().filter_map(|i| match i {
        Item::Line { from, to, .. } if from.x == to.x => Some(from.y.max(to.y)),
        _ => None,
    });
    let lowest = lowest.fold(0.0, f32::max);
    assert!(lowest > 500.0 && lowest < note[0].1 as f32);
}

/// Lines "name 0", "name 1" and so on, a paragraph each.
fn lines(name: &str, n: usize) -> String {
    let lines: Vec<String> = (0..n).map(|k| format!("{name} {k}.")).collect();
    lines.join("\n")
}

/// Every line of the text and of the notes is on paper once, notes are in
/// order, and on every page all of the text is above all of the notes.
fn check_pages(e: &mut Ed, body: usize, notes: &[(&str, usize)]) -> Vec<Vec<(i32, String)>> {
    e.lay_out_all();
    let mut pages = printed(e);
    // Before the first line of a note is its number.
    let lines = pages.iter_mut().flatten();
    lines.for_each(|l| l.1 = l.1.trim().to_string());
    let places = |text: &str| -> Vec<(usize, i32)> {
        let on = |(p, l): (usize, &Vec<(i32, String)>)| {
            let hits = l.iter().filter(|l| l.1 == text);
            hits.map(|l| (p, l.0)).collect::<Vec<_>>()
        };
        pages.iter().enumerate().flat_map(on).collect()
    };
    let mut before = (0, 0);
    for (name, n) in notes {
        for k in 0..*n {
            let at = places(&format!("{name} {k}."));
            let near: Vec<_> = pages
                .iter()
                .map(|p| {
                    p.iter()
                        .filter(|l| l.1.contains(name))
                        .take(3)
                        .collect::<Vec<_>>()
                })
                .collect();
            assert_eq!(at.len(), 1, "{name} {k}: {near:?}");
            assert!(at[0] > before, "{name} {k} at {at:?} after {before:?}");
            before = at[0];
        }
    }
    let is_body = |l: &&(i32, String)| l.1.starts_with("Body");
    assert_eq!(pages.iter().flatten().filter(is_body).count(), body);
    for page in &pages {
        assert!(page.iter().all(|l| l.0 > 96 && l.0 < 1027), "{page:?}");
        let text = page.iter().filter(is_body).map(|l| l.0).max();
        let is_note = |l: &&(i32, String)| notes.iter().any(|n| l.1.starts_with(n.0));
        let first = page.iter().filter(is_note).map(|l| l.0).min();
        if let (Some(text), Some(first)) = (text, first) {
            assert!(text + 14 < first, "text at {text}, notes from {first}");
        }
    }
    pages
}

#[test]
fn a_footnote_taller_than_the_room_left_goes_on_on_the_next_page() {
    let mut e = editor(doc(120));
    // Body 30 is far down the first page.
    let id = note(&mut e, 30, NoteKind::Footnote, &lines("Long", 30));
    let pages = check_pages(&mut e, 120, &[("Long", 30)]);
    let on = |p: usize, text: &str| pages[p].iter().any(|l| l.1.starts_with(text));
    let on_all: Vec<_> = pages
        .iter()
        .map(|p| (p.first(), p.last(), p.len()))
        .collect();
    assert!(
        on(0, "Body 30") && on(0, "Long 0.") && on(1, "Long 29.") && !on(2, "Long"),
        "{on_all:?}"
    );
    // Both pages have as much of it as there is room for.
    let last = pages[0].iter().map(|l| l.0).max().unwrap();
    assert!(last > 1005, "{last}");
    let last = pages[1].iter().find(|l| l.1 == "Long 29.").unwrap().0;
    assert!(last > 1005, "{last}");
    // What is on the second page can be edited there.
    e.close_header();
    e.set_viewport(1163.0);
    e.scroll_by(-1e9);
    e.scroll_by(1143.0);
    let y = pages[1].iter().find(|l| l.1 == "Long 29.").unwrap().0 as f32;
    // A page and the space above it are 1143 px.
    e.click(
        Point {
            x: 600.0,
            y: y + 20.0 - 4.0,
        },
        false,
    );
    assert_eq!(e.note_open(), Some(id));
    e.type_text(" End");
    assert_eq!(find(&mut e, "Long 29. End").len(), 1);
    // Without its beginning it fits on the page it is referred to on.
    e.undo();
    e.close_header();
    while e.undo() {}
    assert_eq!(e.doc(), &doc(120));
    check_pages(&mut e, 120, &[]);
}

#[test]
fn long_footnotes_take_several_pages_and_the_text_goes_on() {
    let mut e = editor(doc(200));
    note(&mut e, 2, NoteKind::Footnote, &lines("First", 200));
    note(&mut e, 3, NoteKind::Footnote, &lines("Second", 4));
    note(&mut e, 90, NoteKind::Footnote, &lines("Third", 70));
    let notes = [("First", 200), ("Second", 4), ("Third", 70)];
    let pages = check_pages(&mut e, 200, &notes);
    for page in &pages {
        assert!(page.iter().any(|l| l.1.starts_with("Body")));
    }
    // A note at the very end needs pages of its own.
    note(&mut e, 199, NoteKind::Footnote, &lines("Last", 150));
    let notes = [("First", 200), ("Second", 4), ("Third", 70), ("Last", 150)];
    let more = check_pages(&mut e, 200, &notes);
    assert!(more.len() > pages.len());
}

#[test]
fn footnotes_of_any_height_never_run_off_the_page() {
    for (seed, table) in [(1_u32, false), (7, false), (23, true), (99, true)] {
        let mut e = editor(doc(90));
        let mut r = seed;
        let mut next = |n: u32| {
            r = r.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (r >> 16) % n
        };
        let mut at = 0;
        let mut notes = Vec::new();
        for name in ["Ant", "Bee", "Cat", "Dog", "Eel", "Fox"] {
            at += 1 + next(14) as usize;
            let n = 1 + next(60) as usize;
            note(&mut e, at, NoteKind::Footnote, &lines(name, n));
            notes.push((name, n));
        }
        if table {
            e.close_header();
            let first = e.doc().body()[0];
            e.select_range(Pos::new(first, 0), Pos::new(first, 0));
            assert!(e.insert_table(30, 2));
            e.type_text("Cell");
            let n = 1 + next(80) as usize;
            e.add_note(NoteKind::Footnote).unwrap();
            e.type_text(&lines("Aaa", n));
            notes.insert(0, ("Aaa", n));
        }
        check_pages(&mut e, 90, &notes);
    }
}
