//! What stays together where a page ends.

use ed_model::doc::{ParaProp, Pos};

use super::columns_tests::{Ed, pieces, text};

/// `n` lines "Body i", one of the paragraphs, number `at`, being the lines
/// "W0", "W1" and so on instead.
fn lines(n: usize, at: usize, count: usize) -> Ed {
    let mut e = text(n);
    choose(&mut e, at, at);
    for i in 0..count {
        if i > 0 {
            e.line_break();
        }
        e.type_text(&format!("W{i}"));
    }
    e
}

/// Selects the paragraphs from `a` to `b`.
fn choose(e: &mut Ed, a: usize, b: usize) {
    let (a, b) = (e.doc().body()[a], e.doc().body()[b]);
    let len = e.doc().paragraph(b).unwrap().text.text.len();
    e.select_range(Pos::new(a, 0), Pos::new(b, len));
}

fn page_of(e: &mut Ed, text: &str) -> usize {
    let all = pieces(e);
    let found: Vec<_> = all.iter().filter(|p| p.3 == text).collect();
    assert_eq!(found.len(), 1, "{text}: {found:?}");
    found[0].0
}

/// How many of the lines "W…" are on the first page.
fn on_first(e: &mut Ed) -> usize {
    let all = pieces(e);
    let mine = all.iter().filter(|p| p.3.starts_with('W'));
    mine.filter(|p| p.0 == 0).count()
}

/// Paragraphs of one line that a page has room for.
fn full() -> usize {
    let mut e = text(120);
    pieces(&mut e).iter().filter(|p| p.0 == 0).count()
}

/// The numbers of lines left on the first page, with ever less room.
fn splits(count: usize, props: &[ParaProp]) -> Vec<usize> {
    let full = full();
    let mut out = Vec::new();
    let at = full - count - 1;
    let mut e = lines(full + 10, at, count);
    choose(&mut e, at, at);
    e.set_paragraph(props.to_vec());
    // Pushed down by less than a line each time.
    for i in 0..count as i32 * 3 + 16 {
        choose(&mut e, 0, 0);
        e.set_paragraph(vec![ParaProp::SpaceAfter(Some(100 * i))]);
        out.push(on_first(&mut e));
    }
    out.dedup();
    out
}

#[test]
fn no_line_is_alone_at_the_end_or_the_start_of_a_page() {
    // As Word breaks them: five lines as 3 and 2 or 2 and 3, three never.
    assert_eq!(splits(5, &[]), [5, 3, 2, 0]);
    assert_eq!(splits(4, &[]), [4, 2, 0]);
    assert_eq!(splits(3, &[]), [3, 0]);
    assert_eq!(splits(2, &[]), [2, 0]);
}

#[test]
fn single_lines_may_be_allowed() {
    let off = [ParaProp::WidowControl(Some(false))];
    assert_eq!(splits(4, &off), [4, 3, 2, 1, 0]);
}

#[test]
fn lines_are_kept_on_one_page() {
    let keep = [ParaProp::KeepLines(Some(true))];
    assert_eq!(splits(5, &keep), [5, 0]);
    // Longer than a page: it cannot be.
    let n = full() + 30;
    let mut e = lines(12, 5, n);
    choose(&mut e, 5, 5);
    e.set_paragraph(keep.to_vec());
    assert!(on_first(&mut e) > 10);
}

#[test]
fn a_heading_goes_to_the_page_of_its_text() {
    let full = full();
    let last = format!("Body {}", full - 1);
    let mut e = text(full + 5);
    assert_eq!(page_of(&mut e, &last), 0);
    choose(&mut e, full - 1, full - 1);
    e.set_paragraph(vec![ParaProp::KeepNext(Some(true))]);
    assert_eq!(page_of(&mut e, &last), 1);
    // Two of them, one below the other.
    choose(&mut e, full - 2, full - 1);
    e.set_paragraph(vec![ParaProp::KeepNext(Some(true))]);
    assert_eq!(page_of(&mut e, &format!("Body {}", full - 2)), 1);
    assert_eq!(page_of(&mut e, &format!("Body {}", full - 3)), 0);
    // Not when everything is kept with everything.
    choose(&mut e, 0, full + 4);
    e.set_paragraph(vec![ParaProp::KeepNext(Some(true))]);
    assert_eq!(page_of(&mut e, "Body 0"), 0);
    let all = pieces(&mut e);
    assert_eq!(all.len(), full + 5);
}

