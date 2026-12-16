use std::cell::Cell;
use std::ops::Range;

use ed_render::{FontId, Glyph, Item, Point};
use ed_text::{Cluster, PathCmd, ShapedText, Shaper};
use proptest::prelude::*;

use ed_model::history::History;

use super::{CURSOR_COLOR, Edit, Editor, Motion, NoChange, SELECTION_COLOR};

/// Several chars form one cluster: Devanagari signs and Latin combining marks
/// join the char before them, and a virama joins the next consonant. Each
/// cluster is `advance * size` wide. Counts `shape` calls.
struct TestShaper {
    calls: Cell<usize>,
    advance: f32,
}

impl TestShaper {
    fn new() -> Self {
        Self {
            calls: Cell::new(0),
            advance: 0.5,
        }
    }
    fn wide() -> Self {
        Self {
            calls: Cell::new(0),
            advance: 1.0,
        }
    }
}

fn is_mark(c: char) -> bool {
    matches!(c,
        '\u{0900}'..='\u{0903}' | '\u{093A}'..='\u{093C}' | '\u{093E}'..='\u{094F}'
        | '\u{0951}'..='\u{0957}' | '\u{0962}'..='\u{0963}' | '\u{0300}'..='\u{036F}'
        | '\u{200C}' | '\u{200D}')
}

fn is_consonant(c: char) -> bool {
    matches!(c, '\u{0915}'..='\u{0939}' | '\u{0958}'..='\u{095F}')
}

/// Cluster boundaries of one paragraph, including 0 and the length.
fn cluster_bounds(text: &str) -> Vec<usize> {
    let mut v = vec![0];
    let mut prev: Option<char> = None;
    for (i, c) in text.char_indices() {
        let joins = prev.is_some_and(|p| is_mark(c) || (p == '\u{094D}' && is_consonant(c)));
        if i > 0 && !joins {
            v.push(i);
        }
        prev = Some(c);
    }
    if v.last() != Some(&text.len()) {
        v.push(text.len());
    }
    v
}

impl Shaper for TestShaper {
    fn shape(&self, text: &str, size: f32) -> ShapedText {
        self.calls.set(self.calls.get() + 1);
        let adv = size * self.advance;
        let mut out = ShapedText {
            ascent: size * 0.8,
            descent: size * 0.2,
            ..Default::default()
        };
        for (k, w) in cluster_bounds(text).windows(2).enumerate() {
            let x = k as f32 * adv;
            let g0 = out.glyphs.len();
            for c in text[w[0]..w[1]].chars() {
                out.glyphs.push(Glyph {
                    font: FontId(0),
                    id: c as u32,
                    x,
                    y: 0.0,
                });
            }
            out.clusters.push(Cluster {
                text: w[0]..w[1],
                glyphs: g0..out.glyphs.len(),
                x,
                advance: adv,
            });
            out.width = x + adv;
        }
        out
    }
    fn graphemes(&self, text: &str) -> Vec<usize> {
        cluster_bounds(text)
    }
    fn line_breaks(&self, text: &str) -> Vec<usize> {
        let mut v: Vec<usize> = text.match_indices(' ').map(|(i, _)| i + 1).collect();
        if v.last() != Some(&text.len()) {
            v.push(text.len());
        }
        v
    }
    fn word_at(&self, text: &str, at: usize) -> Range<usize> {
        let space = text[at..].starts_with(' ');
        let start = text[..at]
            .rfind(|c: char| (c == ' ') != space)
            .map_or(0, |i| i + 1);
        let end = text[at..]
            .find(|c: char| (c == ' ') != space)
            .map_or(text.len(), |i| at + i);
        start..end
    }
    fn outline(&self, _: FontId, _: u32, _: f32) -> Vec<PathCmd> {
        Vec::new()
    }
}

// Font size 10: clusters are 5 px wide, lines 12 px apart, baseline at 9.
fn editor(text: &str, width: f32, height: f32) -> Editor<TestShaper> {
    let mut e = Editor::new(TestShaper::new(), text, 10.0);
    e.set_viewport(width, height);
    e
}

fn glyph_text(glyphs: &[Glyph]) -> String {
    glyphs.iter().filter_map(|g| char::from_u32(g.id)).collect()
}

/// Visible text lines as (baseline y, text).
fn lines(e: &mut Editor<TestShaper>) -> Vec<(f32, String)> {
    e.display_list()
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Glyphs { origin, glyphs, .. } => Some((origin.y, glyph_text(glyphs))),
            _ => None,
        })
        .collect()
}

fn cursor_rect(e: &mut Editor<TestShaper>) -> Option<(f32, f32)> {
    e.display_list().items.iter().find_map(|i| match i {
        Item::Rect { rect, color } if *color == CURSOR_COLOR => Some((rect.x, rect.y)),
        _ => None,
    })
}

