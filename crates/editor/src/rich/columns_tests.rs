//! Text in columns: where it goes, how it is painted, and finding it again.

use ed_model::doc::{
    Column, Columns, Container, NoteKind, PageNumbers, PageSetup, Pos, SectionStart,
};
use ed_render::Item;

use super::header_tests::doc;
use super::*;

pub(super) type Ed = DocEditor<ed_text::FakeShaper>;

/// Paragraphs "Body 0" and so on, without the empty one of a new document.
pub(super) fn text(n: usize) -> Ed {
    let mut e = super::header_tests::editor(doc(n));
    let first = Pos::new(e.doc().body()[0], 0);
    e.select_range(first, first);
    e.delete_forward();
    assert_eq!(e.doc().body().len(), n);
    e
}

/// A piece of text on paper: page, left edge, baseline and what it says.
pub(super) type Piece = (usize, i32, i32, String);

pub(super) fn pieces(e: &mut Ed) -> Vec<Piece> {
    e.lay_out_all();
    let mut out = Vec::new();
    for (p, page) in e.page_list().iter().enumerate() {
        for item in e.print_page(page).items {
            if let Item::Glyphs { origin, glyphs, .. } = item {
                let text = glyphs.iter().filter_map(|g| char::from_u32(g.id));
                let text: String = text.collect();
                out.push((p, origin.x.round() as i32, origin.y.round() as i32, text));
            }
        }
    }
    out
}

fn columns(e: &mut Ed, columns: Columns) {
    let set = |p: &PageSetup| PageSetup { columns, ..*p };
    assert!(e.change_page_setup(SetupScope::ThisSection, set));
}

/// The caret goes to paragraph `i` and a section starts there.
fn section(e: &mut Ed, i: usize, start: SectionStart) {
    let b = e.doc().body()[i];
    e.select_range(Pos::new(b, 0), Pos::new(b, 0));
    assert!(e.insert_section_break(start));
}

fn find<'a>(all: &'a [Piece], text: &str) -> &'a Piece {
    let found: Vec<&Piece> = all.iter().filter(|p| p.3 == text).collect();
    assert_eq!(found.len(), 1, "{text}: {found:?}");
    found[0]
}

/// Every paragraph "Body n" is on paper once, in reading order.
fn check_order(all: &[Piece], n: usize) {
    let mut before = (0, 0, 0);
    for i in 0..n {
        let p = find(all, &format!("Body {i}"));
        let at = (p.0, p.1, p.2);
        assert!(i == 0 || at > before, "Body {i} at {at:?} after {before:?}");
        before = at;
    }
}

/// A4 with margins of an inch: the text is 601.73 px wide and begins at 96.
#[test]
fn text_runs_down_one_column_and_then_the_next() {
    let mut e = text(200);
    let before = pieces(&mut e);
    let one = before.iter().filter(|p| p.0 == 0).count();
    columns(&mut e, Columns::equal(2, 720));
    let all = pieces(&mut e);
    check_order(&all, 200);
    let left = all.iter().filter(|p| p.0 == 0 && p.1 == 96).count();
    // Half of what is left of the gap, and the gap: (601.73 - 48) / 2 + 48.
    let right = all.iter().filter(|p| p.0 == 0 && p.1 == 96 + 325);
    assert_eq!((left, right.count()), (one, one));
    assert_eq!(all.iter().filter(|p| p.0 == 0).count(), 2 * one);
    // Both begin at the same height.
    assert_eq!(all[0].2, find(&all, &format!("Body {one}")).2);
    assert_eq!(e.page_list().len(), 200usize.div_ceil(2 * one));
}

