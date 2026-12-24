//! What the chat needs of the open presentation's file to give it another
//! design, and what it gives back.

use std::sync::Arc;

use ed_pptx::PptxFile;
use ed_ui::Kind;
use gpui::Context;

use super::Files;
use crate::ai::shelf::Place;

impl Files {
    /// The user's instructions for the AI go into the open file, with the
    /// next save.
    pub fn set_instructions(&mut self, kind: Kind, text: &str, cx: &mut Context<Self>) {
        let own = match kind {
            Kind::Word => &mut self.word.instructions,
            Kind::Excel => &mut self.link.instructions,
            Kind::Presentation => &mut self.deck.instructions,
            Kind::Pdf => return,
        };
        if !own.set(text) {
            return;
        }
        match kind {
            Kind::Word => self.document.update(cx, |d, cx| {
                if let Some(e) = d.word_mut() {
                    e.mark_unsaved();
                }
                cx.notify();
            }),
            Kind::Excel => self.sheet.update(cx, |s, cx| {
                s.update_book(cx, |book| book.mark_unsaved());
            }),
            _ => self.slides.update(cx, |s, cx| {
                s.editor_mut().mark_unsaved();
                cx.notify();
            }),
        }
    }

    /// Those of the file of a kind; none for a PDF file.
    pub(super) fn instructions(&self, kind: Kind) -> Arc<str> {
        match kind {
            Kind::Word => self.word.instructions.text().clone(),
            Kind::Excel => self.link.instructions.text().clone(),
            Kind::Presentation => self.deck.instructions.text().clone(),
            Kind::Pdf => "".into(),
        }
    }

    /// Tells the chat what the open files say, whenever they may have
    /// changed.
    pub(super) fn tell_instructions(&self, cx: &mut Context<Self>) {
        for kind in Kind::ALL.into_iter().chain([Kind::Pdf]) {
            let (own, path) = (self.instructions(kind), self.path(kind));
            self.assistant
                .update(cx, |a, cx| a.document_rules(kind, &own, path, cx));
        }
    }

    pub fn template_place(&self) -> Place {
        Place {
            folder: super::own::folder(&self.prefs),
            base: self.deck.base(),
            given: Vec::new(),
        }
    }

    /// Saves the presentation from `new` from now on, if it still is saved
    /// from `old`.
    pub fn take_design(&mut self, old: &Arc<PptxFile>, new: Arc<PptxFile>) -> bool {
        let same = self.deck.base().is_some_and(|now| Arc::ptr_eq(&now, old));
        if same {
            self.deck.set_base(new);
        }
        same
    }
}