fn pt(x: f32, y: f32) -> Point {
    Point { x, y }
}

#[test]
fn text_paragraphs_and_newline_normalisation() {
    let mut e = editor("ab\r\ncd\re", 1000.0, 100.0);
    assert_eq!(e.text(), "ab\ncd\ne");
    assert_eq!(e.text_in(1..5), "b\ncd");
    assert_eq!(e.text_in(Range { start: 5, end: 1 }), "b\ncd");
    e.insert("x\r\ny\rz");
    assert_eq!(e.text(), "x\ny\nzab\ncd\ne");
    assert_eq!(e.selection(), (5, 5));
    let mut e = editor("", 1000.0, 100.0);
    e.insert("a\n");
    assert_eq!(e.text(), "a\n");
    assert_eq!(e.selection(), (2, 2));
}

#[test]
fn wraps_greedily_and_spaces_hang_past_the_edge() {
    // 20 px holds four clusters.
    let mut e = editor("ab cd     ef", 20.0, 100.0);
    assert_eq!(
        lines(&mut e),
        vec![
            (9.0, "ab ".into()),
            (21.0, "cd     ".into()),
            (33.0, "ef".into())
        ]
    );
}

#[test]
fn long_word_breaks_at_a_cluster_boundary() {
    let word = "abcक्षिdef";
    let mut e = editor(word, 17.0, 100.0);
    let got: Vec<String> = lines(&mut e).into_iter().map(|l| l.1).collect();
    assert_eq!(got, ["abc", "क्षिde", "f"]);
    // A cluster wider than the line still goes whole onto one line.
    let mut e = editor("क्षिक्षि", 3.0, 100.0);
    let got: Vec<String> = lines(&mut e).into_iter().map(|l| l.1).collect();
    assert_eq!(got, ["क्षि", "क्षि"]);
}

#[test]
fn width_change_rewraps_without_reshaping() {
    let mut e = editor("aa bb cc\ndd ee", 1000.0, 100.0);
    assert_eq!(lines(&mut e).len(), 2);
    let shaped = e.shaper().calls.get();
    e.set_viewport(15.0, 100.0);
    let got: Vec<String> = lines(&mut e).into_iter().map(|l| l.1).collect();
    assert_eq!(got, ["aa ", "bb ", "cc", "dd ", "ee"]);
    assert_eq!(e.shaper().calls.get(), shaped);
}

#[test]
fn cursor_moves_over_whole_clusters() {
    let mut e = editor("aक्षिb\nc", 1000.0, 100.0);
    let mut heads = Vec::new();
    for _ in 0..5 {
        e.move_cursor(Motion::Right, false);
        heads.push(e.selection().1);
    }
    assert_eq!(heads, [1, 13, 14, 15, 16]);
    heads.clear();
    for _ in 0..5 {
        e.move_cursor(Motion::Left, false);
        heads.push(e.selection().1);
    }
    assert_eq!(heads, [15, 14, 13, 1, 0]);
}

#[test]
fn word_motion() {
    let mut e = editor("ab  cd ef", 1000.0, 100.0);
    let mut heads = Vec::new();
    for _ in 0..3 {
        e.move_cursor(Motion::WordRight, false);
        heads.push(e.selection().1);
    }
    for _ in 0..3 {
        e.move_cursor(Motion::WordLeft, false);
        heads.push(e.selection().1);
    }
    assert_eq!(heads, [2, 6, 9, 7, 4, 0]);
}

#[test]
fn up_and_down_keep_the_preferred_x() {
    let mut e = editor("abcdef\nab\nabcdef", 1000.0, 100.0);
    e.click(pt(25.0, 0.0), false);
    assert_eq!(e.selection(), (5, 5));
    let mut heads = Vec::new();
    for m in [Motion::Down, Motion::Down, Motion::Up, Motion::Up] {
        e.move_cursor(m, false);
        heads.push(e.selection().1);
    }
    assert_eq!(heads, [9, 15, 9, 5]);
    // Down on the last line goes to the end, Up on the first to the start.
    e.move_cursor(Motion::DocEnd, false);
    e.move_cursor(Motion::Down, false);
    assert_eq!(e.selection().1, 16);
    e.move_cursor(Motion::DocStart, false);
    e.move_cursor(Motion::Up, false);
    assert_eq!(e.selection().1, 0);
}

