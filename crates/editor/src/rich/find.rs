//! Find and replace in the story being edited.
//!
//! A match is always whole letters: "क" is not found inside "कि", because
//! replacing it would tear the letter apart. The matches of a paragraph are
//! kept until it changes, so a key press searches one paragraph again.

use std::collections::HashMap;
use std::ops::Range;

use ed_model::doc::script;
use ed_model::doc::{BlockId, OBJECT, Pos, RichText, clean_text};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::core::Core;
use super::edit::Plan;
use super::runs::is_devanagari;
use super::{DocEditor, Selection};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindOptions {
    pub match_case: bool,
    pub whole_word: bool,
}

/// What the find bar shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindState {
    pub count: usize,
    /// Number of the selected match, from 1.
    pub current: Option<usize>,
}

pub(crate) struct Find {
    text: String,
    needle: Vec<char>,
    options: FindOptions,
    /// Only paragraphs with matches.
    pub hits: HashMap<BlockId, Vec<Range<usize>>>,
    count: usize,
    /// Paragraphs to search again.
    pub stale: Vec<BlockId>,
}

/// Text as it is compared: one entry per compared character with the bytes
/// it came from.
#[derive(Default)]
struct Folded {
    chars: Vec<char>,
    from: Vec<Range<usize>>,
}

/// The letter of a Devanagari letter with a built-in nukta.
fn nukta_base(c: char) -> Option<char> {
    Some(match c {
        '\u{0929}' => '\u{0928}',
        '\u{0931}' => '\u{0930}',
        '\u{0934}' => '\u{0933}',
        '\u{0958}' => '\u{0915}',
        '\u{0959}' => '\u{0916}',
        '\u{095A}' => '\u{0917}',
        '\u{095B}' => '\u{091C}',
        '\u{095C}' => '\u{0921}',
        '\u{095D}' => '\u{0922}',
        '\u{095E}' => '\u{092B}',
        '\u{095F}' => '\u{092F}',
        _ => return None,
    })
}

impl Folded {
    /// `markers`: the objects in `text` are places of comments and the like.
    fn set(&mut self, text: &str, match_case: bool, markers: bool) {
        self.chars.clear();
        self.from.clear();
        for (i, c) in text.char_indices() {
            let from = i..i + c.len_utf8();
            let mut push = |c: char| {
                self.chars.push(c);
                self.from.push(from.clone());
            };
            match c {
                c if c.is_ascii() => push(if match_case {
                    c
                } else {
                    c.to_ascii_lowercase()
                }),
                // Joiners change the look of a letter, not the word.
                '\u{200C}' | '\u{200D}' => {}
                OBJECT if markers => {}
                '\u{A0}' => push(' '),
                '\u{2018}' | '\u{2019}' => push('\''),
                '\u{201C}' | '\u{201D}' => push('"'),
                c => match nukta_base(c) {
                    Some(base) => {
                        push(base);
                        push('\u{093C}');
                    }
                    None if match_case || is_devanagari(c) => push(c),
                    None => c.to_lowercase().for_each(push),
                },
            }
        }
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || is_devanagari(c) && !matches!(c, '\u{0964}' | '\u{0965}')
}

/// The matches of `needle` in `text`, left to right, not overlapping.
fn search<S: Shaper>(
    shaper: &S,
    text: &str,
    needle: &[char],
    options: FindOptions,
    markers: bool,
    folded: &mut Folded,
) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let Some((&first, rest)) = needle.split_first() else {
        return out;
    };
    folded.set(text, options.match_case, markers);
    let (chars, from) = (&folded.chars, &folded.from);
    let mut letters: Option<Vec<usize>> = None;
    let mut whole = |at: usize| {
        let ascii = |c: Option<char>| c.is_none_or(|c| c.is_ascii());
        let (before, after) = (text[..at].chars().next_back(), text[at..].chars().next());
        ascii(before) && ascii(after)
            || letters
                .get_or_insert_with(|| shaper.graphemes(text))
                .binary_search(&at)
                .is_ok()
    };
    let mut i = 0;
    while i + needle.len() <= chars.len() {
        if chars[i] != first || chars[i + 1..i + needle.len()] != *rest {
            i += 1;
            continue;
        }
        let end = i + needle.len();
        let range = from[i].start..from[end - 1].end;
        let split =
            i > 0 && from[i - 1] == from[i] || from.get(end).is_some_and(|f| *f == from[end - 1]);
        let word = |c: Option<char>| c.is_some_and(is_word_char);
        let inside = options.whole_word
            && (word(text[..range.start].chars().next_back())
                || word(text[range.end..].chars().next()));
        if split || inside || !whole(range.start) || !whole(range.end) {
            i += 1;
            continue;
        }
        out.push(range);
        i = end;
    }
    out
}

