//! Spelling and grammar on the slides: the check in the background, the
//! corrections while typing, and the lines under what is wrong.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use ed_editor::rich::ProofText;
use ed_model::doc::BlockId;
use ed_model::slides::{SlideId, TextLoc, TextPos};
use ed_render::{Item, Point};
use ed_slides::spelling::{NOTES, ProofMark};
use ed_spell::{Checker, ProblemKind, RunLanguage};
use ed_ui::dialog::{Dialog, Input, Row};
use ed_ui::theme;
use gpui::{Context, KeyBinding, Window, actions};

use super::{Geometry, PAGE, SlidesView};
use crate::view::spell::{Found, Once, check};
use crate::view::spell_dialogs::languages;
use crate::view::spell_words::Speller;

actions!(slides_spelling, [CheckSpelling, OpenMenu]);

pub fn key_bindings() -> Vec<KeyBinding> {
    let c = Some(PAGE);
    vec![
        KeyBinding::new("f7", CheckSpelling, c),
        KeyBinding::new("shift-f10", OpenMenu, c),
    ]
}

/// So long after a frame the text in view is checked: letters that follow
/// each other quickly are checked together.
const PAUSE: Duration = Duration::from_millis(150);
/// So many different paragraphs are remembered.
const MOST: usize = 50_000;

/// A paragraph for the checker: the same words are right or wrong wherever
/// they are.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct Words {
    text: String,
    languages: Vec<(Range<usize>, String)>,
}

impl Words {
    fn of(p: ProofText) -> Self {
        Words {
            text: p.text,
            languages: p.languages,
        }
    }

    fn proof(&self) -> ProofText {
        let mut p = ProofText::default();
        p.push_as(&self.text, 0, &Default::default());
        p.languages = self.languages.clone();
        p
    }
}

/// Where a paragraph is.
pub(super) type Place = (TextLoc, usize);

#[derive(Default)]
pub(super) struct Spelling {
    /// The version of the app's checker that `checker` was made of.
    version: u64,
    checker: Option<Checker>,
    /// Ignored in all of this presentation.
    ignored: Vec<String>,
    /// Ignored in one paragraph only.
    once: HashSet<(Place, String)>,
    lines: bool,
    /// Goes up when other words than before are wrong.
    pub(super) round: u64,
    busy: bool,
    known: HashMap<Words, Rc<Vec<Found>>>,
    /// What the lines on the slide are under, until its text is read again.
    drawn: HashMap<Place, (String, Vec<ProofMark>)>,
    drawn_on: Option<SlideId>,
    /// Where something is being typed: a word is not wrong before its end.
    typing: Option<TextPos>,
    /// The last correction while typing: the count of changes after it, and
    /// what was typed.
    corrected: Option<(u64, String)>,
    pub(super) menu: Option<super::spelling_menu::Menu>,
    pub(super) pane: Option<gpui::WeakEntity<super::spelling_pane::SpellPane>>,
}

impl Spelling {
    pub(super) fn pane(&self) -> Option<gpui::Entity<super::spelling_pane::SpellPane>> {
        self.pane.as_ref()?.upgrade()
    }
}

/// Where a part of `old` is in `new`, if it was not touched.
fn moved(old: &str, new: &str, r: &Range<usize>) -> Option<Range<usize>> {
    let same = |(a, b): &(char, char)| a == b;
    let head = old.chars().zip(new.chars()).take_while(same);
    let head: usize = head.map(|c| c.0.len_utf8()).sum();
    if r.end <= head {
        return Some(r.clone());
    }
    let (a, b) = (&old[head..], &new[head..]);
    let foot = a.chars().rev().zip(b.chars().rev()).take_while(same);
    let foot: usize = foot.map(|c| c.0.len_utf8()).sum();
    let back = old.len().checked_sub(r.start).filter(|n| *n <= foot)?;
    let start = new.len() - back;
    Some(start..start + r.len())
}

impl SlidesView {
    /// Takes over what was changed in the rules or the dictionary.
    pub(super) fn follow_speller(&mut self, cx: &mut Context<Self>) {
        let Some(s) = cx.try_global::<Speller>() else {
            return;
        };
        if s.version() == self.spelling.version {
            return;
        }
        let mut checker = s.checker().clone();
        checker.add_words(&self.spelling.ignored);
        self.spelling.version = s.version();
        self.spelling.lines = s.chosen().lines;
        self.spelling.checker = Some(checker);
        self.check_again(cx);
    }

    /// For another presentation.
    pub(super) fn forget_ignored(&mut self) {
        let old = std::mem::take(&mut self.spelling);
        self.spelling = Spelling {
            round: old.round + 1,
            busy: old.busy,
            pane: old.pane,
            ..Spelling::default()
        };
    }