#[test]
fn position_at_a_soft_wrap() {
    // Lines: "ab " (0..3), "cd " (3..6), "ef".
    let mut e = editor("ab cd ef", 20.0, 100.0);
    // End reaches offset 3 and shows it at the end of the first line.
    e.move_cursor(Motion::LineEnd, false);
    assert_eq!(e.selection(), (3, 3));
    assert_eq!(cursor_rect(&mut e), Some((15.0, 0.0)));
    // Home from there stays on the first line.
    e.move_cursor(Motion::LineStart, false);
    assert_eq!(e.selection(), (0, 0));
    // Reached any other way, offset 3 is the start of the second line.
    e.click(pt(0.0, 15.0), false);
    assert_eq!(e.selection(), (3, 3));
    assert_eq!(cursor_rect(&mut e), Some((0.0, 12.0)));
    e.move_cursor(Motion::LineEnd, false);
    assert_eq!(e.selection(), (6, 6));
    assert_eq!(cursor_rect(&mut e), Some((15.0, 12.0)));
    // End on a paragraph's last line goes to its end.
    e.move_cursor(Motion::Down, false);
    e.move_cursor(Motion::LineEnd, false);
    assert_eq!(e.selection(), (8, 8));
    // Typing at the upstream position inserts at that offset.
    e.move_cursor(Motion::DocStart, false);
    e.move_cursor(Motion::LineEnd, false);
    e.insert("x");
    assert_eq!(e.text(), "ab xcd ef");
}

#[test]
fn left_or_right_collapses_a_selection() {
    let mut e = editor("abc def", 1000.0, 100.0);
    e.select_all();
    e.move_cursor(Motion::Left, false);
    assert_eq!(e.selection(), (0, 0));
    e.select_all();
    e.move_cursor(Motion::Right, false);
    assert_eq!(e.selection(), (7, 7));
    e.move_cursor(Motion::Left, true);
    e.move_cursor(Motion::Left, true);
    assert_eq!(e.selection(), (7, 5));
    e.move_cursor(Motion::Right, false);
    assert_eq!(e.selection(), (7, 7));
    // A collapse inside a cluster snaps to its edge.
    let mut e2 = editor("aकि", 1000.0, 100.0);
    e2.compose_utf16(Some(2..2), "", None);
    assert_eq!(e2.selection(), (4, 4));
    e2.move_cursor(Motion::Left, true);
    assert_eq!(e2.selection(), (4, 1));
    e2.move_cursor(Motion::Right, false);
    assert_eq!(e2.selection(), (7, 7));
}

#[test]
fn click_places_at_the_nearest_cluster_edge() {
    // Clusters: "a" 0..5 px, "क्षि" 5..10 px, "b" 10..15 px.
    let mut e = editor("aक्षिb\nxyz", 1000.0, 100.0);
    e.click(pt(7.0, 5.0), false);
    assert_eq!(e.selection(), (1, 1));
    e.click(pt(8.0, 5.0), false);
    assert_eq!(e.selection(), (13, 13));
    e.click(pt(100.0, 5.0), false);
    assert_eq!(e.selection(), (14, 14));
    e.click(pt(6.0, 14.0), true);
    assert_eq!(e.selection(), (14, 16));
    e.click(pt(12.0, 500.0), false);
    assert_eq!(e.selection(), (17, 17));
    e.click(pt(12.0, -5.0), false);
    assert_eq!(e.selection(), (0, 0));
    assert_eq!(e.offset_utf16_at(pt(8.0, 5.0)), 5);
    e.select_word_at(pt(16.0, 14.0));
    assert_eq!(e.selection(), (15, 18));
}

#[test]
fn backspace_removes_one_devanagari_code_point() {
    let mut e = editor("क्ष", 1000.0, 100.0);
    e.move_cursor(Motion::DocEnd, false);
    e.backspace();
    assert_eq!(e.text(), "क्");
    e.backspace();
    assert_eq!(e.text(), "क");
    e.backspace();
    assert_eq!(e.text(), "");
    e.backspace();
    assert_eq!(e.text(), "");
    // Other clusters go whole.
    let mut e = editor("ae\u{301}", 1000.0, 100.0);
    e.move_cursor(Motion::DocEnd, false);
    e.backspace();
    assert_eq!(e.text(), "a");
    // At a paragraph start Backspace joins the paragraphs.
    let mut e = editor("a\nकि", 1000.0, 100.0);
    e.move_cursor(Motion::Down, false);
    e.backspace();
    assert_eq!(e.text(), "aकि");
    assert_eq!(e.selection(), (1, 1));
}

#[test]
fn delete_removes_the_whole_next_cluster() {
    let mut e = editor("किa\nb", 1000.0, 100.0);
    e.delete_forward();
    assert_eq!(e.text(), "a\nb");
    e.move_cursor(Motion::Right, false);
    e.delete_forward();
    assert_eq!(e.text(), "ab");
    e.move_cursor(Motion::DocEnd, false);
    e.delete_forward();
    assert_eq!(e.text(), "ab");
    e.select_all();
    e.delete_forward();
    assert_eq!(e.text(), "");
}

