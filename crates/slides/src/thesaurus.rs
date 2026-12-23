//! The word at the caret, and another one in its place.

use ed_model::slides::SlideError;
use ed_text::Shaper;

use crate::SlideEditor;
use crate::find::Found;

/// Longer selections are not one word or saying.
const LONGEST: usize = 100;

impl<S: Shaper> SlideEditor<S> {
    /// The selected words in one paragraph, or the word at the caret.
    fn word_to_look_up(&self) -> Option<(Found, String)> {
        let (a, h) = self.text_selection()?;
        if a.para != h.para {
            return None;
        }
        let text = self.para_text(a.loc, a.para);
        let mut range = a.offset.min(h.offset)..a.offset.max(h.offset);
        if range.is_empty() {
            let mut word = self.shaper().word_at(text, h.offset);
            let has_letters = |r: &std::ops::Range<usize>| {
                let part = text.get(r.clone()).unwrap_or_default();
                part.chars().any(char::is_alphanumeric)
            };
            // At the end of a word the caret belongs to it.
            if !has_letters(&word) && h.offset > 0 {
                let before = text[..h.offset].char_indices().next_back()?.0;
                word = self.shaper().word_at(text, before);
            }
            range = word;
        }
        let part = text.get(range.clone())?;
        // Signs of Devanagari words are not all letters to Unicode.
        let sign = |c: char| matches!(c, '\u{900}'..='\u{963}' | '\u{200C}' | '\u{200D}');
        let cut = |c: char| !c.is_alphanumeric() && !sign(c);
        let start = part.len() - part.trim_start_matches(cut).len();
        let word = part.trim_matches(cut);
        if word.is_empty() || word.len() > LONGEST {
            return None;
        }
        let from = range.start + start;
        let found = Found {
            loc: a.loc,
            para: a.para,
            range: from..from + word.len(),
        };
        Some((found, word.to_string()))
    }

    pub fn word_here(&self) -> Option<String> {
        self.word_to_look_up().map(|w| w.1)
    }

    /// Puts `with` in place of the word at the caret if that is one of
    /// `known`, else at the caret.
    pub fn put_word(&mut self, with: &str, known: &[String]) -> Result<(), SlideError> {
        match self.word_to_look_up() {
            Some((at, word)) if known.contains(&word) => self.correct(&at, with),
            _ => self.type_text(with),
        }
    }
}

#[cfg(test)]
mod tests {
    use ed_model::slides::TextLoc;
    use ed_render::Rect;
    use ed_text::FakeShaper;

    use super::*;
    use crate::NewShape;

    fn typed(text: &str) -> (SlideEditor<FakeShaper>, TextLoc) {
        let data = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../pptx/tests/data/powerpoint.pptx"
        );
        let bytes = std::fs::read(data).unwrap();
        let mut e = SlideEditor::new(FakeShaper, ed_pptx::open(&bytes).unwrap().0);
        let place = Rect::new(50.0, 50.0, 400.0, 100.0);
        let id = e.insert_shape(NewShape::TextBox, place).unwrap();
        let loc = TextLoc::shape(e.current_slide().unwrap(), id);
        e.edit_text_at(loc.at(0, 0));
        e.type_text(text).unwrap();
        (e, loc)
    }

    #[test]
    fn a_word_is_found_and_replaced() {
        let (mut e, loc) = typed("A large, नेपाली house");
        e.edit_text_at(loc.at(0, 7));
        assert_eq!(e.word_here().as_deref(), Some("large"));
        e.put_word("big", &["large".into()]).unwrap();
        assert_eq!(e.para_text(loc, 0), "A big, नेपाली house");
        e.edit_text_at(loc.at(0, 10));
        assert_eq!(e.word_here().as_deref(), Some("नेपाली"));
        // A word that was not looked up stays.
        let end = e.para_text(loc, 0).len();
        e.edit_text_at(loc.at(0, end));
        e.put_word("s", &["large".into()]).unwrap();
        assert_eq!(e.para_text(loc, 0), "A big, नेपाली houses");
    }
}