#[test]
fn a_heading_follows_when_the_text_below_it_grows() {
    // Room for the heading and one line of the text, which gets a second.
    let full = full();
    let mut e = text(full + 5);
    choose(&mut e, full - 2, full - 2);
    e.set_paragraph(vec![ParaProp::KeepNext(Some(true))]);
    let heading = format!("Body {}", full - 2);
    assert_eq!(page_of(&mut e, &heading), 0);
    let below = e.doc().body()[full - 1];
    e.select_range(Pos::new(below, 0), Pos::new(below, 0));
    e.type_text("W0");
    e.line_break();
    e.core.reveal();
    assert_eq!(page_of(&mut e, &heading), 1);
}

#[test]
fn a_paragraph_begins_a_page() {
    let mut e = text(9);
    choose(&mut e, 4, 4);
    e.set_paragraph(vec![ParaProp::PageBreakBefore(Some(true))]);
    assert_eq!(page_of(&mut e, "Body 3"), 0);
    assert_eq!(page_of(&mut e, "Body 4"), 1);
    assert_eq!(page_of(&mut e, "Body 5"), 1);
    // Nothing changes for one that is at the top of a page already.
    choose(&mut e, 0, 0);
    e.set_paragraph(vec![ParaProp::PageBreakBefore(Some(true))]);
    assert_eq!(page_of(&mut e, "Body 0"), 0);
    e.undo();
    e.undo();
    assert_eq!(page_of(&mut e, "Body 4"), 0);
}

#[test]
fn paragraphs_of_one_style_have_no_space_between_them() {
    let mut e = text(6);
    choose(&mut e, 0, 5);
    e.set_paragraph(vec![
        ParaProp::SpaceBefore(Some(300)),
        ParaProp::SpaceAfter(Some(300)),
    ]);
    let tops = |e: &mut Ed| -> Vec<i32> { pieces(e).iter().map(|p| p.2).collect() };
    let gap = |t: &[i32], i: usize| t[i + 1] - t[i];
    let wide = tops(&mut e);
    choose(&mut e, 1, 3);
    e.set_paragraph(vec![ParaProp::Contextual(Some(true))]);
    let new = tops(&mut e);
    // 300 twips are 20 px.
    for i in [1, 2] {
        assert!((gap(&new, i) - (gap(&wide, i) - 20)).abs() <= 1);
    }
    // The neighbours keep the space of their own.
    for i in [0, 3] {
        assert!((gap(&new, i) - gap(&wide, i)).abs() <= 1);
    }
}

#[test]
fn what_is_tried_out_leaves_nothing_behind() {
    let mut e = text(5);
    choose(&mut e, 1, 2);
    e.mark_saved();
    let undo = e.can_undo();
    e.set_paragraph(vec![ParaProp::KeepNext(Some(true))]);
    e.undo();
    let (doc, sel) = (e.doc().clone(), e.selection());
    assert!(e.can_redo() && !e.is_modified());
    for n in [100, 200] {
        e.try_out(|e| e.set_paragraph(vec![ParaProp::IndentLeft(Some(n))]));
        let id = e.doc().body()[1];
        assert_eq!(e.doc().paragraph(id).unwrap().format.indent_left, Some(n));
        assert!(e.can_redo() && e.can_undo() == undo && !e.is_modified());
    }
    assert!(e.end_trial());
    assert!(!e.end_trial());
    assert!(e.doc() == &doc && e.selection() == sel);
    assert!(e.redo(), "what was undone before is still there");
}