#[test]
fn composition_follows_the_input_handler() {
    let mut e = editor("hello", 1000.0, 100.0);
    e.click(pt(5.0, 0.0), false);
    e.click(pt(15.0, 0.0), true);
    assert_eq!(e.selection_utf16(), (1..3, false));
    // Replaces the selection; `selected` is relative to the new text.
    e.compose_utf16(None, "xy", Some(1..1));
    assert_eq!(e.text(), "hxylo");
    assert_eq!(e.composition_utf16(), Some(1..3));
    assert_eq!(e.selection(), (2, 2));
    // Then replaces the composition.
    e.compose_utf16(None, "xyz", None);
    assert_eq!(e.text(), "hxyzlo");
    assert_eq!(e.composition_utf16(), Some(1..4));
    assert_eq!(e.selection(), (4, 4));
    // Insert commits by replacing the composition.
    e.insert("Q");
    assert_eq!(e.text(), "hQlo");
    assert_eq!(e.composition_utf16(), None);
    assert_eq!(e.selection(), (2, 2));
    // Empty text ends the composition and removes it.
    e.compose_utf16(None, "ab", None);
    e.compose_utf16(None, "", None);
    assert_eq!(e.text(), "hQlo");
    assert_eq!(e.composition_utf16(), None);
    // An explicit range wins.
    e.compose_utf16(None, "zz", None);
    e.compose_utf16(Some(0..1), "H", None);
    assert_eq!(e.text(), "HQzzlo");
    assert_eq!(e.composition_utf16(), Some(0..1));
    e.end_composition();
    assert_eq!(e.composition_utf16(), None);
    e.replace_utf16(None, "!");
    assert_eq!(e.text(), "H!Qzzlo");
}

#[test]
fn utf16_offsets_are_clamped() {
    // UTF-16: "a" 0, emoji 1..3, "b" 3, "\n" 4, emoji 5..7.
    let mut e = editor("a😀b\n😀", 1000.0, 100.0);
    assert_eq!(e.text_utf16(0..100), "a😀b\n😀");
    assert_eq!(e.text_utf16(5..7), "😀");
    assert_eq!(e.text_utf16(2..4), "😀b");
    e.move_cursor(Motion::DocEnd, false);
    assert_eq!(e.selection_utf16(), (7..7, false));
    e.move_cursor(Motion::Left, true);
    assert_eq!(e.selection_utf16(), (5..7, true));
    assert!(e.bounds_utf16(50..90).is_some());
    let b = e.bounds_utf16(1..3).unwrap();
    assert_eq!((b.x, b.y, b.w, b.h), (5.0, 0.0, 5.0, 12.0));
    // Mid-surrogate start moves to the start of the emoji.
    e.replace_utf16(Some(2..3), "X");
    assert_eq!(e.text(), "aXb\n😀");
    e.compose_utf16(Some(4..100), "न", Some(Range { start: 9, end: 1 }));
    assert_eq!(e.text(), "aXb\nन");
    assert_eq!(e.composition_utf16(), Some(4..5));
}

#[test]
fn display_list_is_ordered_and_visible_only() {
    let text: Vec<String> = (0..50).map(|i| format!("p{i}")).collect();
    let mut e = editor(&text.join("\n"), 1000.0, 36.0);
    e.compose_utf16(None, "ab", Some(0..1));
    let rank = |i: &Item| match i {
        Item::Rect { color, .. } if *color == SELECTION_COLOR => 0,
        Item::Glyphs { .. } | Item::Image { .. } => 1,
        Item::Line { .. } => 2,
        Item::Rect { .. } => 3,
        _ => 4,
    };
    let items = e.display_list().items;
    let ranks: Vec<i32> = items.iter().map(rank).collect();
    assert_eq!(ranks, [0, 1, 1, 1, 2]);
    e.end_composition();
    e.move_cursor(Motion::Right, false);
    let ranks: Vec<i32> = e.display_list().items.iter().map(rank).collect();
    assert_eq!(ranks, [1, 1, 1, 3]);
    e.move_cursor(Motion::Down, true);
    let items = e.display_list().items;
    let ranks: Vec<i32> = items.iter().map(rank).collect();
    assert_eq!(ranks, [0, 0, 1, 1, 1]);
    // The selection reaches across the newline, which is marked.
    let Item::Rect { rect, .. } = items[0] else {
        panic!()
    };
    assert_eq!((rect.x, rect.w), (5.0, 19.0));
}