#[test]
fn the_columns_of_a_section_that_goes_on_below_are_equally_long() {
    let mut e = text(40);
    section(&mut e, 25, SectionStart::Continuous);
    section(&mut e, 5, SectionStart::Continuous);
    // The caret is in the middle of three sections.
    columns(&mut e, Columns::equal(3, 720));
    let all = pieces(&mut e);
    assert_eq!(e.page_list().len(), 1);
    check_order(&all[..5], 5);
    let xs = |i: usize| all.iter().filter(|p| p.1 == i as i32).count();
    let step = ((601.733 - 96.0) / 3.0 + 48.0) as f32;
    let second = 96 + step.round() as usize;
    let third = 96 + (2.0 * step).round() as usize;
    // 20 lines: 7, 7 and 6.
    assert_eq!((xs(second), xs(third)), (7, 6));
    // The last section goes on right below the longest column, without the
    // space of 8 pt after its last paragraph, as measured in Word.
    let line = find(&all, "Body 1").2 - find(&all, "Body 0").2;
    let (last, next) = (find(&all, "Body 11").2, find(&all, "Body 25"));
    assert_eq!((next.0, next.1), (0, 96));
    assert!((next.2 - last - (line - 11)).abs() <= 1, "{last} {next:?}");

    // One line more in the section moves what is below by at most a line.
    let b = e.doc().body()[8];
    e.select_range(Pos::new(b, 0), Pos::new(b, 0));
    for _ in 0..2 {
        e.newline();
    }
    let all = pieces(&mut e);
    let moved = find(&all, "Body 25").2 - next.2;
    assert!((moved - line).abs() <= 1, "{moved} {line}");
    e.undo();
    e.undo();
    let all = pieces(&mut e);
    assert_eq!(find(&all, "Body 25"), next);
}

#[test]
fn every_place_in_columns_is_found_again() {
    let mut e = text(150);
    section(&mut e, 60, SectionStart::Continuous);
    let b = e.doc().body()[0];
    e.select_range(Pos::new(b, 0), Pos::new(b, 0));
    columns(&mut e, Columns::equal(2, 720));
    e.set_viewport(700.0);
    let body = e.doc().body().to_vec();
    for (i, b) in body.iter().enumerate() {
        let at = Pos::new(*b, 3.min(e.doc().paragraph(*b).unwrap().text.len()));
        e.select_range(at, at);
        e.core.reveal();
        let c = e.caret_box();
        assert!(c.y >= 0.0 && c.y + c.h <= 700.5, "{i}: {c:?}");
        e.click(
            Point {
                x: c.x + 0.5,
                y: c.y + c.h * 0.5,
            },
            false,
        );
        assert_eq!(e.selection().head, at, "paragraph {i}");
    }
}

/// Down at the end of a column goes to the top of the next one and keeps the
/// place in the line.
#[test]
fn the_arrow_keys_go_from_column_to_column() {
    let mut e = text(100);
    columns(&mut e, Columns::equal(2, 720));
    let all = pieces(&mut e);
    let one = all.iter().filter(|p| p.0 == 0 && p.1 == 96).count();
    let body = e.doc().body().to_vec();
    let at = Pos::new(body[one - 1], 4);
    e.select_range(at, at);
    // Both ends of the column are in view.
    e.set_viewport(1300.0);
    e.core.reveal();
    // On the page, however far it is scrolled.
    let place = |e: &mut Ed| {
        (
            e.caret_box().x,
            e.scroll_offset() + f64::from(e.caret_box().y),
        )
    };
    let from = place(&mut e);
    e.move_cursor(Motion::Down, false);
    assert_eq!(e.selection().head, Pos::new(body[one], 4));
    let to = place(&mut e);
    assert!(
        to.0 > from.0 + 300.0 && to.1 < from.1 - 500.0,
        "{from:?} {to:?}"
    );
}

#[test]
fn columns_can_have_their_own_widths_and_a_line_between() {
    let long = "word ".repeat(1200);
    let mut e = text(1);
    e.move_cursor(Motion::DocEnd, false);
    e.type_text(&long);
    let own = [
        Column {
            width: 2880,
            gap: 720,
        },
        Column {
            width: 5426,
            gap: 0,
        },
    ];
    let set = Columns {
        separator: true,
        ..Columns::custom(&own).unwrap()
    };
    columns(&mut e, set);
    let all = pieces(&mut e);
    // 2880 twips are 192 px, and 48 between them.
    let (narrow, wide): (Vec<&Piece>, Vec<&Piece>) = all
        .iter()
        .filter(|p| p.0 == 0)
        .partition(|p| p.1 < 96 + 192);
    assert!(narrow.len() > 20 && wide.len() > 20);
    assert!(wide.iter().all(|p| p.1 == 96 + 240));
    let words = |v: &[&Piece]| v.iter().map(|p| p.3.matches("word").count()).max();
    let (w, n) = (words(&wide), words(&narrow));
    assert!(
        w.unwrap() > n.unwrap() * 3 / 2,
        "{w:?} {n:?} {:?}",
        &all[..30]
    );
    // Nothing is lost where the width changes.
    let count: usize = all.iter().map(|p| p.3.matches("word").count()).sum();
    assert_eq!(count, 1200);
    // The line is in the middle of the gap, as long as the text can be.
    let page = e.page_list()[0];
    let lines = e
        .print_page(&page)
        .items
        .into_iter()
        .filter_map(|i| match i {
            Item::Line { from, to, .. } if from.x == to.x => Some((from.x.round(), to.y - from.y)),
            _ => None,
        });
    let lines: Vec<(f32, f32)> = lines.collect();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].0, 96.0 + 192.0 + 24.0);
    assert!(lines[0].1 > 900.0);
}

