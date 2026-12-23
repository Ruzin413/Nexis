//! Spelling and grammar on the page: the check in the background, and the
//! corrections while typing.

use std::collections::HashSet;
use std::ops::Range;
use std::time::Duration;

use ed_editor::rich::{ProofText, WordMark};
use ed_model::doc::BlockId;
use ed_spell::{Checker, Problem, ProblemKind, Run, RunLanguage};
use gpui::{Context, Window};

use super::DocumentView;
use super::spell_words::Speller;

/// So long after a frame the paragraphs in view are checked: letters that
/// follow each other quickly are checked together.
const PAUSE: Duration = Duration::from_millis(150);

/// Paragraph and word: ignored there only.
pub(crate) type Once = HashSet<(BlockId, String)>;

#[derive(Default)]
pub(super) struct Proof {
    /// The version of the app's checker that `checker` was made of.
    version: u64,
    checker: Option<Checker>,
    /// Ignored in all of this document.
    ignored: Vec<String>,
    once: Once,
    /// Goes up when other words than before are wrong.
    pub(super) round: u64,
    busy: bool,
    /// The last correction while typing: the count of changes after it, and
    /// what was typed.
    corrected: Option<(u64, String)>,
    pub(super) menu: Option<super::spell_menu::Menu>,
}

/// Something wrong in a paragraph.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Found {
    pub block: BlockId,
    /// In the paragraph.
    pub range: Range<usize>,
    pub word: String,
    /// What is before and after it in the sentence.
    pub before: String,
    pub after: String,
    pub problem: Problem,
}

/// So much of a sentence is shown at each side, in bytes.
const AROUND: usize = 160;

fn is_end(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '\u{964}' | '\n' | '\u{B}')
}

fn sentence(text: &str, range: &Range<usize>) -> (String, String) {
    let (before, after) = (&text[..range.start], &text[range.end..]);
    let start = before.trim_end().rfind(is_end);
    let start = start.map_or(0, |i| {
        i + before[i..].chars().next().map_or(1, char::len_utf8)
    });
    let mut before = before[start..].trim_start();
    if before.len() > AROUND {
        let far = before.len() - AROUND;
        let cut = before.char_indices().find(|(i, c)| *i >= far && *c == ' ');
        before = cut.map_or("", |c| &before[c.0..]);
    }
    let end = after.char_indices().find(|(_, c)| is_end(*c));
    let mut after = &after[..end.map_or(after.len(), |(i, c)| i + c.len_utf8())];
    if after.len() > AROUND {
        let cut = after.char_indices().take_while(|(i, _)| *i < AROUND);
        after = &after[..cut.filter(|c| c.1 == ' ').last().map_or(0, |c| c.0)];
    }
    (before.to_string(), after.trim_end().to_string())
}

impl Found {
    /// What a suggestion is called: with the words around it where it is
    /// only about spaces and signs.
    pub(crate) fn label(&self, suggestion: &str) -> String {
        if self.problem.kind == ProblemKind::RepeatedWord {
            return "Delete Repeated Word".into();
        }
        if suggestion.chars().any(char::is_alphanumeric) {
            return suggestion.to_string();
        }
        let last = self.before.rsplit(' ').next().unwrap_or_default();
        let first = self.after.split(' ').next().unwrap_or_default();
        match last.is_empty() && first.is_empty() {
            true => format!("\u{201C}{suggestion}\u{201D}"),
            false => format!("{last}{suggestion}{first}"),
        }
    }

    /// Whether one can put the word into the dictionary.
    pub(crate) fn is_word(&self) -> bool {
        self.problem.kind.is_spelling()
    }
}

/// The languages of a text for the checker.
fn runs(p: &ProofText) -> Vec<Run> {
    let run = |(range, tag): &(Range<usize>, String)| Run {
        range: range.clone(),
        language: RunLanguage::from_tag(tag),
    };
    p.languages.iter().map(run).collect()
}

/// What is wrong in a paragraph.
pub(crate) fn check(checker: &Checker, once: &Once, block: BlockId, p: &ProofText) -> Vec<Found> {
    let problems = checker.check(&p.text, &runs(p)).into_iter();
    let found = problems.filter_map(|problem| {
        let word = p.text.get(problem.range.clone())?.to_string();
        if !once.is_empty() && once.contains(&(block, word.clone())) {
            return None;
        }
        let (before, after) = sentence(&p.text, &problem.range);
        Some(Found {
            block,
            range: p.range(problem.range.clone()),
            word,
            before,
            after,
            problem,
        })
    });
    found.collect()
}

