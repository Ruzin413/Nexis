//! Slides from another presentation.

use super::*;
use crate::slide_ops::SlideOp;

impl Presentation {
    /// Its masters, layouts and media, with no slides. Ids given out there
    /// are free here too, as long as this one gives out none itself.
    pub fn without_slides(&self) -> Presentation {
        Presentation {
            size: self.size,
            masters: self.masters.clone(),
            layouts: self.layouts.clone(),
            layout_backgrounds: self.layout_backgrounds.clone(),
            default_text: self.default_text.clone(),
            media: self.media.clone(),
            next_id: self.next_id,
            ..Presentation::default()
        }
    }

    /// The layout of a master that is most like this one: of the same name,
    /// else of the same kind, else the one for a title and content.
    pub fn layout_like(&self, like: &Layout, master: MasterId) -> Option<LayoutId> {
        let own = &self.masters.get(&master)?.layouts;
        let find = |test: &dyn Fn(&Layout) -> bool| {
            let mut all = own.iter().copied();
            all.find(|id| self.layouts.get(id).is_some_and(test))
        };
        let name = like.name.to_lowercase();
        find(&|l| l.name.to_lowercase() == name)
            .or_else(|| find(&|l| l.kind.is_some() && l.kind == like.kind))
            .or_else(|| find(&|l| l.kind.as_deref() == Some("obj")))
            .or_else(|| own.first().copied())
    }

    /// Gives a slide a layout of another master. When that has a place for
    /// each of its placeholders, nothing else changes.
    pub fn move_to_layout(&mut self, slide: SlideId, layout: LayoutId) -> Result<(), SlideError> {
        for op in &self.moving_ops(slide, layout)? {
            crate::history::Document::apply(self, op)?;
        }
        Ok(())
    }

    /// The operations that do this.
    pub fn moving_ops(
        &mut self,
        slide: SlideId,
        layout: LayoutId,
    ) -> Result<Vec<SlideOp>, SlideError> {
        let s = self.slide(slide).ok_or(SlideError::NoSlide(slide))?;
        let to = self.layouts.get(&layout);
        let to = to.ok_or(SlideError::NoLayout(layout))?;
        let known = |p: &Placeholder| {
            let mut all = to.shapes.iter().filter_map(|s| s.placeholder.as_ref());
            all.any(|q| q == p)
        };
        let mut placeholders = s.shapes.iter().filter_map(|s| s.placeholder.as_ref());
        if placeholders.all(known) {
            Ok(vec![SlideOp::SetLayout { slide, layout }])
        } else {
            self.layout_ops(slide, layout)
        }
    }
}

/// The comments of a slide taken elsewhere: the same with ids of their own.
pub fn renewed_comments(comments: &[Comment]) -> Vec<Comment> {
    let mut all = comments.to_vec();
    for r in all.iter_mut().flat_map(Comment::remarks_mut) {
        r.id = CommentId::random();
    }
    all
}
