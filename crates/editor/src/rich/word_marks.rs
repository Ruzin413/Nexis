//! Waved lines under words: red where the spelling is wrong, blue where the
//! grammar is. The program checks the paragraphs that are in view and hands
//! in what it found; here it is kept, moved along with typing and drawn.

use std::collections::HashMap;
use std::ops::Range;

use ed_model::doc::{BlockId, Pos};
use ed_render::{Color, Item, PathCmd, Point};
use ed_text::Shaper;

use super::DocEditor;
use super::core::Core;

const WRONG: Color = Color(0xE0322FFF);
const GRAMMAR: Color = Color(0x2F6FDEFF);
/// Half a wave of the line under a word is this long and high.
const STEP: f32 = 2.0;

/// A part of a paragraph's text that has a line under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WordMark {
    pub range: Range<usize>,
    /// Blue instead of red.
    pub grammar: bool,
}

/// What was found in a paragraph when its text was `text`.
struct Checked {
    text: String,
    marks: Vec<WordMark>,
    /// By which rules: see [`WordMarks::rules`].
    rules: u32,
}

#[derive(Default)]
pub(crate) struct WordMarks {
    on: bool,
    checked: HashMap<BlockId, Checked>,
    /// Goes up when the rules or the user's words change.
    rules: u32,
    /// The paragraphs drawn last.
    shown: Vec<BlockId>,
    /// The end of the word that is being typed. It has no line yet.
    typing: Option<Pos>,
}

impl WordMarks {
    /// Shows lines when those of the document show.
    pub fn follow(&mut self, other: &WordMarks) {
        (self.on, self.rules) = (other.on, other.rules);
    }
}

/// The marks of `old` that are still right for `new`: those before and after
/// the part that is different.
fn moved(old: &Checked, new: &str) -> Vec<WordMark> {
    if old.text == new {
        return old.marks.clone();
    }
    let same = |a: &mut dyn Iterator<Item = (u8, u8)>| a.take_while(|(a, b)| a == b).count();
    let (a, b) = (old.text.as_bytes(), new.as_bytes());
    let before = same(&mut a.iter().copied().zip(b.iter().copied()));
    let rest = a.len().min(b.len()) - before;
    let ends = a.iter().rev().copied().zip(b.iter().rev().copied());
    let after = same(&mut ends.take(rest));
    let marks = old.marks.iter().filter_map(|m| {
        let r = m.range.clone();
        let range = if r.end < before {
            r
        } else if r.start > a.len() - after {
            r.start + b.len() - a.len()..r.end + b.len() - a.len()
        } else {
            return None;
        };
        Some(WordMark { range, ..m.clone() })
    });
    let whole = |m: &WordMark| new.get(m.range.clone()).is_some();
    marks.filter(whole).collect()
}

impl WordMarks {
    pub(super) fn begin(&mut self) {
        self.shown.clear();
    }

    /// Has a paragraph checked again whose words may have another language
    /// now. Until then the lines stay.
    pub(super) fn recheck(&mut self, id: BlockId) {
        if let Some(checked) = self.checked.get_mut(&id) {
            checked.rules = self.rules.wrapping_sub(1);
        }
    }

    /// The marks to draw in a paragraph that is in view now.
    pub(super) fn of(&mut self, id: BlockId, text: &str, head: Option<Pos>) -> Vec<WordMark> {
        if !self.on {
            return Vec::new();
        }
        self.shown.push(id);
        let Some(checked) = self.checked.get(&id) else {
            return Vec::new();
        };
        let mut marks = moved(checked, text);
        if let Some(at) = self.typing.filter(|t| Some(*t) == head && t.block == id) {
            marks.retain(|m| m.range.end != at.offset);
        }
        marks
    }
}

/// A waved line from `x0` to `x1` whose middle is at `y`.
pub(super) fn wave(x0: f32, x1: f32, y: f32, grammar: bool) -> Item {
    let mut cmds = vec![PathCmd::MoveTo(Point::new(x0, y + STEP / 2.0))];
    // Longer than any paper: the numbers of a file can be anything.
    let steps = (((x1 - x0) / STEP).ceil().max(1.0) as usize).min(5_000);
    for i in 1..=steps {
        let up = if i % 2 == 1 { -STEP } else { STEP } / 2.0;
        let x = (x0 + i as f32 * STEP).min(x1);
        cmds.push(PathCmd::LineTo(Point::new(x, y + up)));
    }
    Item::Path {
        cmds,
        color: if grammar { GRAMMAR } else { WRONG },
        stroke: Some(1.0),
    }
}