impl<S: Shaper> Core<S> {
    fn only_markers(&self, id: BlockId) -> bool {
        let p = self.doc.paragraph(id);
        p.is_some_and(|p| p.text.objects.iter().all(|o| o.is_marker()))
    }

    fn search_paras(&mut self, ids: impl IntoIterator<Item = BlockId>) {
        let Some(mut find) = self.find.take() else {
            return;
        };
        let mut folded = Folded::default();
        for id in ids {
            let found = match self.owner.contains_key(&id) {
                true => search(
                    &self.shaper,
                    self.para_text(id),
                    &find.needle,
                    find.options,
                    self.only_markers(id),
                    &mut folded,
                ),
                false => Vec::new(),
            };
            find.count += found.len();
            let old = match found.is_empty() {
                true => find.hits.remove(&id),
                false => find.hits.insert(id, found),
            };
            find.count -= old.map_or(0, |o| o.len());
        }
        self.find = Some(find);
    }

    /// Searches everything again, as when another story is shown.
    pub(crate) fn search_all(&mut self) {
        let Some(find) = &mut self.find else {
            return;
        };
        find.hits.clear();
        find.stale.clear();
        find.count = 0;
        let ids: Vec<BlockId> = self
            .items
            .iter()
            .flat_map(|it| self.item_paras(it.id))
            .filter(|b| self.doc.paragraph(*b).is_some())
            .collect();
        self.search_paras(ids);
    }

    /// Searches the paragraphs that changed.
    pub(crate) fn search_stale(&mut self) {
        let Some(find) = &mut self.find else {
            return;
        };
        let mut stale = std::mem::take(&mut find.stale);
        stale.sort_unstable_by_key(|b| b.0);
        stale.dedup();
        self.search_paras(stale);
    }

    fn hits(&self, id: BlockId) -> &[Range<usize>] {
        self.find
            .as_ref()
            .and_then(|f| f.hits.get(&id))
            .map_or(&[], Vec::as_slice)
    }

    /// The nearest match that starts at `p` or later, or that ends at `p`
    /// or earlier.
    fn hit_from(&self, p: Pos, forward: bool) -> Option<(BlockId, Range<usize>)> {
        let i = self.item_of(p.block)?;
        let own = |id: BlockId, seen: &mut bool| -> Option<Range<usize>> {
            // Paragraphs before `p`'s in a table do not count.
            if !*seen && id != p.block {
                return None;
            }
            let hits = self.hits(id);
            let limit = !*seen;
            *seen = true;
            if forward {
                hits.iter().find(|h| !limit || h.start >= p.offset)
            } else {
                hits.iter().rfind(|h| !limit || h.end <= p.offset)
            }
            .cloned()
        };
        let mut seen = false;
        let mut look = |k: usize| {
            let mut paras = self.item_paras(self.items[k].id);
            if !forward {
                paras.reverse();
            }
            paras
                .into_iter()
                .find_map(|id| own(id, &mut seen).map(|h| (id, h)))
        };
        if forward {
            (i..self.items.len()).find_map(&mut look)
        } else {
            (0..=i).rev().find_map(&mut look)
        }
    }

