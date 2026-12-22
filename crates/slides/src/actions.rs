//! What a click on a shape does in the slide show.

use ed_model::slide_ops::SlideOp;
use ed_model::slides::{ShapeLink, SlideError};
use ed_text::Shaper;

use crate::editor::SlideEditor;

impl<S: Shaper> SlideEditor<S> {
    /// The action of the first selected shape.
    pub fn action(&self) -> Option<ShapeLink> {
        let slide = self.current_slide()?;
        let shape = *self.selected_shapes().first()?;
        self.presentation().shape(slide, shape)?.link.clone()
    }

    /// Gives the selected shapes an action, or takes it off.
    pub fn set_action(&mut self, link: Option<ShapeLink>) -> Result<(), SlideError> {
        let Some(slide) = self.current_slide() else {
            return Ok(());
        };
        let ids = self.selected_shapes().iter();
        let ops = ids.map(|id| SlideOp::SetLink {
            slide,
            shape: *id,
            link: link.clone(),
        });
        let ops = ops.collect();
        self.end_merge();
        self.edit("Action", None, ops, |_, v| v.clone())
    }
}
