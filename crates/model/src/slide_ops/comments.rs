//! Operations on the comments of a slide. Each gives the slide its new list
//! of comments, which are few, so one operation does for all of them.

use super::SlideOp;
use crate::slides::*;

impl Presentation {
    fn change_comments(
        &self,
        slide: SlideId,
        change: impl FnOnce(&mut Vec<Comment>),
    ) -> Result<SlideOp, SlideError> {
        let s = self.slide(slide).ok_or(SlideError::NoSlide(slide))?;
        let mut comments = s.comments.clone();
        change(&mut comments);
        Ok(SlideOp::SetComments { slide, comments })
    }

    pub fn add_comment(&self, slide: SlideId, c: Comment) -> Result<SlideOp, SlideError> {
        self.change_comments(slide, |all| all.push(c))
    }

    /// Changes one comment; nothing happens to the others.
    pub fn edit_comment(
        &self,
        slide: SlideId,
        id: CommentId,
        change: impl FnOnce(&mut Comment),
    ) -> Result<SlideOp, SlideError> {
        self.change_comments(slide, |all| {
            if let Some(c) = all.iter_mut().find(|c| c.id() == id) {
                change(c);
            }
        })
    }

    /// Deletes a comment with its replies, or one reply.
    pub fn delete_comment(&self, slide: SlideId, id: CommentId) -> Result<SlideOp, SlideError> {
        self.change_comments(slide, |all| {
            all.retain(|c| c.id() != id);
            for c in all {
                c.replies.retain(|r| r.id != id);
            }
        })
    }
}

/// The comments of a copied slide: the same with ids of their own.
pub(super) fn renew_ids(comments: &mut [Comment]) {
    for r in comments.iter_mut().flat_map(Comment::remarks_mut) {
        r.id = CommentId::random();
    }
}

/// The first character that cannot be in a file.
pub(super) fn bad_char(comments: &[Comment]) -> Option<char> {
    let texts = comments.iter().flat_map(Comment::remarks);
    let mut chars = texts.flat_map(|r| {
        let a = &r.author;
        let author = [&a.name, &a.initials, &a.user, &a.provider];
        author
            .into_iter()
            .flat_map(|t| t.chars())
            .chain(r.text.chars())
    });
    chars.find(|c| !slide_char(*c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::Theme;
    use crate::history::Document;
    use std::sync::Arc;

    fn remark(text: &str) -> Remark {
        Remark {
            id: CommentId::random(),
            author: Arc::new(CommentAuthor::new("Asha Rai")),
            created: 1_797_941_375_531,
            text: text.into(),
        }
    }

    fn deck() -> (Presentation, SlideId) {
        let mut p = Presentation::new(SlideSize::WIDESCREEN);
        let master = p.add_master(Master::new(Theme::default()));
        let layout = Layout {
            name: "Blank".into(),
            kind: None,
            master,
            background: Background::Inherit,
            shapes: Vec::new(),
            show_master_shapes: true,
            color_map: None,
            source: None,
        };
        let layout = p.add_layout(layout).unwrap();
        let slide = p.push_slide(Slide::new(layout)).unwrap();
        (p, slide)
    }

    #[test]
    fn comments_come_change_and_go() {
        let (mut p, slide) = deck();
        let before = p.clone();
        let c = Comment {
            first: remark("शीर्षक हेर्नुहोस्"),
            at: (10, 20),
            resolved: false,
            replies: Vec::new(),
        };
        let id = c.id();
        let mut back = Vec::new();
        let mut run = |p: &mut Presentation, op: SlideOp| back.push(p.apply(&op).unwrap());
        let op = p.add_comment(slide, c.clone()).unwrap();
        run(&mut p, op);
        let answer = remark("Done");
        let answer_id = answer.id;
        let op = p.edit_comment(slide, id, |c| c.replies.push(answer));
        run(&mut p, op.unwrap());
        let op = p.edit_comment(slide, id, |c| c.resolved = true);
        run(&mut p, op.unwrap());
        let now = p.slide(slide).unwrap().comment(id).unwrap();
        assert!(now.resolved);
        assert_eq!(now.replies[0].text, "Done");
        assert_eq!(p.comments().count(), 1);

        // A copy of the slide has the same comments under other ids.
        let copy = p.duplicate_slide(slide).unwrap();
        let SlideOp::InsertSlide { id: copied, .. } = copy else {
            panic!("a copy is inserted");
        };
        run(&mut p, copy);
        let there = &p.slide(copied).unwrap().comments[0];
        assert_eq!(there.first.text, c.first.text);
        assert_ne!(there.id(), id);

        let op = p.delete_comment(slide, answer_id).unwrap();
        run(&mut p, op);
        assert!(p.slide(slide).unwrap().comments[0].replies.is_empty());
        let op = p.delete_comment(slide, id).unwrap();
        run(&mut p, op);
        assert!(p.slide(slide).unwrap().comments.is_empty());
        for op in back.iter().rev() {
            p.apply(op).unwrap();
        }
        assert_eq!(p, before);
    }

    #[test]
    fn what_a_file_cannot_hold_is_refused() {
        let (mut p, slide) = deck();
        let c = Comment {
            first: remark("a\u{1}b"),
            at: (0, 0),
            resolved: false,
            replies: Vec::new(),
        };
        let op = p.add_comment(slide, c).unwrap();
        assert_eq!(p.apply(&op), Err(SlideError::BadChar('\u{1}')));
    }
}
