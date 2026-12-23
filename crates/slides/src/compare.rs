//! Takes single differences of another version into the presentation.

use ed_model::slide_ops::SlideOp;
use ed_model::slides::{ChangeKind, Presentation, ShapeChange, SlideError, SlideId, slide_before};
use ed_text::Shaper;

use crate::editor::{SlideEditor, View};

impl<S: Shaper> SlideEditor<S> {
    /// Takes these differences of one slide as one undo step. The shapes
    /// they are about are selected then.
    pub fn take_changes(
        &mut self,
        theirs: &Presentation,
        slides: (SlideId, SlideId),
        changes: &[ShapeChange],
    ) -> Result<(), SlideError> {
        let mut ops = Vec::new();
        // Each is made for the slide as the ones before leave it.
        let mut work = self.deck.pres.clone();
        for c in changes {
            for op in work.take_change(theirs, slides, c) {
                ed_model::history::Document::apply(&mut work, &op)?;
                ops.push(op);
            }
        }
        self.deck.pres.media.append(&mut work.media);
        let mut shapes = Vec::new();
        for op in &ops {
            match op {
                SlideOp::InsertShape { shape, .. } => shapes.push(shape.id),
                SlideOp::SetTransform { shape, .. } => shapes.push(*shape),
                SlideOp::SetText { loc, .. } => shapes.push(loc.shape),
                _ => {}
            }
        }
        shapes.sort_unstable();
        shapes.dedup();
        self.end_merge();
        let on = slides.0;
        self.edit("Accept Change", None, ops, move |_, _| View {
            slide: Some(on),
            shapes,
            ..View::default()
        })
    }

    /// Puts a slide where the other version has it.
    pub fn take_place(
        &mut self,
        theirs: &Presentation,
        (ours_id, theirs_id): (SlideId, SlideId),
    ) -> Result<(), SlideError> {
        let pres = &self.deck.pres;
        let now = pres.slide_index(ours_id);
        let now = now.ok_or(SlideError::NoSlide(ours_id))?;
        let before = slide_before(pres, theirs, theirs_id).and_then(|id| pres.slide_index(id));
        let index = match before {
            Some(i) if i < now => i + 1,
            Some(i) => i,
            None => 0,
        };
        if index == now {
            return Ok(());
        }
        let op = pres.move_slide_op(ours_id, index)?;
        self.end_merge();
        self.edit("Move slide", None, vec![op], move |_, _| View {
            slide: Some(ours_id),
            ..View::default()
        })
    }

    /// Selects what a difference is about.
    pub fn show_change(&mut self, slide: SlideId, change: &ShapeChange) {
        if self.deck.pres.slide(slide).is_none() {
            return;
        }
        self.deck.view = View {
            slide: Some(slide),
            shapes: change
                .ours
                .filter(|_| change.kind != ChangeKind::Notes)
                .into_iter()
                .collect(),
            ..View::default()
        };
        self.repair_view();
        self.reset_typing();
    }
}