impl<S: Shaper> Core<S> {
    fn is_checked(&self, id: BlockId) -> bool {
        let w = &self.word_marks;
        let found = w.checked.get(&id);
        found.is_some_and(|c| c.rules == w.rules && c.text == self.para_text(id))
    }
}

impl<S: Shaper> DocEditor<S> {
    /// Shows or hides the lines under words. What was found is kept.
    pub fn show_word_marks(&mut self, on: bool) {
        self.core.word_marks.on = on;
        self.core.word_marks.shown.clear();
    }

    pub fn word_marks_shown(&self) -> bool {
        self.core.word_marks.on
    }

    /// The paragraphs in view whose text was not checked since it changed.
    /// Ask after a frame was drawn, best when typing has paused.
    pub fn paragraphs_to_check(&self) -> Vec<BlockId> {
        let face = self.face();
        let shown = face.word_marks.shown.iter().copied();
        shown.filter(|b| !face.is_checked(*b)).collect()
    }

    /// Hands in what is wrong in a paragraph whose text was `text` when it
    /// was checked. False if it is another one by now: then check it again.
    pub fn set_word_marks(&mut self, block: BlockId, text: &str, marks: Vec<WordMark>) -> bool {
        let shown = self.has_proposals() && self.seen(|e| e.note_marks(block, text, marks.clone()));
        self.note_marks(block, text, marks) || shown
    }

    fn note_marks(&mut self, block: BlockId, text: &str, marks: Vec<WordMark>) -> bool {
        if self.core.doc.paragraph(block).is_none() || self.core.para_text(block) != text {
            return false;
        }
        let whole = |m: &WordMark| text.get(m.range.clone()).is_some_and(|t| !t.is_empty());
        let marks: Vec<WordMark> = marks.into_iter().filter(whole).collect();
        let head = self.core.sel.head;
        let w = &mut self.core.word_marks;
        let edited = w.checked.get(&block).is_some_and(|c| c.text != text);
        let ends = |m: &WordMark| m.range.end == head.offset;
        if head.block == block && edited {
            w.typing = marks.iter().any(ends).then_some(head);
        }
        let checked = Checked {
            text: text.to_string(),
            marks,
            rules: w.rules,
        };
        w.checked.insert(block, checked);
        true
    }

    /// What is wrong at a place, as for a menu on the word there.
    pub fn word_mark_at(&self, at: Pos) -> Option<WordMark> {
        let checked = self.core.word_marks.checked.get(&at.block)?;
        let marks = moved(checked, self.core.para_text(at.block));
        let has = |m: &WordMark| m.range.start <= at.offset && at.offset <= m.range.end;
        marks.into_iter().find(has)
    }

