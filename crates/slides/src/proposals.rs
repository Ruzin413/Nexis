//! A second editor that shows a presentation with proposals in it, and
//! follows what is edited in the first one beside them.

use ed_model::slide_ops::{SlideOp, SlideTarget};
use ed_model::suggest::Inspect;
use ed_text::Shaper;

use crate::editor::{SlideEditor, View};

impl<S: Shaper> SlideEditor<S> {
    /// Whether to keep what is done from now on, for [`Self::take_ops`].
    pub fn keep_ops(&mut self, on: bool) {
        self.deck.ops = on.then(Vec::new);
    }

    /// What was done since the last time.
    pub fn take_ops(&mut self) -> Vec<SlideOp> {
        let ops = self.deck.ops.as_mut();
        ops.map(std::mem::take).unwrap_or_default()
    }

    /// Does what was done in the first editor. False when it meets a target
    /// that `proposed` knows, or cannot be done here: then this one is of
    /// no use any more.
    pub fn follow_ops(
        &mut self,
        ops: Vec<SlideOp>,
        proposed: impl Fn(&SlideTarget) -> bool,
    ) -> bool {
        for op in ops {
            let targets = self.presentation().targets(&op);
            if targets.iter().any(&proposed) {
                return false;
            }
            if self
                .edit("", None, vec![op], |_, view| view.clone())
                .is_err()
            {
                return false;
            }
        }
        true
    }

    /// Shows the slide and the selection of the first editor, with what is
    /// being composed there.
    pub fn show_like(&mut self, view: View, other: &Self) {
        self.deck.view = view;
        self.composition = match self.deck.view.text {
            Some(_) => other.composition.clone(),
            None => None,
        };
        self.repair_view();
    }
}

#[cfg(test)]
mod tests {
    use ed_model::slides::{Presentation, TextBody, TextLoc};
    use ed_text::FakeShaper;

    use super::*;

    #[test]
    fn a_second_editor_follows_beside_what_is_proposed() {
        let pres = ed_pptx::blank().unwrap().0;
        let mut first = SlideEditor::new(FakeShaper, pres.clone());
        let mut second = SlideEditor::new(FakeShaper, pres);
        let slide = first.current_slide().unwrap();
        let shapes: Vec<_> = first
            .presentation()
            .slide(slide)
            .unwrap()
            .shapes
            .iter()
            .map(|s| s.id)
            .collect();
        let write = |shape, text: &str| SlideOp::SetText {
            loc: TextLoc::shape(slide, shape),
            body: Some(Box::new(TextBody::plain(text))),
        };
        first.keep_ops(true);
        let one = vec![write(shapes[0], "नमस्ते")];
        first.edit("Type", None, one, |_, v| v.clone()).unwrap();
        let proposed = |t: &SlideTarget| *t == SlideTarget::Shape(slide, shapes[1]);
        assert!(second.follow_ops(first.take_ops(), proposed));
        let same = |a: &Presentation, b: &Presentation| {
            assert_eq!(a.slide(slide), b.slide(slide));
        };
        same(first.presentation(), second.presentation());
        // Undo is followed as well, a proposed shape is not touched.
        assert!(first.undo());
        assert!(second.follow_ops(first.take_ops(), proposed));
        same(first.presentation(), second.presentation());
        let two = vec![write(shapes[1], "x")];
        first.edit("Type", None, two, |_, v| v.clone()).unwrap();
        assert!(!second.follow_ops(first.take_ops(), proposed));
    }
}