impl DocumentView {
    /// Takes over what was changed in the rules or the dictionary.
    pub(super) fn follow_speller(&mut self, cx: &mut Context<Self>) {
        let Some(s) = cx.try_global::<Speller>() else {
            return;
        };
        if s.version() == self.proof.version {
            return;
        }
        let mut checker = s.checker().clone();
        checker.add_words(&self.proof.ignored);
        let lines = s.chosen().lines && self.page;
        self.proof.version = s.version();
        self.proof.checker = Some(checker);
        if let Some(e) = self.word_mut() {
            e.show_word_marks(lines);
        }
        self.check_again(cx);
    }

    /// For another document.
    pub(super) fn forget_ignored(&mut self) {
        self.proof = Proof {
            round: self.proof.round + 1,
            busy: self.proof.busy,
            ..Proof::default()
        };
    }

    fn check_again(&mut self, cx: &mut Context<Self>) {
        self.proof.round += 1;
        if let Some(e) = self.word_mut() {
            e.check_words_again();
        }
        cx.notify();
    }

    /// The checker with the words ignored here, and those ignored once.
    pub(super) fn checker(&self) -> Option<(Checker, Once)> {
        let checker = self.proof.checker.clone()?;
        Some((checker, self.proof.once.clone()))
    }

    /// What is wrong in one paragraph now.
    pub(super) fn problems_in(&self, block: BlockId) -> Vec<Found> {
        let proof = self.word().and_then(|e| e.proof_text(block));
        match (proof, &self.proof.checker) {
            (Some(p), Some(checker)) => check(checker, &self.proof.once, block, &p),
            _ => Vec::new(),
        }
    }

    pub(super) fn ignore_once(&mut self, f: &Found, cx: &mut Context<Self>) {
        self.proof.once.insert((f.block, f.word.clone()));
        self.check_again(cx);
    }