    /// Has everything checked again, as after a word was added to the
    /// dictionary. Until then the lines stay as they are.
    pub fn check_words_again(&mut self) {
        let w = &mut self.core.word_marks;
        w.rules = w.rules.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use ed_text::FakeShaper;

    use super::*;

    type Ed = DocEditor<FakeShaper>;

    fn with(text: &str) -> Ed {
        let mut e = DocEditor::new(FakeShaper, ed_docx::blank());
        e.set_viewport(600.0);
        e.insert_text(text, "");
        e.show_word_marks(true);
        e.display_list();
        e
    }

    /// Calls every word with a "z" wrong.
    fn check(e: &mut Ed) -> usize {
        let all = e.paragraphs_to_check();
        for b in &all {
            let text = e.doc().paragraph(*b).unwrap().text.text.clone();
            let marks = text.split(' ').scan(0, |at, w| {
                let start = *at;
                *at += w.len() + 1;
                Some((start..start + w.len(), w.contains('z')))
            });
            let marks = marks.filter(|w| w.1).map(|w| WordMark {
                range: w.0,
                grammar: false,
            });
            assert!(e.set_word_marks(*b, &text, marks.collect()));
        }
        all.len()
    }

    /// From where to where the lines go.
    fn waves(e: &mut Ed) -> Vec<(f32, f32)> {
        let items = e.display_list().items.into_iter();
        let ends = |i: Item| match i {
            Item::Path { cmds, color, .. } if color == WRONG => {
                let x = |c: Option<&PathCmd>| match c {
                    Some(PathCmd::MoveTo(p) | PathCmd::LineTo(p)) => p.x,
                    _ => panic!("only straight pieces"),
                };
                Some((x(cmds.first()), x(cmds.last())))
            }
            _ => None,
        };
        items.filter_map(ends).collect()
    }

    /// The width of a letter.
    fn letter(e: &mut Ed) -> f32 {
        let b = e.doc().body()[0];
        let mut x = |i| {
            e.select_range(Pos::new(b, i), Pos::new(b, i));
            e.caret_box().x
        };
        x(1) - x(0)
    }

    #[test]
    fn a_wrong_word_is_underlined_from_end_to_end() {
        let mut e = with("good bazd good");
        let (l, left) = (letter(&mut e), 96.0);
        assert_eq!(check(&mut e), 1);
        let found = waves(&mut e);
        assert_eq!(found.len(), 1);
        assert!((found[0].0 - (left + 5.0 * l)).abs() < 0.1, "{found:?}");
        assert!((found[0].1 - (left + 9.0 * l)).abs() < 0.1, "{found:?}");
        // Nothing is asked for twice, and nothing of it is printed.
        assert!(e.paragraphs_to_check().is_empty());
        let page = e.page_list()[0];
        let printed = e.print_page(&page).items;
        assert!(!printed.iter().any(|i| matches!(i, Item::Path { .. })));
        e.show_word_marks(false);
        assert!(waves(&mut e).is_empty());
    }

    #[test]
    fn lines_move_with_the_words_and_go_from_the_changed_one() {
        let mut e = with("zone good नेपालीz good zoo");
        check(&mut e);
        let was = waves(&mut e);
        assert_eq!(was.len(), 3);
        let b = e.doc().body()[0];
        let l = letter(&mut e);
        let at = "zone good".len();
        e.select_range(Pos::new(b, at), Pos::new(b, at));
        e.type_text("ness");
        let now = waves(&mut e);
        assert_eq!(now[0], was[0]);
        for i in [1, 2] {
            assert!((now[i].0 - was[i].0 - 4.0 * l).abs() < 0.1, "{now:?}");
        }
        assert_eq!(e.paragraphs_to_check(), [b]);
        // The word that changes loses its line until it was checked.
        e.select_range(Pos::new(b, 2), Pos::new(b, 2));
        e.type_text("o");
        assert_eq!(waves(&mut e).len(), 2);
        check(&mut e);
        assert_eq!(waves(&mut e).len(), 3);
        let mark = e.word_mark_at(Pos::new(b, 1)).unwrap();
        assert_eq!(mark.range, 0..5);
        assert_eq!(e.word_mark_at(Pos::new(b, 7)), None);
    }

    #[test]
    fn a_word_gets_its_line_when_the_caret_leaves_it() {
        let mut e = with("good ");
        check(&mut e);
        e.type_text("ze");
        e.display_list();
        assert_eq!(check(&mut e), 1);
        assert!(waves(&mut e).is_empty());
        e.type_text(" ");
        e.display_list();
        check(&mut e);
        assert_eq!(waves(&mut e).len(), 1);
    }

    #[test]
    fn another_language_is_checked_again() {
        let mut e = with("good bazd good");
        check(&mut e);
        assert!(e.paragraphs_to_check().is_empty());
        e.select_all();
        for step in 0..3 {
            match step {
                0 => e.set_language("en-GB"),
                1 => assert!(e.undo()),
                _ => assert!(e.redo()),
            }
            assert_eq!(waves(&mut e).len(), 1);
            assert_eq!(check(&mut e), 1, "{step}");
            e.display_list();
            assert!(e.paragraphs_to_check().is_empty());
        }
    }

    #[test]
    fn only_what_is_in_view_is_asked_for() {
        let mut e = with(&"zoo good\n".repeat(5_000));
        let b = e.doc().body()[2_500];
        e.select_range(Pos::new(b, 0), Pos::new(b, 0));
        e.core.reveal();
        e.display_list();
        let asked = check(&mut e);
        assert!((5..60).contains(&asked), "{asked}");
        // An answer for a text that is gone is refused.
        assert!(!e.set_word_marks(b, "zoo", Vec::new()));
        // Another dictionary: the same ones again, and the lines stay.
        let lines = waves(&mut e).len();
        // The space below a paragraph can be in view without its text.
        assert!((asked - 2..=asked).contains(&lines), "{lines} {asked}");
        e.check_words_again();
        assert_eq!(waves(&mut e).len(), lines);
        assert_eq!(e.paragraphs_to_check().len(), asked);
    }
}