#[test]
fn viewport_follows_the_cursor() {
    let text: Vec<String> = (0..100).map(|i| format!("line {i}")).collect();
    let mut e = editor(&text.join("\n"), 1000.0, 120.0);
    e.move_cursor(Motion::DocEnd, false);
    assert_eq!(cursor_rect(&mut e), Some((35.0, 108.0)));
    assert_eq!(lines(&mut e).last(), Some(&(117.0, "line 99".into())));
    e.move_cursor(Motion::DocStart, false);
    assert_eq!(cursor_rect(&mut e), Some((0.0, 0.0)));
    for _ in 0..15 {
        e.move_cursor(Motion::Down, false);
    }
    assert_eq!(cursor_rect(&mut e), Some((0.0, 108.0)));
    e.move_cursor(Motion::DocStart, false);
    for _ in 0..30 {
        e.insert("\n");
        let (_, y) = cursor_rect(&mut e).unwrap();
        assert!((0.0..=108.0).contains(&y));
    }
    assert_eq!(cursor_rect(&mut e), Some((0.0, 108.0)));
    e.scroll_by(-1000.0);
    assert_eq!(cursor_rect(&mut e), None);
    assert!(lines(&mut e).is_empty());
}

#[test]
fn typing_in_a_long_document_reshapes_one_paragraph() {
    let text: Vec<String> = (0..10_000)
        .map(|i| format!("paragraph {i} with a few words in it"))
        .collect();
    let mut e = editor(&text.join("\n"), 120.0, 300.0);
    e.display_list();
    let first = e.shaper().calls.get();
    assert!(first < 50, "shaped {first} paragraphs to show one screen");
    e.scroll_by(500_000.0);
    e.display_list();
    e.click(pt(30.0, 100.0), false);
    e.display_list();
    let before = e.shaper().calls.get();
    for c in ["x", "y", "क", "ि", " "] {
        e.insert(c);
        e.display_list();
    }
    assert_eq!(e.shaper().calls.get() - before, 5);
    // Enter at the end of a paragraph shapes only the new empty one.
    e.move_cursor(Motion::Down, false);
    while e.text_in(e.selection().1..e.selection().1 + 1) != "\n" {
        e.move_cursor(Motion::Right, false);
    }
    e.display_list();
    let before = e.shaper().calls.get();
    e.insert("\n");
    e.display_list();
    assert!(e.shaper().calls.get() - before <= 1);
}

#[test]
fn correcting_estimates_does_not_move_visible_text() {
    // Clusters are 10 px but the estimate assumes 5 px, so every paragraph
    // is taller than estimated until laid out.
    let text: Vec<String> = (0..2000)
        .map(|i| {
            format!(
                "{} aaaa bbbb cccc dddd eeee ffff gggg",
                char::from_u32(0x4E00 + i).unwrap()
            )
        })
        .collect();
    let mut e = Editor::new(TestShaper::wide(), &text.join("\n"), 10.0);
    e.set_viewport(100.0, 100.0);
    e.scroll_by(30_000.0);
    let tops = |e: &mut Editor<TestShaper>| -> Vec<(u32, f32)> {
        e.display_list()
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Glyphs { origin, glyphs, .. } if glyphs[0].id >= 0x4E00 => {
                    Some((glyphs[0].id, origin.y))
                }
                _ => None,
            })
            .collect()
    };
    let mut prev = tops(&mut e);
    for _ in 0..80 {
        e.scroll_by(-1.0);
        let now = tops(&mut e);
        for (id, y) in &prev {
            if let Some((_, y2)) = now.iter().find(|(id2, _)| id2 == id) {
                assert_eq!(*y2, y + 1.0);
            }
        }
        prev = now;
    }
}

// ---- Random operations against a String model ----

#[derive(Clone, Debug)]
enum Op {
    Insert(String),
    Backspace,
    Delete,
    Move(Motion, bool),
    Click(f32, f32, bool),
    Word(f32, f32),
    All,
    Compose(Option<Range<usize>>, String, Option<Range<usize>>),
    Replace(Option<Range<usize>>, String),
    EndComposition,
    Viewport(f32, f32),
    Scroll(f32),
}

fn text_strategy() -> impl Strategy<Value = String> {
    let pieces = vec![
        "a", "b", " ", "  ", "\n", "\r\n", "\r", "क", "्", "ष", "ि", "ं", "😀", "e\u{301}",
    ];
    prop::collection::vec(prop::sample::select(pieces), 0..5).prop_map(|v| v.concat())
}

fn range_strategy() -> impl Strategy<Value = Option<Range<usize>>> {
    prop::option::of((0..30usize, 0..30usize).prop_map(|(a, b)| a..b))
}