#[test]
fn breaks_go_to_the_next_column_and_the_next_page() {
    let mut e = text(6);
    columns(&mut e, Columns::equal(2, 720));
    for (i, c) in [(2, "\u{E}"), (4, "\u{C}")] {
        let b = e.doc().body()[i];
        e.select_range(Pos::new(b, 0), Pos::new(b, 0));
        e.insert_text(c, "Break");
    }
    let all = pieces(&mut e);
    let on = |text: &str| {
        let p = all.iter().find(|p| p.3.contains(text)).unwrap();
        (p.0, p.1)
    };
    assert_eq!(on("Body 1"), (0, 96));
    assert_eq!((on("Body 2"), on("Body 3")), ((0, 421), (0, 421)));
    assert_eq!((on("Body 4"), on("Body 5")), ((1, 96), (1, 96)));
}

#[test]
fn footnotes_are_under_the_column_that_refers_to_them() {
    let mut e = text(80);
    columns(&mut e, Columns::equal(2, 720));
    let all = pieces(&mut e);
    let one = all.iter().filter(|p| p.0 == 0 && p.1 == 96).count();
    for (i, text) in [(1, "Left note"), (one + 2, "Right note")] {
        e.close_header();
        let b = e.doc().body()[i];
        let end = e.doc().paragraph(b).unwrap().text.len();
        e.select_range(Pos::new(b, end), Pos::new(b, end));
        e.add_note(NoteKind::Footnote).unwrap();
        e.type_text(text);
    }
    e.close_header();
    let all = pieces(&mut e);
    let note = |text: &str| {
        let p = all.iter().find(|p| p.3.contains(text)).unwrap();
        (p.0, p.1 > 400, p.2 > 980)
    };
    assert_eq!(note("Left note"), (0, false, true));
    assert_eq!(note("Right note"), (0, true, true));
    let body = all.iter().filter(|p| p.3.starts_with("Body"));
    assert_eq!(body.count(), 80);
    // The text of the first column ends above its note.
    let last = all
        .iter()
        .filter(|p| p.0 == 0 && p.1 == 96 && p.3.starts_with("Body"));
    assert!(last.map(|p| p.2).max().unwrap() < 1000);
}

/// Going through a long document in steps shows every line, none twice.
#[test]
fn scrolling_through_columns_shows_everything() {
    let mut e = text(600);
    columns(&mut e, Columns::equal(3, 360));
    e.set_viewport(500.0);
    let mut seen = std::collections::BTreeSet::new();
    let mut before = e.scroll_offset();
    for _ in 0..200 {
        let list = e.display_list();
        let mut now = Vec::new();
        for item in &list.items {
            if let Item::Glyphs { glyphs, origin, .. } = item {
                let text = glyphs.iter().filter_map(|g| char::from_u32(g.id));
                let text: String = text.collect();
                assert!(origin.x < 794.0);
                now.push(text);
            }
        }
        let all = now.len();
        now.sort();
        now.dedup();
        assert_eq!(now.len(), all);
        seen.extend(now);
        e.scroll_by(300.0);
        if e.scroll_offset() == before {
            break;
        }
        before = e.scroll_offset();
    }
    assert_eq!(seen.len(), 600);
    // The last page is short of nothing.
    let pages = e.page_list();
    let last = pages.last().unwrap();
    assert!(before + 500.0 >= last.y + f64::from(last.height));
}

/// A section break takes its columns along, and headers know their pages.
#[test]
fn pages_are_counted_not_columns() {
    let mut e = text(300);
    columns(&mut e, Columns::equal(2, 720));
    e.lay_out_all();
    let n = e.page_list().len();
    e.move_cursor(Motion::DocEnd, false);
    assert_eq!(e.page_info(), (n, n));
    let b = e.doc().body()[150];
    e.select_range(Pos::new(b, 0), Pos::new(b, 0));
    let (page, _) = e.page_info();
    assert!(page > 1 && page < n);
    assert_eq!(e.core.story, Container::Body);
}

