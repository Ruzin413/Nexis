//! Review comments: writing, answering, resolving, and going from one to the
//! next through the whole presentation.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use ed_model::doc::Emu;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    Comment, CommentAuthor, CommentId, Remark, SlideError, SlideId, slide_char,
};
use ed_text::Shaper;

use crate::editor::SlideEditor;

/// Marks that are on nothing go below each other from the corner.
const STEP: Emu = 304_800;

fn remark(author: &Arc<CommentAuthor>, text: &str) -> Remark {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    Remark {
        id: CommentId::random(),
        author: author.clone(),
        created: now.map_or(0, |d| d.as_millis() as i64),
        text: clean(text),
    }
}

fn clean(text: &str) -> String {
    let text = text.trim().replace("\r\n", "\n");
    text.chars().filter(|c| slide_char(*c)).collect()
}

impl<S: Shaper> SlideEditor<S> {
    /// The comments of the shown slide.
    pub fn comments(&self) -> &[Comment] {
        self.current_slide()
            .and_then(|id| self.presentation().slide(id))
            .map_or(&[], |s| s.comments.as_slice())
    }

    pub fn has_comments(&self) -> bool {
        self.presentation().comments().next().is_some()
    }

    /// Where a new comment goes: the corner of the selected shape, else a
    /// free place at the corner of the slide.
    fn comment_place(&self) -> (Emu, Emu) {
        let shape = self.selected_shapes().first().copied();
        if let Some(t) = shape.and_then(|id| self.transform_of(id)) {
            let right = self.presentation().size.width;
            return ((t.x + t.width).clamp(0, right), t.y.max(0));
        }
        let taken = |at| self.comments().iter().any(|c| c.at == at);
        let mut at = (STEP / 4, STEP / 4);
        while taken(at) {
            at.1 += STEP;
        }
        at
    }

    fn edit_comments(&mut self, label: &str, op: SlideOp) -> Result<(), SlideError> {
        self.end_merge();
        self.edit(label, None, vec![op], |_, v| v.clone())
    }

    /// A comment on the selected shape or the slide. Nothing for blank text.
    pub fn add_comment(
        &mut self,
        author: &Arc<CommentAuthor>,
        text: &str,
    ) -> Result<Option<CommentId>, SlideError> {
        let first = remark(author, text);
        let Some(slide) = self.current_slide().filter(|_| !first.text.is_empty()) else {
            return Ok(None);
        };
        let c = Comment {
            at: self.comment_place(),
            resolved: false,
            replies: Vec::new(),
            first,
        };
        let id = c.id();
        let op = self.presentation().add_comment(slide, c)?;
        self.edit_comments("New comment", op)?;
        Ok(Some(id))
    }

    fn change_comment(
        &mut self,
        label: &str,
        id: CommentId,
        change: impl FnOnce(&mut Comment),
    ) -> Result<(), SlideError> {
        let Some(slide) = self.current_slide() else {
            return Ok(());
        };
        let op = self.presentation().edit_comment(slide, id, change)?;
        self.edit_comments(label, op)
    }

    pub fn answer_comment(
        &mut self,
        id: CommentId,
        author: &Arc<CommentAuthor>,
        text: &str,
    ) -> Result<(), SlideError> {
        let r = remark(author, text);
        if r.text.is_empty() {
            return Ok(());
        }
        // An answer opens a resolved comment again, as in PowerPoint.
        self.change_comment("Reply", id, |c| {
            c.resolved = false;
            c.replies.push(r);
        })
    }

    /// Changes the text of a comment or of one of its replies.
    pub fn rewrite_comment(
        &mut self,
        thread: CommentId,
        id: CommentId,
        text: &str,
    ) -> Result<(), SlideError> {
        let text = clean(text);
        if text.is_empty() {
            return Ok(());
        }
        self.change_comment("Edit comment", thread, |c| {
            if let Some(r) = c.remarks_mut().find(|r| r.id == id) {
                r.text = text;
            }
        })
    }