fn op_strategy() -> impl Strategy<Value = Op> {
    let motion = prop::sample::select(vec![
        Motion::Left,
        Motion::Right,
        Motion::WordLeft,
        Motion::WordRight,
        Motion::Up,
        Motion::Down,
        Motion::LineStart,
        Motion::LineEnd,
        Motion::DocStart,
        Motion::DocEnd,
    ]);
    prop_oneof![
        3 => text_strategy().prop_map(Op::Insert),
        2 => Just(Op::Backspace),
        1 => Just(Op::Delete),
        4 => (motion, any::<bool>()).prop_map(|(m, x)| Op::Move(m, x)),
        1 => (-10.0f32..60.0, -10.0f32..80.0, any::<bool>()).prop_map(|(x, y, s)| Op::Click(x, y, s)),
        1 => (-10.0f32..60.0, -10.0f32..80.0).prop_map(|(x, y)| Op::Word(x, y)),
        1 => Just(Op::All),
        2 => (range_strategy(), text_strategy(), range_strategy()).prop_map(|(r, t, s)| Op::Compose(r, t, s)),
        1 => (range_strategy(), text_strategy()).prop_map(|(r, t)| Op::Replace(r, t)),
        1 => Just(Op::EndComposition),
        1 => prop::sample::select(vec![(30.0, 50.0), (7.0, 24.0), (1000.0, 300.0), (100.0, 0.0)])
            .prop_map(|(w, h)| Op::Viewport(w, h)),
        1 => (-50.0f32..50.0).prop_map(Op::Scroll),
    ]
}

