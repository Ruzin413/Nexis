//! Paste in Word: what was copied here, or what another program gave, in its
//! own look, in the one of the place, or only its words.

use std::sync::Arc;

use ed_editor::rich::{Clip, PasteLook};
use ed_model::doc::Doc;
use ed_ui::actions::{Paste, PasteOurs, PasteText, PasteTheirs};
use gpui::{Context, Window};

use super::{DocumentView, Edit, normalize_newlines};
use crate::copied;

/// What was copied last.
pub(super) struct Kept {
    /// Of the copy.
    pub number: u64,
    /// Of the document it is from.
    pub doc: u64,
    pub clip: Clip,
    /// The same with all that it needs in another document.
    pub part: Option<Arc<Doc>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    Theirs,
    Ours,
    Text,
}

/// What another window of Nexis copied, with all that belongs to it.
fn other_window(there: &ed_ui::clipboard::Copied) -> Option<Arc<Doc>> {
    let bytes = copied::left(there, "docx")?;
    ed_docx::open(&bytes).ok().map(|d| Arc::new(d.0))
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
        let kept = self.clip.as_ref().filter(|c| Some(c.number) == number);
        let same = kept.is_some_and(|k| k.doc == self.doc_number);
        // Notes and the text of shapes are there once: a second one of them
        // comes the way that text of another document does.
        let part = match kept {
            Some(k) => {
                let part = k.part.clone();
                part.filter(|p| !same || ed_editor::rich::has_stories(p))
            }
            None => other_window(there),
        };
        if how == How::Theirs {
            let mut done = false;
            if let Some(part) = &part {
                self.word_edit(w, cx, |e| done = e.paste_along(part, same));
            } else if let Some(clip) = kept.filter(|_| same).map(|k| k.clip.clone()) {
                return self.word_edit(w, cx, |e| e.paste_clip(&clip));
            }
            if done {
                return true;
            }
        }
        let kept = self
            .clip
            .as_ref()
            .filter(|c| Some(c.number) == number && same);
        let own = match (&part, kept) {
            (Some(part), _) => Some(ed_editor::rich::content_of_part(part)),
            (None, Some(k)) => self.word().map(|e| e.content_of(&k.clip)),
            _ => None,
        };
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
