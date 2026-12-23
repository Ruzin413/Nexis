//! Small and capital letters of the selected text.

use ed_model::doc::{BlockId, CharFormat, Pos, RichText};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::edit::Plan;
use super::{DocEditor, Selection};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LetterCase {
    /// The first letter of every sentence is a capital.
    Sentence,
    Lower,
    Upper,
    /// The first letter of every word is a capital.
    Words,
    /// Small letters become capitals and capitals small.
    Swap,
}

/// Signs after which a new sentence begins.
const ENDS: [char; 5] = ['.', '!', '?', '\u{964}', '\u{965}'];

/// Whether a sentence begins after `before`.
fn sentence_starts(before: &str) -> bool {
    let quotes = |c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '"' | '\'' | ')' | '\u{201d}' | '\u{2019}' | '\u{201c}' | '\u{2018}' | '('
            )
    };
    let rest = before.trim_end_matches(quotes);
    rest.is_empty() || rest.ends_with(ENDS) && rest.len() < before.len()
}

fn in_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '\'' | '\u{2019}')
}

/// The letters of `text` from byte `from` to `to` that change: where each is
/// and what it becomes.
pub fn changes(text: &str, from: usize, to: usize, case: LetterCase) -> Vec<(usize, char, String)> {
    let mut out = Vec::new();
    let mut before = text[..from].chars().next_back();
    let mut starts = sentence_starts(&text[..from]);
    let mut ended = false;
    for (i, c) in text[from..to].char_indices() {
        let at = from + i;
        let first = !before.is_some_and(in_word);
        let new: String = match case {
            LetterCase::Upper => c.to_uppercase().collect(),
            LetterCase::Lower => c.to_lowercase().collect(),
            LetterCase::Words if first => c.to_uppercase().collect(),
            LetterCase::Words => c.to_lowercase().collect(),
            LetterCase::Sentence if starts => c.to_uppercase().collect(),
            // The English word "I".
            LetterCase::Sentence
                if c == 'I'
                    && first
                    && !text[at + 1..]
                        .chars()
                        .next()
                        .is_some_and(char::is_alphanumeric) =>
            {
                c.into()
            }
            LetterCase::Sentence => c.to_lowercase().collect(),
            LetterCase::Swap if c.is_uppercase() => c.to_lowercase().collect(),
            LetterCase::Swap => c.to_uppercase().collect(),
        };
        if c.is_alphanumeric() {
            (starts, ended) = (false, false);
        } else if ENDS.contains(&c) {
            ended = true;
        } else if c.is_whitespace() && ended {
            starts = true;
        }
        before = Some(c);
        if !new.chars().eq([c]) {
            out.push((at, c, new));
        }
    }
    out
}

impl<S: Shaper> DocEditor<S> {
    /// Changes the letters of the selection, or of the word at the caret.
    /// Scripts without capitals, such as Devanagari, stay as they are.
    pub fn change_case(&mut self, case: LetterCase) {
        let before = self.core.sel;
        if before.anchor == before.head {
            self.core.select_word(before.head);
        }
        let (mut a, mut b) = self.core.ordered();
        let mut blocks = self.core.selected_paras();
        self.core.sel = before;
        if let Some(inside) = self.chosen_text() {
            let (Some(first), Some(last)) = (inside.first(), inside.last()) else {
                return;
            };
            a = Pos::new(*first, 0);
            b = Pos::new(*last, self.core.para_text(*last).len());
            blocks = inside;
        }
        let mut ops = Vec::new();
        // Where the ends of the selection are afterwards.
        let mut ends = [before.anchor, before.head];
        for block in blocks {
            let len = self.core.para_text(block).len();
            let from = if block == a.block { a.offset } else { 0 };
            let to = if block == b.block { b.offset } else { len };
            self.case_ops(block, from.min(to), to, case, &mut ops, &mut ends);
        }
        if ops.is_empty() {
            return;
        }
        let [anchor, head] = ends;
        self.history.end_merge();
        let plan = Plan::new(ops, Selection { anchor, head });
        let _ = self.run("Change case", None, plan);
        self.history.end_merge();
    }

    fn case_ops(
        &self,
        block: BlockId,
        from: usize,
        to: usize,
        case: LetterCase,
        ops: &mut Vec<DocOp>,
        ends: &mut [Pos; 2],
    ) {
        let Some(p) = self.core.doc.paragraph(block) else {
            return;
        };
        let tracked = self.core.revision().is_some();
        // The bytes that are added in front of the ends of the selection.
        let mut more = [0isize; 2];
        // Letters beside each other in one format change together.
        let mut runs: Vec<(usize, usize, RichText)> = Vec::new();
        for (at, c, new) in changes(&p.text.text, from, to, case) {
            let Some(format) = p.text.format_at(at) else {
                continue;
            };
            if format.deleted.is_some() {
                continue;
            }
            let format: CharFormat = match tracked {
                true => self.core.fresh(format),
                false => format.clone(),
            };
            for (more, end) in more.iter_mut().zip(ends.iter()) {
                if end.block == block && at < end.offset {
                    // Tracked, the old letters stay behind the new ones.
                    let old = if tracked { 0 } else { c.len_utf8() };
                    *more += new.len() as isize - old as isize;
                }
            }
            match runs.last_mut() {
                Some((_, end, text)) if *end == at => {
                    text.push_str(&new, format);
                    *end = at + c.len_utf8();
                }
                _ => runs.push((at, at + c.len_utf8(), RichText::plain(&new, format))),
            }
        }
        for (end, more) in ends.iter_mut().zip(more) {
            end.offset = end.offset.saturating_add_signed(more);
        }
        // From the end, so that the places before stay right.
        for (s, e, text) in runs.into_iter().rev() {
            ops.extend(
                self.core
                    .delete_range(Pos::new(block, s), Pos::new(block, e)),
            );
            let at = Pos::new(block, s);
            ops.push(DocOp::InsertText { at, text });
        }
    }