/// Columns for selected text make a section of it, in one step.
#[test]
fn selected_text_is_put_into_columns() {
    let mut e = text(30);
    let before = e.doc().clone();
    let body = e.doc().body().to_vec();
    e.select_range(Pos::new(body[10], 0), Pos::new(body[19], 7));
    assert!(e.set_columns(SetupScope::ThisSection, Columns::equal(2, 720)));
    let all = pieces(&mut e);
    let x = |i: usize| find(&all, &format!("Body {i}")).1;
    assert_eq!((x(9), x(10), x(14), x(15)), (96, 96, 96, 421));
    assert_eq!((x(19), x(20), x(29)), (421, 96, 96));
    assert_eq!(e.page_setup().columns.count, 2);
    e.undo();
    assert_eq!(*e.doc(), before);
    // All of it: the section there is.
    e.select_all();
    assert!(e.set_columns(SetupScope::ThisSection, Columns::equal(2, 720)));
    assert_eq!(e.doc().sections().len(), 1);
}

/// What is on the screen: x, y and text.
fn on_screen(e: &mut Ed) -> Vec<(i32, i32, String)> {
    let piece = |item: &Item| match item {
        Item::Glyphs { origin, glyphs, .. } => {
            let text = glyphs.iter().filter_map(|g| char::from_u32(g.id));
            Some((
                origin.x.round() as i32,
                origin.y.round() as i32,
                text.collect(),
            ))
        }
        _ => None,
    };
    e.display_list().items.iter().filter_map(piece).collect()
}

/// Every change of columns shows its result at once, not with the next
/// movement.
#[test]
fn a_change_of_columns_is_shown_at_once() {
    use SectionStart::*;
    let mut e = text(300);
    e.set_viewport(700.0);
    for (at, start, count) in [
        (60, NextPage, 2),
        (120, Continuous, 3),
        (180, OddPage, 1),
        (240, NextPage, 2),
        (180, Continuous, 2),
    ] {
        section(&mut e, at, start);
        let first = on_screen(&mut e);
        assert_eq!(first, on_screen(&mut e), "break before {at}");
        for n in [count, 1, 3, count] {
            columns(&mut e, Columns::equal(n, 720));
            let first = on_screen(&mut e);
            let again = on_screen(&mut e);
            assert_eq!(first, again, "{n} columns from {at}");
            // The section with the caret begins at the margin.
            let body = format!("Body {at}");
            let place = first.iter().find(|p| p.2 == body);
            assert!(place.is_some_and(|p| p.0 == 96), "{n} from {at}: {place:?}");
        }
    }
}

/// Word: 12 points before a paragraph and 8 after the one above leave 4 at
/// the top of a page that a section begins.
#[test]
fn a_section_begins_with_what_is_left_of_the_space_above() {
    use ed_model::doc::ParaProp;
    let mut e = text(4);
    section(&mut e, 2, SectionStart::NextPage);
    let plain = find(&pieces(&mut e), "Body 2").2;
    let b = e.doc().body().to_vec();
    e.select_range(Pos::new(b[1], 0), Pos::new(b[1], 0));
    e.set_paragraph(vec![ParaProp::SpaceAfter(Some(160))]);
    e.select_range(Pos::new(b[2], 0), Pos::new(b[2], 0));
    e.set_paragraph(vec![ParaProp::SpaceBefore(Some(240))]);
    let now = find(&pieces(&mut e), "Body 2").2;
    assert!([5, 6].contains(&(now - plain)), "{plain} {now}");
}

