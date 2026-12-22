//! What the View tab does: how the document is shown.

use ed_ui::actions::ViewCommand;
use gpui::{Context, Window};

use super::{Doc, DocumentView};

pub(super) const MIN_ZOOM: f32 = 0.2;
pub(super) const MAX_ZOOM: f32 = 5.0;

impl DocumentView {
    pub(super) fn view_command(
        &mut self,
        command: ViewCommand,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            ViewCommand::Zoom(percent) => self.set_zoom(f32::from(percent) / 100.0, None, cx),
        }
    }

    /// Shows the page at `zoom` times its size; the text at `y` below the
    /// top of the view, or else its top, stays where it is.
    pub(super) fn set_zoom(&mut self, zoom: f32, y: Option<f32>, cx: &mut Context<Self>) {
        let new = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let (old, height) = (self.zoom, self.viewport.1);
        if let Doc::Word(e) = &mut self.doc
            && new != old
        {
            let y = y.unwrap_or(0.0);
            self.zoom = new;
            e.set_viewport(height / new);
            e.scroll_by(y / old - y / new);
            cx.notify();
        }
    }
}