fn norm(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

fn model_from_utf16(s: &str, u: usize) -> usize {
    let mut acc = 0;
    for (b, c) in s.char_indices() {
        if acc + c.len_utf16() > u {
            return b;
        }
        acc += c.len_utf16();
    }
    s.len()
}

fn model_to_utf16(s: &str, b: usize) -> usize {
    s[..b].encode_utf16().count()
}

/// Cluster edges of the paragraph containing `at`, as offsets into `s`.
fn model_edges(s: &str, at: usize) -> Vec<usize> {
    let start = s[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = s[at..].find('\n').map_or(s.len(), |i| at + i);
    cluster_bounds(&s[start..end])
        .into_iter()
        .map(|b| start + b)
        .collect()
}

fn devanagari(c: char) -> bool {
    ('\u{0900}'..='\u{097F}').contains(&c)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]
    #[test]
    fn random_operations_match_a_string_model(
        init in text_strategy(),
        ops in prop::collection::vec(op_strategy(), 0..40),
    ) {
        let mut e = Editor::new(TestShaper::new(), &init, 10.0);
        e.set_viewport(30.0, 50.0);
        let mut model = norm(&init);
        let mut comp: Option<Range<usize>> = None;
        for op in ops {
            let (a, h) = e.selection();
            let sel = a.min(h)..a.max(h);
            let mut moved = None;
            match op.clone() {
                Op::Insert(t) => {
                    e.insert(&t);
                    let r = comp.take().unwrap_or(sel);
                    model.replace_range(r, &norm(&t));
                }
                Op::Backspace => {
                    e.backspace();
                    if !sel.is_empty() {
                        model.replace_range(sel, "");
                        comp = None;
                    } else if h > 0 {
                        let from = if model[..h].ends_with('\n') {
                            h - 1
                        } else {
                            let prev = *model_edges(&model, h).iter().rev().find(|&&b| b < h).unwrap();
                            let cluster = &model[prev..h];
                            let last = cluster.chars().next_back().unwrap();
                            if cluster.chars().count() > 1 && cluster.chars().any(devanagari) {
                                h - last.len_utf8()
                            } else {
                                prev
                            }
                        };
                        model.replace_range(from..h, "");
                        comp = None;
                    }
                }
                Op::Delete => {
                    e.delete_forward();
                    if !sel.is_empty() {
                        model.replace_range(sel, "");
                        comp = None;
                    } else if h < model.len() {
                        let to = if model[h..].starts_with('\n') {
                            h + 1
                        } else {
                            *model_edges(&model, h).iter().find(|&&b| b > h).unwrap()
                        };
                        model.replace_range(h..to, "");
                        comp = None;
                    }
                }
                Op::Move(m, extend) => {
                    e.move_cursor(m, extend);
                    moved = Some(extend);
                }
                Op::Click(x, y, extend) => {
                    e.click(pt(x, y), extend);
                    moved = Some(extend);
                }
                Op::Word(x, y) => {
                    e.select_word_at(pt(x, y));
                    moved = Some(true);
                    let (a, _) = e.selection();
                    prop_assert!(model_edges(&model, a).contains(&a));
                }
                Op::All => {
                    e.select_all();
                    prop_assert_eq!(e.selection(), (0, model.len()));
                }
                Op::Compose(r, t, s) => {
                    e.compose_utf16(r.clone(), &t, s);
                    let r = match r {
                        Some(r) => {
                            let (x, y) = (model_from_utf16(&model, r.start), model_from_utf16(&model, r.end));
                            x.min(y)..x.max(y)
                        }
                        None => comp.clone().unwrap_or(sel),
                    };
                    let t = norm(&t);
                    model.replace_range(r.clone(), &t);
                    comp = (!t.is_empty()).then(|| r.start..r.start + t.len());
                }
                Op::Replace(r, t) => {
                    e.replace_utf16(r.clone(), &t);
                    let r = match r {
                        Some(r) => {
                            let (x, y) = (model_from_utf16(&model, r.start), model_from_utf16(&model, r.end));
                            x.min(y)..x.max(y)
                        }
                        None => comp.clone().unwrap_or(sel),
                    };
                    model.replace_range(r, &norm(&t));
                    comp = None;
                }
                Op::EndComposition => {
                    e.end_composition();
                    comp = None;
                }
                Op::Viewport(w, h) => e.set_viewport(w, h),
                Op::Scroll(dy) => e.scroll_by(dy),
            }
            e.display_list();
            prop_assert_eq!(e.text(), model.clone(), "after {:?}", op);
            prop_assert_eq!(e.text_utf16(0..usize::MAX), model.clone());
            let (a, h) = e.selection();
            prop_assert!(a <= model.len() && h <= model.len());
            prop_assert!(model.is_char_boundary(a) && model.is_char_boundary(h));
            if let Some(extend) = moved {
                prop_assert!(model_edges(&model, h).contains(&h), "head {} inside a cluster after {:?}", h, op);
                if !extend {
                    prop_assert_eq!(a, h);
                }
            }
            let want = comp.clone().map(|c| model_to_utf16(&model, c.start)..model_to_utf16(&model, c.end));
            prop_assert_eq!(e.composition_utf16(), want);
            let (r16, _) = e.selection_utf16();
            prop_assert_eq!(r16, model_to_utf16(&model, a.min(h))..model_to_utf16(&model, a.max(h)));
            let _ = e.bounds_utf16(0..usize::MAX);
            let _ = e.offset_utf16_at(pt(13.0, 17.0));
            prop_assert_eq!(e.word_count(), model.split_whitespace().count());
        }
    }

    #[test]
    fn undo_and_redo_restore_text_and_selection(
        init in text_strategy(),
        edits in prop::collection::vec(edit_strategy(), 0..30),
    ) {
        let mut e = Editor::new(TestShaper::new(), &init, 10.0);
        e.set_viewport(30.0, 50.0);
        let mut h: History<Editor<TestShaper>> = History::new();
        // Selection before the first recorded step.
        let mut first = None;
        for (edit, key, motion) in edits {
            if let Some((m, extend)) = motion {
                e.move_cursor(m, extend);
                h.end_merge();
            }
            let before = (e.text(), e.selection());
            match h.transact_merging(&mut e, "edit", key, |tx| tx.apply(&edit)) {
                Ok(()) => {
                    first.get_or_insert(before.1);
                }
                Err(NoChange) => prop_assert_eq!(e.text(), before.0),
            }
        }
        let end = e.text();
        while h.undo(&mut e).unwrap() {}
        prop_assert_eq!(e.text(), norm(&init));
        if let Some(sel) = first {
            prop_assert_eq!(e.selection(), sel);
        }
        while h.redo(&mut e).unwrap() {}
        prop_assert_eq!(e.text(), end);
    }
}

fn edit_strategy() -> impl Strategy<Value = (Edit, u64, Option<(Motion, bool)>)> {
    let edit = prop_oneof![
        3 => text_strategy().prop_map(Edit::Insert),
        2 => Just(Edit::Backspace),
        1 => Just(Edit::DeleteForward),
        1 => (range_strategy(), text_strategy())
            .prop_map(|(range, text)| Edit::ReplaceUtf16 { range, text }),
    ];
    let motion = prop::option::of((
        prop::sample::select(vec![
            Motion::Left,
            Motion::Right,
            Motion::DocStart,
            Motion::Up,
        ]),
        any::<bool>(),
    ));
    (edit, 0..3u64, motion)
}

#[test]
fn page_insets_scroll_with_the_text() {
    let text: Vec<String> = (0..100).map(|i| format!("line {i}")).collect();
    let mut e = editor(&text.join("\n"), 1000.0, 120.0);
    e.set_insets(30.0, 20.0, 0.0);
    // Lines are 12 px apart with the baseline 9 px down.
    assert_eq!(lines(&mut e)[0], (39.0, "line 0".into()));
    assert_eq!(e.scroll_offset(), 0.0);
    assert_eq!(e.content_height(), 30.0 + 1200.0 + 20.0);
    // Clicks above the first line land at the start.
    e.click(pt(20.0, 5.0), false);
    assert_eq!(e.selection(), (0, 0));
    assert_eq!(cursor_rect(&mut e), Some((0.0, 30.0)));

    e.scroll_by(100_000.0);
    assert_eq!(e.scroll_offset(), 1250.0 - 120.0);
    assert_eq!(lines(&mut e).last(), Some(&(97.0, "line 99".into())));
    e.scroll_by(-5.0);
    assert_eq!(lines(&mut e).last(), Some(&(102.0, "line 99".into())));
    e.scroll_by(-100_000.0);
    assert_eq!(e.scroll_offset(), 0.0);
    assert_eq!(lines(&mut e)[0], (39.0, "line 0".into()));

    // The cursor is kept in view without showing the bottom space, and the
    // first line comes back with the space above it.
    e.move_cursor(Motion::DocEnd, false);
    assert_eq!(cursor_rect(&mut e), Some((35.0, 108.0)));
    e.move_cursor(Motion::DocStart, false);
    assert_eq!(cursor_rect(&mut e), Some((0.0, 30.0)));
    for _ in 0..20 {
        e.scroll_by(7.0);
    }
    assert_eq!(e.scroll_offset(), 140.0);
    for _ in 0..30 {
        e.scroll_by(-7.0);
    }
    assert_eq!(e.scroll_offset(), 0.0);
}

#[test]
fn a_short_text_fills_the_minimum_height() {
    let mut e = editor("one line", 1000.0, 120.0);
    e.set_insets(30.0, 20.0, 500.0);
    assert_eq!(e.content_height(), 500.0);
    e.scroll_by(1000.0);
    assert_eq!(e.scroll_offset(), 380.0);
    assert!(lines(&mut e).is_empty());
    // Typing on the first line brings back the top of the page.
    e.insert("x");
    assert_eq!(e.scroll_offset(), 0.0);
    assert_eq!(cursor_rect(&mut e), Some((5.0, 30.0)));
    // Taller than the viewport but not the minimum: still scrolls to it.
    let mut e = editor("a", 1000.0, 600.0);
    e.set_insets(30.0, 20.0, 500.0);
    e.scroll_by(50.0);
    assert_eq!(e.scroll_offset(), 0.0);
}

#[test]
fn hidden_cursor_is_not_painted() {
    let mut e = editor("abc", 1000.0, 120.0);
    assert!(cursor_rect(&mut e).is_some());
    e.set_cursor_visible(false);
    assert_eq!(cursor_rect(&mut e), None);
}

#[test]
fn words_are_runs_between_white_space() {
    let mut e = editor(
        "Hello, world!\nनमस्ते  संसार।\n\n e-mail don't\tstop ",
        1000.0,
        120.0,
    );
    assert_eq!(e.word_count(), 2 + 2 + 3);
    e.move_cursor(Motion::DocEnd, false);
    e.insert("more");
    assert_eq!(e.word_count(), 8);
    // Splitting a word and joining paragraphs.
    e.move_cursor(Motion::DocStart, false);
    e.move_cursor(Motion::Right, false);
    e.insert(" ");
    assert_eq!(e.word_count(), 9);
    e.move_cursor(Motion::LineEnd, false);
    e.delete_forward();
    assert_eq!(e.text_in(0..17), "H ello, world!न");
    assert_eq!(e.word_count(), 8);
    e.select_all();
    e.insert("क्षत्रिय");
    assert_eq!(e.word_count(), 1);
    for _ in 0..7 {
        e.backspace();
        assert_eq!(e.word_count(), 1);
    }
    e.backspace();
    assert_eq!(e.text(), "");
    assert_eq!(e.word_count(), 0);
}

#[test]
fn typing_merges_into_one_undo_step() {
    let mut e = editor("abc\ndef", 1000.0, 120.0);
    let mut h: History<Editor<TestShaper>> = History::new();
    let typing = |h: &mut History<_>, e: &mut Editor<TestShaper>, t: &str| {
        h.transact_merging(e, "Typing", 1, |tx| {
            tx.apply(&Edit::ReplaceUtf16 {
                range: None,
                text: t.into(),
            })
        })
    };
    e.move_cursor(Motion::LineEnd, false);
    for t in ["x", "क", "ि", "y"] {
        typing(&mut h, &mut e, t).unwrap();
    }
    assert_eq!(e.text(), "abcxकिy\ndef");
    assert!(h.undo(&mut e).unwrap());
    assert_eq!((e.text().as_str(), e.selection()), ("abc\ndef", (3, 3)));
    assert!(!h.can_undo());
    assert!(h.redo(&mut e).unwrap());
    assert_eq!(e.text(), "abcxकिy\ndef");
    assert_eq!(e.selection(), (11, 11));

    // Replacing a selection restores it on undo.
    e.select_all();
    h.end_merge();
    let r = h.transact(&mut e, "Paste", |tx| tx.apply(&Edit::Insert("z".into())));
    r.unwrap();
    assert_eq!(e.text(), "z");
    h.undo(&mut e).unwrap();
    assert_eq!(e.text(), "abcxकिy\ndef");
    assert_eq!(e.selection(), (0, 15));

    // Nothing to delete leaves no step.
    e.move_cursor(Motion::DocStart, false);
    let r = h.transact(&mut e, "Backspace", |tx| tx.apply(&Edit::Backspace));
    assert_eq!(r, Err(NoChange));
    assert_eq!(h.undo_label(), Some("Typing"));
    assert_eq!(h.redo_label(), Some("Paste"));
}