    pub(super) fn ignore_all(&mut self, word: &str, cx: &mut Context<Self>) {
        self.proof.ignored.push(word.to_string());
        if let Some(checker) = &mut self.proof.checker {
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
        f: &Found,
        with: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.word_edit(window, cx, |e| {
            e.correct(f.block, f.range.clone(), with);
        });
    }

    /// Checks the paragraphs that were drawn and are not checked, while
    /// people go on typing. Asked after every frame.
    pub(super) fn check_shown(&mut self, cx: &mut Context<Self>) {
        let due = |v: &Self| {
            let word = v.word().filter(|e| e.word_marks_shown());
            word.is_some_and(|e| !e.paragraphs_to_check().is_empty())
        };
        if self.proof.busy || self.proof.checker.is_none() || !due(self) {
            return;
        }
        self.proof.busy = true;
        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(PAUSE).await;
            let work = view.update(cx, |v, _| {
                let (checker, once) = v.checker()?;
                let e = v.word()?;
                let shown = e.paragraphs_to_check().into_iter();
                let texts = shown.filter_map(|b| {
                    let raw = e.doc().paragraph(b)?.text.text.clone();
                    Some((b, raw, e.proof_text(b)?))
                });
                Some((checker, once, texts.collect::<Vec<_>>(), v.proof.round))
            });
            let Ok(work) = work else { return };
            let done = match work {
                Some((checker, once, texts, round)) => {
                    let look = move || {
                        let each = texts.into_iter().map(|(b, raw, p)| {
                            let found = check(&checker, &once, b, &p).into_iter();
                            let marks = found.map(|f| WordMark {
                                range: f.range,
                                grammar: !f.problem.kind.is_spelling(),
                            });
                            (b, raw, marks.collect())
                        });
                        each.collect::<Vec<(BlockId, String, Vec<WordMark>)>>()
                    };
                    let found = cx.background_executor().spawn(async move { look() });
                    Some((found.await, round))
                }
                None => None,
            };
            let _ = view.update(cx, |v, cx| {
                v.proof.busy = false;
                // By other rules by now: the next frame asks again.
                if let Some((found, _)) = done.filter(|d| d.1 == v.proof.round)
                    && let Some(e) = v.word_mut()
                {
                    for (b, raw, marks) in found {
                        e.set_word_marks(b, &raw, marks);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ---- Corrections while typing ----

    /// Corrects what was typed up to `typed`, the last letter of it. With
    /// `ahead` that letter is not in the text yet, as with Enter.
    pub(super) fn correct_typing(&mut self, typed: char, ahead: bool, cx: &mut Context<Self>) {
        self.proof.corrected = None;
        let Some(s) = cx.try_global::<Speller>() else {
            return;
        };
        let Some(e) = self.word_mut().filter(|e| !e.in_equation()) else {
            return;
        };
        if !s.chosen().corrects {
            return;
        }
        let Some(p) = e.proof_before_caret() else {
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
        if e.auto_correct(p.range(c.range), &c.text, c.superscript) {
            self.proof.corrected = Some((e.changes(), word));
        }
    }

    /// The word that undo gives back now, if a correction was the last
    /// thing done.
    pub(super) fn corrected_last(&mut self) -> Option<String> {
        let now = self.word()?.changes();
        let last = self.proof.corrected.take();
        last.filter(|c| c.0 == now).map(|c| c.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, word: &str) -> (String, String) {
        let i = text.find(word).unwrap();
        sentence(text, &(i..i + word.len()))
    }

    /// Times of typing in 10,000 paragraphs with the lines shown.
    #[test]
    #[ignore = "takes a while; for measuring"]
    fn typing_speed_with_spelling() {
        use ed_model::doc::{Block, Container, Paragraph, Pos};
        use std::time::Instant;
        let mut doc = ed_docx::blank();
        for i in 0..10_000 {
            let text = format!(
                "Paragraph {i} has some wrods in it, long enough to need a second line \
                 on the page, and नेपाली अक्षरहरू पनि छन् so that both scripts are shaped."
            );
            let p = Paragraph::new(&text, Default::default());
            doc.append(Container::Body, Block::Paragraph(p)).unwrap();
        }
        let middle = doc.body()[5_000];
        let shaper = ed_text::TextShaper::bundled().unwrap();
        let mut e = ed_editor::rich::DocEditor::new(shaper, doc);
        e.set_viewport(900.0);
        e.select_range(Pos::new(middle, 10), Pos::new(middle, 10));
        let speller = Speller::for_tests(Default::default());
        speller.checker().check("Load the wrods.", &[]);
        for on in [false, true] {
            e.show_word_marks(on);
            e.display_list();
            let (mut keys, mut checks) = (Vec::new(), Vec::new());
            for c in "Now we type a few more words here to see how long each of them takes ".chars()
            {
                let t = Instant::now();
                e.type_text(c.encode_utf8(&mut [0; 4]));
                if on {
                    let p = e.proof_before_caret().unwrap();
                    speller.correction(&p.text, c, RunLanguage::Auto);
                }
                e.display_list();
                let asked = e.paragraphs_to_check();
                keys.push(t.elapsed());
                // This part is done beside, while one types on.
                let t = Instant::now();
                for b in asked {
                    let p = e.proof_text(b).unwrap();
                    let found = check(speller.checker(), &Once::new(), b, &p);
                    let marks = found.into_iter().map(|f| WordMark {
                        range: f.range,
                        grammar: false,
                    });
                    let marks = marks.collect();
                    let text = e.doc().paragraph(b).unwrap().text.text.clone();
                    assert!(e.set_word_marks(b, &text, marks));
                }
                checks.push(t.elapsed());
            }
            for (name, mut times) in [("key", keys), ("check beside", checks)] {
                times.sort();
                let (half, last) = (times[times.len() / 2], times[times.len() - 1]);
                eprintln!("spelling {on}, {name}: median {half:?}, worst {last:?}");
            }
        }
    }

    #[test]
    fn the_sentence_around_a_word() {
        let text = "One here. This is teh one! And more.";
        let expected = ("This is ".to_string(), " one!".to_string());
        assert_eq!(at(text, "teh"), expected);
        let text = "यो एक हो। म घर जान्छु। अनि";
        assert_eq!(at(text, "घर"), ("म ".to_string(), " जान्छु।".to_string()));
        // Far away is cut between words.
        let text = format!("{}teh {}", "नेपाल ".repeat(200), "देश ".repeat(200));
        let (a, b) = at(&text, "teh");
        assert!(a.len() <= AROUND && a.starts_with(" नेपाल"));
        assert!(b.len() <= AROUND && b.ends_with("देश"));
    }

    #[test]
    fn signs_are_named_with_their_words() {
        let checker = Checker::new(Default::default());
        let mut p = ProofText::default();
        p.text = "We came , we saw the the end.".into();
        let found = check(&checker, &Once::new(), BlockId(1), &p);
        let labels = |f: &Found| -> Vec<String> {
            let all = f.problem.suggestions.iter();
            all.map(|s| f.label(s)).collect()
        };
        assert_eq!(found.len(), 2);
        assert_eq!(labels(&found[0]), ["came,"]);
        assert_eq!(labels(&found[1]), ["Delete Repeated Word"]);
        let once = Once::from([(BlockId(1), "the the".to_string())]);
        assert_eq!(check(&checker, &once, BlockId(1), &p).len(), 1);
        assert_eq!(check(&checker, &once, BlockId(2), &p).len(), 2);
    }
}
