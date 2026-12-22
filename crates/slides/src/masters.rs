//! The editor's commands for the layout of slides.

use ed_model::slides::{LayoutId, SlideError, SlideId};
use ed_text::Shaper;

use crate::editor::{SlideEditor, View};

impl<S: Shaper> SlideEditor<S> {
    /// The layout of the shown slide.
    pub fn layout(&self) -> Option<LayoutId> {
        let id = self.current_slide()?;
        Some(self.presentation().slide(id)?.layout)
    }

    /// Gives slides another layout, or the same once more: what their
    /// placeholders hold goes to its places.
    pub fn set_layout(&mut self, slides: &[SlideId], to: LayoutId) -> Result<(), SlideError> {
        let mut ops = Vec::new();
        for id in slides {
            ops.extend(self.deck.pres.layout_ops(*id, to)?);
        }
        self.edit_layout("Layout", ops)
    }

    /// Puts the placeholders of slides back as their layouts have them.
    pub fn reset_slides(&mut self, slides: &[SlideId]) -> Result<(), SlideError> {
        let mut ops = Vec::new();
        for id in slides {
            ops.extend(self.deck.pres.reset_ops(*id)?);
        }
        self.edit_layout("Reset slide", ops)
    }

    fn edit_layout(
        &mut self,
        label: &str,
        ops: Vec<ed_model::slide_ops::SlideOp>,
    ) -> Result<(), SlideError> {
        self.end_merge();
        self.edit(label, None, ops, |_, v| View {
            slide: v.slide,
            ..View::default()
        })
    }
}
