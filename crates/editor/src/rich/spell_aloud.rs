//! Reading aloud: what comes next, and the word on the page that is spoken.

use std::ops::Range;

use ed_model::doc::{BlockId, Pos};
use ed_text::Shaper;

use super::DocEditor;
use super::spell::ProofText;

impl<S: Shaper> DocEditor<S> {
    /// The paragraphs from the caret, or from the start of the selection, to
    /// the end of the text, header, note or box it is in.
    pub fn paragraphs_from_here(&self) -> Vec<BlockId> {
        let from = self.core.ordered().0.block;
        let mut all = self.core.doc.paragraphs_of(self.core.story);
        let at = all.iter().position(|b| *b == from).unwrap_or(0);
        all.split_off(at)
    }

    /// The text of a paragraph from a place on, as people read it.
    pub fn proof_from(&self, block: BlockId, from: usize) -> Option<ProofText> {
        self.core.para_text(block).get(from..)?;
        self.proof_part(block, from, usize::MAX)
    }

    /// Marks the word that is spoken and puts the caret before it, in view.
    pub fn show_spoken(&mut self, block: BlockId, range: Range<usize>) -> bool {
        if self.core.para_text(block).get(range.clone()).is_none() {
            return false;
        }
        let at = Pos::new(block, range.start);
        self.select_range(at, at);
        self.core.spoken = Some((block, range));
        true
    }

    pub fn hide_spoken(&mut self) {
        self.core.spoken = None;
    }
}

#[cfg(test)]
mod tests {
    use super::super::header_tests::{doc, editor};
    use super::*;

    #[test]
    fn reading_begins_at_the_caret() {
        let mut e = editor(doc(4));
        let b = e.doc().body().to_vec();
        e.select_range(Pos::new(b[1], 0), Pos::new(b[1], 0));
        e.type_text("पानी runs ");
        let at = Pos::new(b[1], "पानी ".len());
        e.select_range(at, at);
        assert_eq!(e.paragraphs_from_here(), b[1..]);
        let text = e.proof_from(b[1], at.offset).unwrap();
        assert!(text.text.starts_with("runs "));
        let word = text.range(0..4);
        assert_eq!(word, at.offset..at.offset + 4);
        let changes = e.changes();
        assert!(e.show_spoken(b[1], word));
        assert_eq!(e.selection().head, at);
        assert_eq!(e.changes(), changes);
        // Inside a letter, or behind the text.
        assert!(!e.show_spoken(b[1], 1..4));
        assert!(e.proof_from(b[1], 1).is_none());
        assert!(e.proof_from(b[1], 9999).is_none());
        e.hide_spoken();
    }
}