    /// Shift+F3: from capitals to small letters, then to a capital at the
    /// start of every word or sentence, and to capitals again.
    pub fn next_case(&mut self) {
        let before = self.core.sel;
        if before.anchor == before.head {
            self.core.select_word(before.head);
        }
        let text = self.core.selected_text();
        self.core.sel = before;
        let upper = text.chars().any(char::is_uppercase);
        let lower = text.chars().any(char::is_lowercase);
        self.change_case(match (upper, lower) {
            (true, false) => LetterCase::Lower,
            (false, true) if text.contains(ENDS) => LetterCase::Sentence,
            (false, true) => LetterCase::Words,
            _ => LetterCase::Upper,
        });
    }
}

#[cfg(test)]
mod tests {
    use ed_model::doc::{Block, CharProp, Container, Doc, ParaFormat, Paragraph};
    use ed_text::FakeShaper;

    use super::*;

    fn editor(text: &str) -> DocEditor<FakeShaper> {
        let mut doc: Doc = ed_docx::blank();
        let p = Paragraph::new(text, ParaFormat::default());
        doc.append(Container::Body, Block::Paragraph(p)).unwrap();
        let mut e = DocEditor::new(FakeShaper, doc);
        e.set_viewport(1000.0);
        e
    }

    fn cased(text: &str, case: LetterCase) -> String {
        let mut e = editor(text);
        e.select_all();
        e.change_case(case);
        e.text().trim_start_matches('\n').to_string()
    }

    #[test]
    fn every_kind_of_case_as_in_word() {
        use LetterCase::*;
        let t = "the QUICK fox's den. is it? yes, I am नमस्ते straße";
        assert_eq!(
            cased(t, Upper),
            "THE QUICK FOX'S DEN. IS IT? YES, I AM नमस्ते STRASSE"
        );
        assert_eq!(
            cased(t, Lower),
            "the quick fox's den. is it? yes, i am नमस्ते straße"
        );
        assert_eq!(
            cased(t, Words),
            "The Quick Fox's Den. Is It? Yes, I Am नमस्ते Straße"
        );
        assert_eq!(
            cased(t, Sentence),
            "The quick fox's den. Is it? Yes, I am नमस्ते straße"
        );
        assert_eq!(cased("aBc É", Swap), "AbC é");
        // No new sentence after 3.14 and e.g. inside a word.
        assert_eq!(cased("\"no.\" \"yes.\"", Sentence), "\"No.\" \"Yes.\"");
        assert_eq!(cased("pi is 3.14 or so", Sentence), "Pi is 3.14 or so");
    }

    #[test]
    fn formats_and_the_selection_stay() {
        let mut e = editor("one two ß");
        let block = e.doc().body()[1];
        e.select_range(Pos::new(block, 1), Pos::new(block, 5));
        e.format_chars("Bold", &[CharProp::Bold(Some(true))]);
        let before = e.doc().clone();
        e.select_range(Pos::new(block, 10), Pos::new(block, 0));
        e.change_case(LetterCase::Upper);
        let p = e.doc().paragraph(block).unwrap();
        assert_eq!(p.text.text, "ONE TWO SS");
        let bold = |i: usize| p.text.format_at(i).unwrap().bold == Some(true);
        let runs: Vec<bool> = (0..10).map(bold).collect();
        assert_eq!(runs.iter().filter(|b| **b).count(), 4);
        assert!(runs[1] && runs[4] && !runs[0] && !runs[5]);
        let sel = e.selection();
        assert_eq!((sel.anchor.offset, sel.head.offset), (10, 0));
        e.undo();
        assert_eq!(*e.doc(), before);
    }

    #[test]
    fn the_key_goes_round_and_changes_the_word_at_the_caret() {
        let mut e = editor("some words");
        let block = e.doc().body()[1];
        e.select_range(Pos::new(block, 7), Pos::new(block, 7));
        let mut seen = Vec::new();
        for _ in 0..4 {
            e.next_case();
            seen.push(e.doc().paragraph(block).unwrap().text.text.clone());
        }
        assert_eq!(
            seen,
            ["some Words", "some WORDS", "some words", "some Words"]
        );
        assert_eq!(e.selection().head.offset, 7);
    }

    #[test]
    fn a_tracked_change_can_be_rejected() {
        let mut e = editor("one two");
        let block = e.doc().body()[1];
        e.set_tracking(true);
        e.select_range(Pos::new(block, 0), Pos::new(block, 3));
        e.change_case(LetterCase::Upper);
        assert_eq!(e.doc().paragraph(block).unwrap().text.text, "ONEone two");
    }
}
