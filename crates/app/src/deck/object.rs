//! What the tabs that come with a selected shape, picture, table, diagram or
//! chart show.

use ed_ui::actions::{SlideObject, SlideObjectState};

use super::SlidesView;

impl SlidesView {
    pub(super) fn object_state(&self) -> SlideObjectState {
        let e = &self.editor;
        let one = e.selected_shapes().len() == 1;
        let kind = if e.current_table().is_some() {
            Some(SlideObject::Table)
        } else if e.selected_clip().is_some() {
            Some(SlideObject::Clip)
        } else if e.selected_picture().is_some() {
            Some(SlideObject::Picture)
        } else if one && e.selected_chart().is_some() {
            Some(SlideObject::Chart)
        } else if e.diagram().is_some() {
            Some(SlideObject::Diagram)
        } else if !e.selected_shapes().is_empty() || e.editing_text().is_some() {
            Some(SlideObject::Shape)
        } else {
            None
        };
        SlideObjectState {
            kind,
            opened: self.object_opened,
        }
    }

    /// Something was put on the slide: the ribbon goes to its tab.
    pub(super) fn open_object_tab(&mut self) {
        self.object_opened += 1;
    }
}