#[test]
fn chapters_with_other_columns_are_shown_at_once() {
    use SectionStart::*;
    let long = "The harvest of the valley depends on the weather. ".repeat(9);
    let mut e = text(1);
    let mut words = String::new();
    for c in 1..=5 {
        words += &format!("Chapter {c}\n");
        (0..6).for_each(|_| words += &format!("{long}\n"));
    }
    e.insert_text(&words, "");
    let kept = [ed_model::doc::ParaProp::SpaceAfter(Some(160))];
    e.select_all();
    e.set_paragraph(kept.to_vec());
    e.set_viewport(720.0);
    let left = |e: &mut Ed| {
        let first = Column {
            width: 2700,
            gap: 720,
        };
        let second = Column {
            width: 5600,
            gap: 0,
        };
        columns(e, Columns::custom(&[first, second]).unwrap());
    };
    for (c, start, n) in [
        (2, NextPage, 2),
        (3, Continuous, 0),
        (4, OddPage, 1),
        (5, NextPage, 1),
    ] {
        section(&mut e, 7 * (c - 1), start);
        let first = on_screen(&mut e);
        assert_eq!(first, on_screen(&mut e), "break before {c}");
        match n {
            0 => left(&mut e),
            n => columns(&mut e, Columns::equal(n, 720)),
        }
        let first = on_screen(&mut e);
        assert_eq!(first, on_screen(&mut e), "columns of {c}");
        let body = format!("Chapter {c}");
        let place = first.iter().find(|p| p.2 == body);
        assert!(place.is_some_and(|p| p.0 == 96), "{c}: {place:?}");
    }
}

/// A little at a time, the estimated number of pages becomes the right one.
#[test]
fn pages_are_counted_in_the_pauses() {
    let time = std::time::Duration::from_micros(50);
    let mut e = text(1);
    e.insert_text(&"The harvest of the valley. ".repeat(20).repeat(3), "");
    let line = "The harvest of the valley depends on the weather. ".repeat(9);
    e.insert_text(&format!("\n{line}").repeat(80), "");
    let right = {
        let mut other = Ed::new(ed_text::FakeShaper, e.doc().clone());
        other.lay_out_all();
        other.page_list().len()
    };
    columns(&mut e, Columns::equal(3, 720));
    e.lay_out_all();
    e.undo();
    let first = Pos::new(e.doc().body()[0], 0);
    e.select_range(first, first);
    assert!(e.is_page_count_open(1000) && !e.is_page_count_open(10));
    let mut turns = 1;
    while !e.lay_out_some(time) {
        turns += 1;
    }
    assert!(turns > 1);
    assert_eq!(e.page_info(), (1, right));
    assert!(!e.is_page_count_open(1000));
    e.type_text("x");
    assert!(e.is_page_count_open(1000));
}

/// The sheet and the number of every section of one page, as real Word gives
/// them, without and with other headers on even pages.
#[test]
fn an_empty_page_keeps_odd_pages_on_the_front() {
    use SectionStart::{EvenPage as V, NextPage as N, OddPage as O};
    type Row = (SectionStart, Option<u32>, (usize, usize), (usize, usize));
    let numbers: [Row; 6] = [
        (N, Some(1), (2, 1), (3, 1)),
        (N, Some(2), (3, 2), (4, 2)),
        (N, Some(4), (4, 4), (6, 4)),
        (N, None, (5, 5), (7, 5)),
        (N, Some(1), (6, 1), (9, 1)),
        (N, Some(3), (7, 3), (11, 3)),
    ];
    let sides: [Row; 8] = [
        (O, None, (3, 3), (3, 3)),
        (O, Some(1), (4, 1), (5, 1)),
        (V, None, (5, 2), (6, 2)),
        (N, None, (6, 3), (7, 3)),
        (V, None, (7, 4), (8, 4)),
        (O, Some(2), (8, 3), (9, 3)),
        (V, Some(2), (9, 2), (10, 2)),
        (N, None, (10, 3), (11, 3)),
    ];
    let moved: [Row; 3] = [
        (O, Some(4), (2, 5), (3, 5)),
        (V, Some(3), (3, 4), (4, 4)),
        (O, None, (4, 5), (5, 5)),
    ];
    for rows in [&numbers[..], &sides, &moved] {
        let mut e = text(rows.len() + 1);
        for (i, row) in rows.iter().enumerate() {
            section(&mut e, i + 1, row.0);
            e.set_page_numbering(PageNumbers::Decimal, row.1);
        }
        for differ in [false, true] {
            e.set_even_and_odd(differ);
            e.lay_out_all();
            for (i, row) in rows.iter().enumerate() {
                let b = e.doc().body()[i + 1];
                e.select_range(Pos::new(b, 0), Pos::new(b, 0));
                let sheet = e.page_info().0;
                let is = (sheet, e.core.page_number(sheet - 1));
                assert_eq!(is, if differ { row.3 } else { row.2 }, "{row:?} {differ}");
            }
        }
    }
}