    fn check_again(&mut self, cx: &mut Context<Self>) {
        self.spelling.round += 1;
        self.spelling.known.clear();
        cx.notify();
    }

    /// The rules as they are now, for a check in the background.
    pub(super) fn checker(&self) -> Option<Checker> {
        self.spelling.checker.clone()
    }

    pub(super) fn words(&self, (loc, para): Place) -> Option<Words> {
        self.editor.proof_text(loc, para).map(Words::of)
    }

    pub(super) fn is_known(&self, words: &Words) -> bool {
        self.spelling.known.contains_key(words)
    }

    pub(super) fn learn(&mut self, found: Vec<(Words, Vec<Found>)>) {
        if self.spelling.known.len() + found.len() > MOST {
            self.spelling.known.clear();
        }
        let found = found.into_iter().map(|(w, f)| (w, Rc::new(f)));
        self.spelling.known.extend(found);
    }

    /// What is wrong in one paragraph now.
    pub(super) fn problems_in(&mut self, place: Place) -> Vec<Found> {
        let (Some(words), Some(checker)) = (self.words(place), &self.spelling.checker) else {
            return Vec::new();
        };
        let known = self.spelling.known.entry(words);
        let found = known.or_insert_with_key(|w| Rc::new(look(checker, w)));
        let once = &self.spelling.once;
        let counts = |f: &&Found| once.is_empty() || !once.contains(&(place, f.word.clone()));
        found.iter().filter(counts).cloned().collect()
    }

    /// What the spelling suggests for something found.
    pub(super) fn suggestions(&self, f: &Found) -> Vec<String> {
        if !f.problem.suggestions.is_empty() || !f.is_word() {
            return f.problem.suggestions.clone();
        }
        let checker = self.spelling.checker.as_ref();
        checker.map_or_else(Vec::new, |c| c.suggest(&f.word, f.problem.language))
    }

    pub(super) fn ignore_once(&mut self, place: Place, f: &Found, cx: &mut Context<Self>) {
        self.spelling.once.insert((place, f.word.clone()));
        self.spelling.round += 1;
        cx.notify();
    }

    pub(super) fn ignore_all(&mut self, word: &str, cx: &mut Context<Self>) {
        self.spelling.ignored.push(word.to_string());
        if let Some(checker) = &mut self.spelling.checker {
            checker.add_words([word]);
        }
        self.check_again(cx);
    }

    pub(super) fn add_to_dictionary(&mut self, word: &str, cx: &mut Context<Self>) {
        let word = word.to_string();
        Speller::change(cx, |p| {
            p.words.insert(word);
        });
        self.follow_speller(cx);
    }

    /// No longer looks for problems like this one.
    pub(super) fn stop_checking(&mut self, kind: ProblemKind, cx: &mut Context<Self>) {
        Speller::change(cx, |p| p.off.push(kind));
        self.follow_speller(cx);
    }

    pub(super) fn correct_word(
        &mut self,
        (loc, para): Place,
        f: &Found,
        with: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let place = ed_slides::find::Found {
            loc,
            para,
            range: f.range.clone(),
        };
        let r = self.editor.correct(&place, with);
        self.report(r, window, cx);
        if loc.shape == NOTES {
            self.sync_notes(cx);
            let end = f.range.start + with.len();
            self.select_in_notes(para, end..end, cx);
        }
    }

    // ---- Notes ----

    /// Selects a part of a line of the notes in their box.
    pub(super) fn select_in_notes(
        &mut self,
        line: usize,
        part: Range<usize>,
        cx: &mut Context<Self>,
    ) {
        let text = self.editor.notes();
        let start: usize = text.split('\n').take(line).map(|l| l.len() + 1).sum();
        if let Some(n) = &self.notes {
            n.text.update(cx, |t, cx| {
                t.select(start + part.start..start + part.end, cx)
            });
        }
    }

    /// The line of the notes that `at` is in, and where in it.
    pub(super) fn line_of_notes(&self, at: usize) -> Option<(Place, usize)> {
        let slide = self.editor.current_slide()?;
        let before = self.editor.notes().get(..at)?;
        let start = before.rfind('\n').map_or(0, |i| i + 1);
        let line = before.matches('\n').count();
        Some(((TextLoc::shape(slide, NOTES), line), at - start))
    }

