//! Shift+F7: other words for the one at the caret, beside the slide.

use std::rc::Rc;

use ed_ui::actions::SlideReviewCommand;
use gpui::{App, Context, Entity, KeyBinding, Window, actions};

use super::{CONTEXT, SlidesView};
use crate::view::spell_synonyms::{self, WordPlace};

actions!(slides_thesaurus, [OtherWords]);

pub(super) fn key_bindings() -> Vec<KeyBinding> {
    vec![KeyBinding::new("shift-f7", OtherWords, Some(CONTEXT))]
}

impl WordPlace for Entity<SlidesView> {
    fn can_edit(&self, cx: &App) -> bool {
        self.read(cx).editor.editing_text().is_some()
    }

    fn put(&self, with: &str, known: &[String], window: &mut Window, cx: &mut App) {
        self.update(cx, |v, cx| {
            let r = v.editor.put_word(with, known);
            v.report(r, window, cx);
            window.focus(&v.focus, cx);
        });
    }
}

impl SlidesView {
    pub(super) fn other_words(&mut self, _: &OtherWords, w: &mut Window, cx: &mut Context<Self>) {
        self.review_command(SlideReviewCommand::Thesaurus, w, cx);
    }

    pub(super) fn open_thesaurus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let word = self.editor.word_here().unwrap_or_default();
        let place = Rc::new(cx.entity());
        self.synonyms = spell_synonyms::open(&self.synonyms, word, place, window, cx);
    }
}
