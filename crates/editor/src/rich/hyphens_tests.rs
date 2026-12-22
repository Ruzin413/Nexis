//! Words divided at the ends of lines.

use std::sync::Arc;

use ed_model::doc::{Align, Hyphenation, ParaProp, Pos};
use ed_render::Item;
use ed_text::FakeShaper;

use super::*;

type Ed = DocEditor<FakeShaper>;

/// Divides after every third letter.
fn threes(word: &str) -> Vec<usize> {
    let at = word.char_indices().map(|c| c.0);
    at.enumerate()
        .filter(|(n, _)| *n > 0 && n % 3 == 0)
        .map(|c| c.1)
        .collect()
}

fn with(text: &str) -> Ed {
    let mut e = DocEditor::new(FakeShaper, ed_docx::blank());
    e.set_viewport(1000.0);
    e.set_divider(Arc::new(threes));
    e.insert_text(text, "");
    e
}

fn auto(limit: u32) -> Hyphenation {
    Hyphenation {
        auto: true,
        limit,
        ..Hyphenation::default()
    }
}

/// The lines as printed: what they say, and where they end.
fn lines(e: &mut Ed) -> Vec<(String, f32)> {
    let page = e.page_list()[0];
    let mut out: Vec<(i32, String, f32)> = Vec::new();
    for item in e.print_page(&page).items {
        if let Item::Glyphs { origin, glyphs, .. } = item {
            let y = origin.y.round() as i32;
            let text = glyphs.iter().filter_map(|g| char::from_u32(g.id));
            let text: String = text.collect();
            let end = origin.x + glyphs.last().map_or(0.0, |g| g.x);
            match out.last_mut().filter(|l| l.0 == y) {
                Some(l) => {
                    l.1.push_str(&text);
                    l.2 = end;
                }
                None => out.push((y, text, end)),
            }
        }
    }
    out.into_iter().map(|l| (l.1, l.2)).collect()
}

#[test]
fn long_words_are_divided_at_the_ends_of_lines() {
    let text = "abcdefghijklmnopqrstuvwx ".repeat(40);
    let mut e = with(&text);
    let before = lines(&mut e);
    assert!(before.iter().all(|l| !l.0.trim_end().ends_with('-')));
    assert!(e.set_hyphenation(auto(0)));
    let after = lines(&mut e);
    assert!(after.len() < before.len());
    let (last, others) = after.split_last().unwrap();
    assert!(!last.0.ends_with('-'));
    for (l, end) in others {
        if let Some(l) = l.strip_suffix('-') {
            // After three letters, or six and so on.
            let start = l.rfind(' ').map_or(l, |i| &l[i + 1..]);
            let whole = "abcdefghijklmnopqrstuvwx".find(start).unwrap() + start.len();
            assert_eq!(whole % 3, 0, "{l}");
        }
        // Inside the margin: 96 + 601.73.
        assert!(*end < 698.0, "{l} ends at {end}");
    }
    assert!(others.iter().filter(|l| l.0.ends_with('-')).count() > others.len() / 2);
    // The text is what it was, and all of it is there.
    let joined: String = after.iter().map(|l| l.0.trim_end_matches('-')).collect();
    assert_eq!(joined.replace(' ', ""), text.replace(' ', ""));
    e.undo();
    assert_eq!(lines(&mut e), before);
}

#[test]
fn words_in_capitals_are_divided_only_if_wanted() {
    let mut e = with(&"ABCDEFGHIJKLMNOPQRSTUVWX ".repeat(40));
    let any = |e: &mut Ed| lines(e).iter().any(|l| l.0.ends_with('-'));
    for caps in [false, true] {
        e.set_hyphenation(Hyphenation { caps, ..auto(0) });
        assert_eq!(any(&mut e), caps);
    }
}

#[test]
fn hyphens_in_a_row_are_limited_and_a_paragraph_can_do_without() {
    let mut e = with(&"abcdefghijklmnopqrstuvwx ".repeat(60));
    let rows = |e: &mut Ed| -> usize {
        let marks: Vec<bool> = lines(e).iter().map(|l| l.0.ends_with('-')).collect();
        let runs = marks.split(|m| !m).map(<[bool]>::len);
        runs.max().unwrap()
    };
    e.set_hyphenation(auto(0));
    assert!(rows(&mut e) > 2);
    e.set_hyphenation(auto(2));
    assert_eq!(rows(&mut e), 2);
    e.set_hyphenation(auto(1));
    assert_eq!(rows(&mut e), 1);
    e.format_paras("", vec![ParaProp::NoHyphens(Some(true))]);
    assert_eq!(rows(&mut e), 0);
}

#[test]
fn a_soft_hyphen_shows_only_where_the_line_ends() {
    let mut text = "word ".repeat(200);
    text.push_str("begin\u{AD}ninglessly ");
    let mut e = with(&text);
    let shown = |e: &mut Ed| lines(e).iter().filter(|l| l.0.ends_with('-')).count();
    // Moved letter by letter, the word meets the end of a line somewhere.
    let mut seen = [0; 2];
    for _ in 0..90 {
        let first = Pos::new(e.doc().body()[0], 0);
        e.select_range(first, first);
        e.type_text("i");
        seen[shown(&mut e)] += 1;
    }
    assert!(seen[0] > 40 && seen[1] > 0, "{seen:?}");
}

#[test]
fn divided_lines_are_justified_with_their_hyphen() {
    let mut e = with(&"abcdefghijk lmnopqrs tuvw ".repeat(30));
    e.set_hyphenation(auto(0));
    e.set_align(Align::Justify);
    let all = lines(&mut e);
    let ends: Vec<f32> = all[..all.len() - 1]
        .iter()
        .filter(|l| l.0.ends_with('-'))
        .map(|l| l.1)
        .collect();
    assert!(ends.len() > 3);
    let same = |a: f32, b: f32| (a - b).abs() < 0.1;
    assert!(ends.iter().all(|x| same(*x, ends[0])), "{ends:?}");
}