    /// Number of the selected match, from 1, if the selection is one.
    fn selected_hit(&self) -> Option<usize> {
        let (a, b) = self.ordered();
        let own = self.hits(a.block);
        let k = own
            .iter()
            .position(|h| a.block == b.block && *h == (a.offset..b.offset))?;
        let at = self.key(a);
        let find = self.find.as_ref()?;
        let before = find
            .hits
            .iter()
            .filter(|(id, _)| **id != a.block && self.key(Pos::new(**id, 0)) < at)
            .map(|(_, h)| h.len())
            .sum::<usize>();
        Some(before + k + 1)
    }
}

impl<S: Shaper> DocEditor<S> {
    /// Marks every match of `text`; empty text ends the search.
    pub fn set_find(&mut self, text: &str, options: FindOptions) {
        if let Some(f) = &self.core.find
            && f.text == text
            && f.options == options
        {
            return;
        }
        let mut folded = Folded::default();
        folded.set(text, options.match_case, false);
        self.find_number = None;
        self.core.sync();
        self.core.find = (!folded.chars.is_empty()).then(|| Find {
            text: text.to_string(),
            needle: folded.chars,
            options,
            hits: HashMap::new(),
            count: 0,
            stale: Vec::new(),
        });
        self.core.search_all();
    }

    pub fn find_state(&mut self) -> FindState {
        let count = self.core.find.as_ref().map_or(0, |f| f.count);
        let key = (self.changes, self.core.sel);
        let current = match self.find_number {
            Some((k, n)) if k == key => n,
            _ => self.core.selected_hit(),
        };
        self.find_number = Some((key, current));
        FindState { count, current }
    }

    /// Selects the next or previous match, going on from the other end of
    /// the text after the last one. Returns false when there is none.
    pub fn find_next(&mut self, forward: bool) -> bool {
        let FindState { count, current } = self.find_state();
        let (a, b) = self.core.ordered();
        let from = if forward { b } else { a };
        let found = self.find_from(from, forward);
        // Counting goes over every match; one step on is known.
        if let Some(n) = current {
            let next = match forward {
                true => n % count.max(1) + 1,
                false => (n + count.max(1) - 2) % count.max(1) + 1,
            };
            self.find_number = Some(((self.changes, self.core.sel), Some(next)));
        }
        found
    }

    fn find_from(&mut self, from: Pos, forward: bool) -> bool {
        let (first, last) = (self.core.first_para(), self.core.last_para());
        let edge = match forward {
            true => first.map(|b| Pos::new(b, 0)),
            false => last.map(|b| Pos::new(b, self.core.para_text(b).len())),
        };
        let found = self
            .core
            .hit_from(from, forward)
            .or_else(|| self.core.hit_from(edge?, forward));
        let Some((block, hit)) = found else {
            return false;
        };
        self.select_range(Pos::new(block, hit.start), Pos::new(block, hit.end));
        true
    }

    /// Selects the match at the caret or after it, as while typing in the
    /// find box.
    pub fn find_here(&mut self) -> bool {
        let (a, _) = self.core.ordered();
        self.find_from(a, true)
    }

    /// Replaces the selected match and selects the next. When no match is
    /// selected it only selects one.
    pub fn replace_one(&mut self, with: &str) -> bool {
        if self.core.selected_hit().is_none() {
            return self.find_here();
        }
        let (a, b) = self.core.ordered();
        self.history.end_merge();
        let ops = self.replace_ops(a.block, std::slice::from_ref(&(a.offset..b.offset)), with);
        let after = Pos::new(a.block, a.offset + clean_line(with).len());
        if self.run("Replace", None, Plan::at(ops, after)).is_err() {
            return false;
        }
        self.find_next(true);
        true
    }

    /// Replaces every match as one undo step. Returns how many there were.
    pub fn replace_all(&mut self, with: &str) -> usize {
        self.core.sync();
        let Some(find) = &self.core.find else {
            return 0;
        };
        let count = find.count;
        let hits: Vec<(BlockId, Vec<Range<usize>>)> =
            find.hits.iter().map(|(b, h)| (*b, h.clone())).collect();
        let ops: Vec<DocOp> = hits
            .into_iter()
            .flat_map(|(block, hits)| self.replace_ops(block, &hits, with))
            .collect();
        if ops.is_empty() {
            return 0;
        }
        let head = self.core.ordered().0;
        let after = Selection { anchor: head, head };
        self.history.end_merge();
        match self.run("Replace all", None, Plan::new(ops, after)) {
            Ok(()) => count,
            Err(_) => 0,
        }
    }