    pub fn resolve_comment(&mut self, id: CommentId, resolved: bool) -> Result<(), SlideError> {
        let label = if resolved {
            "Resolve comment"
        } else {
            "Reopen comment"
        };
        self.change_comment(label, id, |c| c.resolved = resolved)
    }

    pub fn move_comment(&mut self, id: CommentId, at: (Emu, Emu)) -> Result<(), SlideError> {
        self.change_comment("Move comment", id, |c| c.at = at)
    }

    /// Deletes a comment with its replies, or one reply.
    pub fn delete_comment(&mut self, id: CommentId) -> Result<(), SlideError> {
        let Some(slide) = self.current_slide() else {
            return Ok(());
        };
        let op = self.presentation().delete_comment(slide, id)?;
        self.edit_comments("Delete comment", op)
    }

    /// The comment after `from`, or before it, in the order of the slides,
    /// and around from the end; without `from`, from the shown slide on.
    pub fn next_comment(
        &self,
        from: Option<CommentId>,
        back: bool,
    ) -> Option<(SlideId, CommentId)> {
        let pres = self.presentation();
        let all: Vec<_> = pres.comments().map(|(s, c)| (s, c.id())).collect();
        if all.is_empty() {
            return None;
        }
        let shown = self.current();
        let here = from.and_then(|id| {
            let shown = self.current_slide()?;
            all.iter().position(|c| *c == (shown, id))
        });
        let slide = |s: SlideId| pres.slide_index(s).unwrap_or(0);
        let last = all.len() - 1;
        let to = match (here, back) {
            (Some(i), false) => (i + 1) % all.len(),
            (Some(i), true) => i.checked_sub(1).unwrap_or(last),
            (None, false) => all.iter().position(|c| slide(c.0) >= shown).unwrap_or(0),
            (None, true) => all
                .iter()
                .rposition(|c| slide(c.0) <= shown)
                .unwrap_or(last),
        };
        Some(all[to])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_text::FakeShaper;

    #[test]
    fn comments_are_walked_through_and_undone() {
        // Four slides without comments.
        let data = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../pptx/tests/data/powerpoint.pptx"
        );
        let pres = ed_pptx::open(&std::fs::read(data).unwrap()).unwrap().0;
        let mut e = SlideEditor::new(FakeShaper, pres);
        let ann = Arc::new(CommentAuthor::new("Ann"));
        assert_eq!(e.next_comment(None, false), None);
        assert_eq!(e.add_comment(&ann, "  \n ").unwrap(), None);
        let a = e.add_comment(&ann, "one").unwrap().unwrap();
        let b = e.add_comment(&ann, "two").unwrap().unwrap();
        assert_ne!(e.comments()[0].at, e.comments()[1].at);
        e.go_to(2);
        let c = e.add_comment(&ann, "three").unwrap().unwrap();
        let next = |e: &SlideEditor<FakeShaper>, from, back| e.next_comment(from, back).unwrap().1;
        assert_eq!(next(&e, None, false), c);
        assert_eq!(next(&e, Some(c), false), a);
        assert_eq!(next(&e, Some(c), true), b);
        e.go_to(1);
        assert_eq!(next(&e, None, false), c);
        assert_eq!(next(&e, None, true), b);

        e.go_to(0);
        e.resolve_comment(a, true).unwrap();
        assert!(e.comments()[0].resolved);
        e.answer_comment(a, &ann, "but").unwrap();
        assert!(!e.comments()[0].resolved);
        let reply = e.comments()[0].replies[0].id;
        e.rewrite_comment(a, reply, "और").unwrap();
        assert_eq!(e.comments()[0].replies[0].text, "और");
        e.delete_comment(a).unwrap();
        assert_eq!(e.comments().len(), 1);
        e.undo();
        assert_eq!(e.comments()[0].replies[0].text, "और");
        for _ in 0..6 {
            e.undo();
        }
        assert!(!e.has_comments());
    }
}
