//! Showing what a change would look like before it is chosen, such as a font
//! while the mouse is on it in the list.

use ed_model::doc::CharProp;
use ed_model::history::History;
use ed_text::Shaper;

use crate::editor::{Deck, SlideEditor};

/// What comes back when the trial is over.
pub(crate) struct Trial {
    /// The steps before it. Those of the trial are in a history of their own,
    /// so undo and redo never see them.
    history: History<Deck>,
    pending: Vec<CharProp>,
    /// While its changes are made; any later change ends the trial.
    begins: bool,
}

impl<S: Shaper> SlideEditor<S> {
    /// Makes the changes of `f` to be looked at only, instead of those of an
    /// earlier trial.
    pub fn try_out(&mut self, f: impl FnOnce(&mut Self)) {
        self.end_trial();
        self.trial = Some(Trial {
            history: std::mem::take(&mut self.history),
            pending: self.pending.clone(),
            begins: true,
        });
        f(self);
        if let Some(trial) = &mut self.trial {
            trial.begins = false;
        }
    }

    /// Takes back what [`Self::try_out`] did. Returns false when there was
    /// nothing.
    pub fn end_trial(&mut self) -> bool {
        if self.trial.as_ref().is_none_or(|t| t.begins) {
            return false;
        }
        let Some(trial) = self.trial.take() else {
            return false;
        };
        let mut undone = false;
        while self.history.undo(&mut self.deck).unwrap_or(false) {
            undone = true;
        }
        self.history = trial.history;
        self.pending = trial.pending;
        if undone {
            self.touched();
        }
        true
    }

    pub fn is_trial(&self) -> bool {
        self.trial.is_some()
    }
}

#[cfg(test)]
mod tests {
    use ed_model::doc::FontRef;
    use ed_model::slides::{Presentation, TextLoc};
    use ed_text::FakeShaper;

    use super::*;

    const DATA: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../pptx/tests/data/powerpoint.pptx"
    );

    fn font(pres: &Presentation, loc: TextLoc) -> Option<FontRef> {
        let text = &pres.paragraph(loc, 0).unwrap().text;
        text.format_at(0).unwrap().font.clone()
    }

    #[test]
    fn a_font_is_tried_and_leaves_nothing_behind() {
        let bytes = std::fs::read(DATA).unwrap();
        let pres = ed_pptx::open(&bytes).unwrap().0;
        let slide = pres.slide_ids()[0];
        let title = pres.slide(slide).unwrap().shapes[0].id;
        let loc = TextLoc::shape(slide, title);
        let mut e = SlideEditor::new(FakeShaper, pres);
        e.select_shapes(vec![title]);
        e.toggle_bold().unwrap();
        e.undo();
        let before = e.presentation().clone();
        let same =
            |e: &SlideEditor<FakeShaper>| e.presentation().slide(slide) == before.slide(slide);
        for name in ["Georgia", "Impact"] {
            e.try_out(|e| e.set_font(name).unwrap());
            let tried = Some(FontRef::Name(name.into()));
            assert_eq!(font(e.presentation(), loc), tried);
            assert!(e.is_trial());
        }
        assert!(e.end_trial() && !e.end_trial());
        assert!(same(&e) && !e.is_modified());
        assert!(!e.can_undo() && e.can_redo());

        // What is done next ends it, and is a step of its own.
        e.try_out(|e| e.set_font("Impact").unwrap());
        e.toggle_italic().unwrap();
        assert!(!e.is_trial() && e.can_undo());
        assert_eq!(font(e.presentation(), loc), font(&before, loc));
        e.undo();
        assert!(same(&e));
    }
}
