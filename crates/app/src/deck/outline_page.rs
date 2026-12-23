//! The Notes Page view: a sheet with the slide in its upper half and the
//! notes below it, as it is printed.

use ed_render::{Color, Item, Point, Rect};
use gpui::{Context, Div, Focusable, MouseButton, Window, div, prelude::*, px as gpx, rgb};

use super::panes::NOTES;
use super::{Geometry, Layers, MARGIN, SlidesView, edge_color};

const PAPER: Color = Color(0xFFFFFFFF);
/// Of the width and height of the sheet, as the notes master of a new
/// presentation has it: 7.5 by 10 inches, with the slide and the notes 6
/// inches wide.
const SIDE: f32 = 0.1;
const SLIDE_TOP: f32 = 0.125;
const SLIDE_HEIGHT: f32 = 0.3375;
const NOTES_TOP: f32 = 0.481;
const NOTES_HEIGHT: f32 = 0.394;

/// The sheet in the middle of what is seen.
pub(super) fn sheet(canvas: Rect) -> Rect {
    let room = |v: f32| (v - 2.0 * MARGIN).max(10.0);
    let h = room(canvas.h).min(room(canvas.w) * 4.0 / 3.0);
    let w = h * 0.75;
    Rect::new(
        canvas.x + (canvas.w - w) / 2.0,
        canvas.y + (canvas.h - h) / 2.0,
        w,
        h,
    )
}

/// Where a slide of this size is on the sheet.
pub(super) fn on_sheet(sheet: Rect, slide_w: f32, slide_h: f32) -> Rect {
    let w = sheet.w * (1.0 - 2.0 * SIDE);
    let h = sheet.h * SLIDE_HEIGHT;
    let scale = (w / slide_w.max(1.0)).min(h / slide_h.max(1.0));
    let (sw, sh) = (slide_w * scale, slide_h * scale);
    Rect::new(
        sheet.x + (sheet.w - sw) / 2.0,
        sheet.y + sheet.h * SLIDE_TOP,
        sw,
        sh,
    )
}

fn notes_on(sheet: Rect) -> Rect {
    Rect::new(
        sheet.x + sheet.w * SIDE,
        sheet.y + sheet.h * NOTES_TOP,
        sheet.w * (1.0 - 2.0 * SIDE),
        sheet.h * NOTES_HEIGHT,
    )
}

fn frame(r: Rect, color: Color) -> Vec<Item> {
    let around = Rect::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0);
    let fill = |rect, color| Item::Rect { rect, color };
    vec![fill(around, color), fill(r, PAPER)]
}

impl SlidesView {
    pub(super) fn toggle_notes_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sorter.is_some() {
            self.toggle_sorter();
        }
        self.zoom.page = !self.zoom.page;
        if self.zoom.page && self.notes.is_none() {
            self.toggle_notes(window, cx);
            // They are not shown below the slide when the view ends.
            self.notes_for_page = true;
        } else if !self.zoom.page && std::mem::take(&mut self.notes_for_page) {
            self.notes = None;
        }
        self.leave_page_text();
        let focus = self.notes.as_ref().filter(|_| self.zoom.page);
        match focus {
            Some(n) => window.focus(&n.text.focus_handle(cx), cx),
            None => window.focus(&self.focus, cx),
        }
    }

    /// Nothing on the slide itself is edited in this view.
    fn leave_page_text(&mut self) {
        self.editor.select_shapes(Vec::new());
        self.inserting = None;
        self.cropping = false;
    }

    fn notes_place(&self) -> Option<Rect> {
        let (w, h) = self.editor.slide_size();
        let g = self.geometry?;
        let g = Geometry::zoomed(g.width, g.height, w, h, &self.zoom);
        Some(notes_on(g.sheet?))
    }

    pub(super) fn page_notes_height(&self) -> Option<f32> {
        self.notes_place().map(|r| (r.h - 8.0).max(20.0))
    }

    pub(super) fn page_layers(&mut self, g: &Geometry, layers: &mut Layers) -> bool {
        let Some(sheet) = g.sheet else {
            return false;
        };
        layers.open().extend(frame(sheet, edge_color()));
        if self.editor.slide_count() == 0 {
            return true;
        }
        layers.open().extend(frame(g.slide, edge_color()));
        let at = Point::new(g.slide.x, g.slide.y);
        let cur = self.editor.current();
        let list = self.editor.slide_list(cur, g.scale, at, false);
        layers.clipped(g.slide, list);
        layers.open().extend(frame(notes_on(sheet), edge_color()));
        true
    }

    /// A double click on the slide goes back to it, as in PowerPoint.
    pub(super) fn page_down(
        &mut self,
        g: &Geometry,
        at: Point,
        clicks: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if clicks == 2 && g.slide.contains(at) {
            self.toggle_notes_page(window, cx);
        }
        self.changed(window, cx);
    }

    /// The notes, over the place the page has for them.
    pub(super) fn render_page_notes(&self, cx: &mut Context<Self>) -> Option<Div> {
        let n = self.notes.as_ref()?;
        let r = self.notes_place()?;
        Some(
            div()
                .key_context(NOTES)
                .on_action(cx.listener(Self::undo))
                .on_action(cx.listener(Self::redo))
                .on_mouse_down(MouseButton::Left, cx.listener(Self::focus_notes))
                .on_mouse_down(MouseButton::Right, cx.listener(Self::notes_menu))
                .absolute()
                .left(gpx(r.x))
                .top(gpx(r.y))
                .w(gpx(r.w))
                .h(gpx(r.h))
                .px_2()
                .py_1()
                .overflow_hidden()
                .text_color(rgb(0x000000))
                .child(n.text.clone()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PowerPoint's page for a wide slide: 7.5 by 10 inches, the slide 6 by
    /// 3.375 inches at 0.75 and 1.25, the notes at 4.81 inches.
    #[test]
    fn slide_and_notes_are_where_powerpoint_has_them() {
        let s = sheet(Rect::new(0.0, 0.0, 2000.0, 1000.0 + 2.0 * MARGIN));
        assert_eq!((s.w, s.h), (750.0, 1000.0));
        let slide = on_sheet(s, 1280.0, 720.0);
        assert!((slide.w - 600.0).abs() < 0.5 && (slide.h - 337.5).abs() < 0.5);
        assert!((slide.y - s.y - 125.0).abs() < 1.0, "{slide:?}");
        assert!((notes_on(s).y - s.y - 481.0).abs() < 1.0);
    }
}
