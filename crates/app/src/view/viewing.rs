//! What the View tab does: how the document is shown.

use ed_ui::actions::{PageFit, ViewCommand};
use gpui::{Context, Window};

use super::{Doc, DocumentView, PAGE_GAP, SCROLLBAR_WIDTH};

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
            ViewCommand::Fit(fit) => self.fit_page(fit, cx),
            ViewCommand::Navigation => self.toggle_navigation(cx),
            ViewCommand::Grid => {
                if let Some(e) = self.word_mut() {
                    e.show_grid(!e.grid_shown());
                }
                cx.notify();
            }
            ViewCommand::Ruler => self.toggle_ruler(cx),
        }
    }

    /// Shows the caret's page as large as the window has room for.
    fn fit_page(&mut self, fit: PageFit, cx: &mut Context<Self>) {
        let free = self.bounds.size.width.as_f32() - SCROLLBAR_WIDTH - 2.0 * PAGE_GAP;
        let height = self.viewport.1;
        let Some(e) = self.word_mut() else { return };
        let page = e.page_info().0 - 1;
        let Some(page) = e.page_list().get(page).copied() else {
            return;
        };
        let wide = free / page.width;
        let zoom = match fit {
            PageFit::Width => wide,
            PageFit::Page => wide.min(height / (page.height + 2.0 * PAGE_GAP)),
        };
        self.set_zoom(zoom, None, cx);
        if fit == PageFit::Page
            && let Some(e) = self.word_mut()
        {
            let top = page.y - f64::from(PAGE_GAP) - e.scroll_offset();
            e.scroll_by(top as f32);
        }
        self.pan = 0.0;
        cx.notify();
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
