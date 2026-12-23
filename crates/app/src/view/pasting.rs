//! Paste in Word: what was copied here, or what another program gave, in its
//! own look, in the one of the place, or only its words.

use ed_editor::rich::PasteLook;
use ed_ui::actions::{Paste, PasteOurs, PasteText, PasteTheirs};
use gpui::{Context, Window};

use super::{DocumentView, Edit, normalize_newlines};
use crate::copied;

#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    Theirs,
    Ours,
    Text,
}

impl DocumentView {
    pub(super) fn paste(&mut self, _: &Paste, w: &mut Window, cx: &mut Context<Self>) {
        self.paste_as(How::Theirs, w, cx);
    }

    pub(super) fn paste_ours(&mut self, _: &PasteOurs, w: &mut Window, cx: &mut Context<Self>) {
        self.paste_as(How::Ours, w, cx);
    }

    pub(super) fn paste_theirs(&mut self, _: &PasteTheirs, w: &mut Window, cx: &mut Context<Self>) {
        self.paste_as(How::Theirs, w, cx);
    }

    pub(super) fn paste_text(&mut self, _: &PasteText, w: &mut Window, cx: &mut Context<Self>) {
        self.paste_as(How::Text, w, cx);
    }

    fn paste_as(&mut self, how: How, w: &mut Window, cx: &mut Context<Self>) {
        let Some(there) = ed_ui::clipboard::read_all(cx) else {
            return;
        };
        if how != How::Text && self.word().is_some() && self.paste_look(&there, how, w, cx) {
            return;
        }
        let Some(text) = there.item.text() else {
            return;
        };
        let text = normalize_newlines(&text);
        if !self.word_edit(w, cx, |e| e.insert_text(&text, "Paste")) {
            self.apply(Edit::Insert(text), "Paste", None, w, cx);
        }
    }

    /// Pastes with a look, or pictures. False when there are only words.
    fn paste_look(
        &mut self,
        there: &ed_ui::clipboard::Copied,
        how: How,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let number = ed_ui::clipboard::ours(there);
        let clip = self.clip.as_ref().filter(|c| Some(c.0) == number);
        let clip = clip.map(|c| c.1.clone());
        if how == How::Theirs
            && let Some(clip) = clip
        {
            return self.word_edit(w, cx, |e| e.paste_clip(&clip));
        }
        let own = clip.and_then(|clip| Some(self.word()?.content_of(&clip)));
        if own.is_none() && copied::is_picture(there) && self.paste_pictures(&there.item, w, cx) {
            return true;
        }
        let content = own.or_else(|| copied::content(there));
        let look = match how {
            How::Ours => PasteLook::Ours,
            _ => PasteLook::Theirs,
        };
        let Some(content) = content else { return false };
        let mut done = false;
        self.word_edit(w, cx, |e| done = e.paste_content(&content, look));
        done
    }
}