    /// Draws the waved lines under what is wrong in the notes. Asked before
    /// every frame.
    pub(super) fn mark_notes(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.notes.as_ref().map(|n| n.text.clone()) else {
            return;
        };
        let mut waves = Vec::new();
        let typing = text.read(cx).typing_at();
        let mut start = 0;
        let mut before = 0;
        let on = self.spelling.lines && self.spelling.checker.is_some();
        let lines = self.editor.proof_notes().into_iter().filter(|_| on);
        for (place, line) in lines {
            // Lines without text are left out of the list.
            let skipped = self.editor.notes()[start..].split('\n');
            start += skipped
                .take(place.1 - before)
                .map(|l| l.len() + 1)
                .sum::<usize>();
            before = place.1;
            for m in self.marks_of(place, Words::of(line)) {
                let r = start + m.range.start..start + m.range.end;
                if typing != Some(r.end) {
                    let color = if m.grammar { theme::FOCUS } else { theme::BAD };
                    waves.push((r, color));
                }
            }
        }
        text.update(cx, |t, cx| t.set_waves(waves, cx));
    }

    // ---- The lines on the slide ----

    /// The waved lines under what is wrong on the slide shown.
    pub(super) fn spelling_marks(&mut self, g: &Geometry, items: &mut Vec<Item>) {
        let s = &mut self.spelling;
        if s.drawn_on != self.editor.current_slide() {
            s.drawn_on = self.editor.current_slide();
            s.drawn.clear();
        }
        if !s.lines || s.checker.is_none() {
            return;
        }
        let caret = self.editor.text_selection().map(|(_, h)| h);
        let typing = s.typing.filter(|t| Some(*t) == caret);
        let mut marks = Vec::new();
        for place in self.editor.proof_shown() {
            let Some(words) = self.words(place) else {
                continue;
            };
            let (loc, para) = place;
            let done = |m: &&ProofMark| typing.is_none_or(|t| t != loc.at(para, m.range.end));
            marks.extend(self.marks_of(place, words).iter().filter(done).cloned());
        }
        let at = Point::new(g.slide.x, g.slide.y);
        items.extend(self.editor.proof_lines(&marks, g.scale, at));
    }

    /// What is wrong in a paragraph; until it is read again, what was wrong
    /// before and is still there.
    fn marks_of(&mut self, place: Place, words: Words) -> &[ProofMark] {
        let (loc, para) = place;
        let s = &mut self.spelling;
        if let Some(found) = s.known.get(&words) {
            let counts = |f: &&Found| !s.once.contains(&(place, f.word.clone()));
            let mark = |f: &Found| ProofMark {
                loc,
                para,
                range: f.range.clone(),
                grammar: !f.is_word(),
            };
            let new = found.iter().filter(counts).map(mark).collect();
            s.drawn.insert(place, (words.text, new));
        } else if let Some((old, before)) = s.drawn.get_mut(&place)
            && *old != words.text
        {
            before.retain_mut(|m| match moved(old, &words.text, &m.range) {
                Some(r) => {
                    m.range = r;
                    true
                }
                None => false,
            });
            *old = words.text;
        }
        s.drawn.get(&place).map_or(&[], |d| &d.1)
    }