    /// Operations replacing these matches, the last first. The new text
    /// takes the format of the first letter it replaces.
    fn replace_ops(&self, block: BlockId, hits: &[Range<usize>], with: &str) -> Vec<DocOp> {
        let with = clean_line(with);
        let Some(p) = self.core.doc.paragraph(block) else {
            return Vec::new();
        };
        let mut ops = Vec::new();
        for h in hits.iter().rev() {
            let format = p.text.format_at(h.start).cloned().unwrap_or_default();
            let (a, b) = (Pos::new(block, h.start), Pos::new(block, h.end));
            let goes_on = script::goes_on(&p.text, h.start);
            let with = script::plain(&with, &format.untracked(), goes_on.or(Some(false)));
            ops.extend(self.replace_text_ops(a, b, with));
        }
        ops
    }

    /// Operations replacing text in one paragraph.
    pub(crate) fn replace_text_ops(&self, a: Pos, b: Pos, with: RichText) -> Vec<DocOp> {
        if let Some(by) = self.core.revision() {
            let ops = self.core.doc.tracked_replace(a, b, with, &by);
            return ops.unwrap_or_default();
        }
        let mut ops = self.core.delete_text(a.block, a.offset..b.offset);
        if !with.is_empty() {
            ops.push(DocOp::InsertText { at: a, text: with });
        }
        ops
    }
}

fn clean_line(text: &str) -> String {
    clean_text(text).replace('\n', " ")
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use ed_model::doc::{Block, CharProp, Container, Doc, ParaFormat, Paragraph};
    use ed_render::Item;
    use ed_text::TextShaper;

    use super::*;

    fn editor(paras: &[&str]) -> DocEditor<TextShaper> {
        let mut doc = Doc::new();
        for t in paras {
            let p = Paragraph::new(t, ParaFormat::default());
            doc.append(Container::Body, Block::Paragraph(p)).unwrap();
        }
        let mut e = DocEditor::new(TextShaper::bundled().unwrap(), doc);
        e.set_viewport(800.0);
        e
    }

    fn found(text: &str, needle: &str, match_case: bool, whole_word: bool) -> Vec<Range<usize>> {
        let mut e = editor(&[text]);
        let options = FindOptions {
            match_case,
            whole_word,
        };
        e.set_find(needle, options);
        let id = e.doc().body()[1];
        e.core.hits(id).to_vec()
    }

    #[test]
    fn case_words_and_equal_spellings() {
        assert_eq!(
            found("Cat cat CATS", "cat", false, false),
            [0..3, 4..7, 8..11]
        );
        assert_eq!(found("Cat cat CATS", "cat", true, false), [4..7]);
        assert_eq!(found("Cat cat CATS", "cat", false, true), [0..3, 4..7]);
        assert_eq!(found("aaaa", "aa", false, false), [0..2, 2..4]);
        assert_eq!(found("don’t", "don't", false, false), [0..7]);
        assert_eq!(
            found("STRASSE École", "é", false, false),
            [8..8 + "É".len()]
        );
        assert_eq!(found("text", "", false, false), []);
        assert_eq!(found("ab", "abc", false, false), []);
        assert_eq!(found("abab", "zab", false, false), []);
    }

    #[test]
    fn devanagari_matches_are_whole_letters() {
        // कि has the letter क and a vowel sign: क alone is not in it.
        assert_eq!(found("कि क", "क", false, false), [7..10]);
        assert_eq!(found("किताब", "कि", false, false), [0..6]);
        // ड़ as one character and as two is the same letter.
        assert_eq!(found("सड\u{093C}क", "\u{095C}", false, false), [3..9]);
        assert_eq!(found("स\u{095C}क", "ड\u{093C}", false, false), [3..6]);
        assert_eq!(found("स\u{095C}क", "ड", false, false), []);
        // Whole words end at a danda, not at a vowel sign.
        assert_eq!(found("घर। घरमा", "घर", false, true), [0..6]);
    }

    #[test]
    fn next_and_previous_go_round_and_tables_count() {
        let mut e = editor(&["one two one", "none", "One"]);
        let ids = e.doc().body().to_vec();
        e.set_find("one", FindOptions::default());
        let at = |e: &DocEditor<TextShaper>| {
            let (a, b) = e.selection_range();
            (
                ids.iter().position(|i| *i == a.block).unwrap(),
                a.offset,
                b.offset,
            )
        };
        assert!(e.find_here());
        let mut seen = vec![at(&e)];
        for _ in 0..4 {
            assert!(e.find_next(true));
            seen.push(at(&e));
        }
        assert_eq!(
            seen,
            [(1, 0, 3), (1, 8, 11), (2, 1, 4), (3, 0, 3), (1, 0, 3)]
        );
        assert_eq!(
            e.find_state(),
            FindState {
                count: 4,
                current: Some(1)
            }
        );
        e.find_next(false);
        assert_eq!(at(&e), (3, 0, 3));
        assert_eq!(e.find_state().current, Some(4));
        e.find_next(false);
        assert_eq!(at(&e), (2, 1, 4));
        e.set_find("nothing like it", FindOptions::default());
        assert!(!e.find_next(true));
        assert_eq!(e.find_state(), FindState::default());
    }

    #[test]
    fn replace_all_is_one_step_and_keeps_the_format() {
        let mut e = editor(&["a cat and a cat", "नेपाल cat", "none"]);
        let ids = e.doc().body().to_vec();
        e.select_range(Pos::new(ids[1], 12), Pos::new(ids[1], 15));
        e.format_chars("Bold", &[CharProp::Bold(Some(true))]);
        let before = e.doc().clone();
        e.set_find("cat", FindOptions::default());
        assert_eq!(e.replace_all("कुकुर"), 3);
        assert_eq!(e.text(), "\na कुकुर and a कुकुर\nनेपाल कुकुर\nnone");
        assert_eq!(e.find_state().count, 0);
        let p = e.doc().paragraph(ids[1]).unwrap();
        // The new words are marked as Nepali, the English around them is not.
        let marks = p.text.spans.iter().map(|s| s.format.complex == Some(true));
        assert_eq!(marks.collect::<Vec<_>>(), [false, true, false, true]);
        let bold = p.text.spans.iter().map(|s| s.format.bold == Some(true));
        assert_eq!(bold.collect::<Vec<_>>(), [false, false, false, true]);
        assert_eq!(p.text.spans[3].len, "कुकुर".len());
        e.undo();
        assert_eq!(*e.doc(), before);
        assert_eq!(e.find_state().count, 3);
        // One at a time, over text that contains what is looked for.
        e.select_range(Pos::new(ids[1], 0), Pos::new(ids[1], 0));
        assert!(e.replace_one("x"));
        assert_eq!(e.text(), "\na cat and a cat\nनेपाल cat\nnone");
        e.replace_one("cats");
        e.replace_one("cats");
        assert_eq!(e.text(), "\na cats and a cats\nनेपाल cat\nnone");
    }

    #[test]
    fn matches_follow_edits_and_are_marked() {
        let mut e = editor(&["one", "two"]);
        e.set_find("o", FindOptions::default());
        assert_eq!(e.find_state().count, 2);
        let id = e.doc().body()[1];
        e.select_range(Pos::new(id, 0), Pos::new(id, 0));
        e.type_text("oo");
        assert_eq!(e.find_state().count, 4);
        e.newline();
        e.type_text("foo");
        assert_eq!(e.find_state().count, 6);
        let marks = |e: &mut DocEditor<TextShaper>| {
            let list = e.display_list();
            let mark = |i: &&Item| matches!(i, Item::Rect { color, .. } if *color == super::super::paint::FOUND);
            list.items.iter().filter(mark).count()
        };
        assert_eq!(marks(&mut e), 6);
        e.undo();
        e.undo();
        e.undo();
        assert_eq!(e.find_state().count, 2);
        e.set_find("", FindOptions::default());
        assert_eq!(marks(&mut e), 0);
    }
}