    /// Checks the text on the slide shown that was not checked, while people
    /// go on typing. Asked before every frame.
    pub(super) fn check_shown(&mut self, cx: &mut Context<Self>) {
        let s = &self.spelling;
        if s.busy || !s.lines || s.checker.is_none() || self.unread().is_empty() {
            return;
        }
        self.spelling.busy = true;
        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(PAUSE).await;
            let work = view.update(cx, |v, _| {
                let round = v.spelling.round;
                v.checker().map(|checker| (checker, v.unread(), round))
            });
            let Ok(work) = work else { return };
            let done = match work {
                Some((checker, new, round)) => {
                    let look = async move { read(&checker, new) };
                    Some((cx.background_executor().spawn(look).await, round))
                }
                None => None,
            };
            let _ = view.update(cx, |v, cx| {
                v.spelling.busy = false;
                // By other rules by now: the next frame asks again.
                if let Some((found, _)) = done.filter(|d| d.1 == v.spelling.round) {
                    v.learn(found);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn unread(&self) -> Vec<Words> {
        let shown = self.editor.proof_shown().into_iter();
        let notes = self.notes.iter().flat_map(|_| self.editor.proof_notes());
        let words = shown.filter_map(|place| self.words(place));
        let words = words.chain(notes.map(|n| Words::of(n.1)));
        words.filter(|w| !self.is_known(w)).collect()
    }

    // ---- While typing ----

    /// After `text` was typed at the caret.
    pub(super) fn typed(&mut self, text: &str, cx: &mut Context<Self>) {
        let mut letters = text.chars();
        if let (Some(c), None) = (letters.next(), letters.next()) {
            self.correct_typing(c, false, cx);
        }
        self.spelling.typing = self.editor.text_selection().map(|(_, h)| h);
    }

    /// Corrects what was typed up to `typed`, the last letter of it. With
    /// `ahead` that letter is not in the text yet, as with Enter.
    pub(super) fn correct_typing(&mut self, typed: char, ahead: bool, cx: &mut Context<Self>) {
        self.spelling.corrected = None;
        let Some(s) = cx.try_global::<Speller>() else {
            return;
        };
        if !s.chosen().corrects {
            return;
        }
        let Some(p) = self.editor.proof_before_caret() else {
            return;
        };
        let before = match ahead {
            true => Some(p.text.as_str()),
            false => p.text.strip_suffix(typed),
        };
        let Some(before) = before.filter(|b| !b.is_empty() || !ahead) else {
            return;
        };
        let last = p.languages.last().filter(|l| l.0.end == p.text.len());
        let language = last.map_or(RunLanguage::Auto, |l| RunLanguage::from_tag(&l.1));
        let Some(c) = s.correction(before, typed, language) else {
            return;
        };
        let Some(word) = p.text.get(c.range.clone()).map(str::to_string) else {
            return;
        };
        let place = p.range(c.range);
        if let Ok(true) = self.editor.auto_correct(place, &c.text, c.superscript) {
            self.spelling.corrected = Some((self.editor.changes(), word));
        }
    }

    /// Before undo: a correction taken back is not made again.
    pub(super) fn forget_correction(&mut self, cx: &mut Context<Self>) {
        let now = self.editor.changes();
        let last = self.spelling.corrected.take();
        if let Some((_, word)) = last.filter(|c| c.0 == now) {
            cx.global_mut::<Speller>().never(&word);
        }
    }

    // ---- Language ----

    pub(super) fn ask_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let all = languages();
        let here = self.editor.language_here();
        let base = |t: &str| t.split('-').next().unwrap_or_default().to_lowercase();
        let place = here.and_then(|h| {
            let same = all.iter().position(|l| l.0.eq_ignore_ascii_case(&h));
            same.or_else(|| all.iter().position(|l| base(l.0) == base(&h)))
        });
        let caret = self.editor.text_selection().is_some_and(|(a, h)| a == h);
        let note = match caret {
            true => "For the word at the caret, or what you type next.",
            false => "For the selected text.",
        };
        let names: Vec<String> = all.iter().map(|l| l.1.clone()).collect();
        let view = cx.entity();
        Dialog::new("Language")
            .rows([
                Row::note(note),
                Row::wide(Input::list("language", names, place, 260.)),
            ])
            .on_ok(move |form, window, cx| {
                let tag = form.chosen("language").and_then(|i| all.get(i));
                let Some((tag, _)) = tag else {
                    return Err("Choose a language.".into());
                };
                view.update(cx, |v, cx| {
                    let r = v.editor.set_language(tag);
                    v.report(r, window, cx);
                });
                Ok(())
            })
            .open(window, cx);
    }

    /// Whether there is text to say a language of.
    pub(super) fn can_say_language(&self) -> bool {
        self.editing() || !self.editor.selected_shapes().is_empty()
    }
}

fn look(checker: &Checker, words: &Words) -> Vec<Found> {
    check(checker, &Once::new(), BlockId(0), &words.proof())
}

/// Reads paragraphs, for the background.
pub(super) fn read(checker: &Checker, new: Vec<Words>) -> Vec<(Words, Vec<Found>)> {
    let each = new.into_iter().map(|w| {
        let found = look(checker, &w);
        (w, found)
    });
    each.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_stays_with_its_word_until_it_is_read_again() {
        let to = |old: &str, new: &str, r: Range<usize>| moved(old, new, &r);
        // "teh" in "a teh b".
        assert_eq!(to("a teh b", "a teh bc", 2..5), Some(2..5));
        assert_eq!(to("a teh b", "xa teh b", 2..5), Some(3..6));
        assert_eq!(to("a teh b", "a the b", 2..5), None);
        assert_eq!(to("a teh b", "a teh b", 2..5), Some(2..5));
        assert_eq!(to("a teh b", "", 2..5), None);
        // "नमस्ते" is 18 bytes long.
        assert_eq!(to("क नमस्ते", "कि क नमस्ते", 4..22), Some(11..29));
    }

    #[test]
    fn the_same_words_are_read_once() {
        let checker = Checker::new(Default::default());
        let words = Words {
            text: "This is teh plan".into(),
            languages: vec![(0..16, "en-US".into())],
        };
        let found = read(&checker, vec![words.clone()]);
        assert!(found[0].0 == words);
        let [f] = &found[0].1[..] else {
            panic!("one mistake");
        };
        assert_eq!((f.range.clone(), f.word.as_str()), (8..11, "teh"));
        assert_eq!((f.before.as_str(), f.after.as_str()), ("This is ", " plan"));
        let french = Words {
            languages: vec![(0..16, "fr-FR".into())],
            ..words
        };
        assert!(read(&checker, vec![french])[0].1.is_empty());
    }
}
