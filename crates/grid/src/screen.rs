//! How large the sheet is shown.

use ed_model::sheet::{MAX_ZOOM, MIN_ZOOM};
use gpui::{Bounds, Context, Pixels, Point, Window};

use crate::book::Book;
use crate::view::SheetView;

impl Book {
    /// Percent.
    pub fn zoom(&self, sheet: usize) -> u16 {
        self.sheet(sheet).map_or(100, |s| s.screen.zoom)
    }

    /// Kept with the file, but no step to undo.
    pub fn set_zoom(&mut self, sheet: usize, percent: u16) {
        if let Some(screen) = self.screen_mut(sheet) {
            screen.zoom = percent.clamp(MIN_ZOOM, MAX_ZOOM);
        }
    }
}

/// The next step of a zoom in percent: tens, as the wheel has them.
fn step(now: u16, larger: bool) -> u16 {
    let next = match larger {
        true => now / 10 * 10 + 10,
        false => now.div_ceil(10) * 10 - 10,
    };
    next.clamp(MIN_ZOOM, MAX_ZOOM)
}

/// The largest zoom at which something `size` large now, at `zoom`, fits
/// into `room`.
fn fitting(zoom: f32, size: (f32, f32), room: (f32, f32)) -> u16 {
    let by = (room.0 / size.0.max(1.0)).min(room.1 / size.1.max(1.0));
    (zoom * by * 100.0)
        .floor()
        .clamp(f32::from(MIN_ZOOM), f32::from(MAX_ZOOM)) as u16
}

impl SheetView {
    /// How large the cells show, 1.0 is 100%. On paper they are as small as
    /// the page has them.
    pub fn zoom(&self) -> f32 {
        self.own_zoom() * self.paper_scale().unwrap_or(1.0)
    }

    /// The zoom that was chosen.
    pub(crate) fn own_zoom(&self) -> f32 {
        f32::from(self.book.zoom(self.sheet)) / 100.0
    }

    pub fn set_zoom(&mut self, percent: u16, cx: &mut Context<Self>) {
        self.book.set_zoom(self.sheet, percent);
        self.scroll_to(self.sel.active);
        self.done(cx);
    }

    /// One step larger or smaller.
    pub fn zoom_step(&mut self, larger: bool, cx: &mut Context<Self>) {
        self.set_zoom(step(self.book.zoom(self.sheet), larger), cx);
    }

    /// The wheel with Ctrl: the cell under the mouse stays there.
    pub(crate) fn zoom_wheel(
        &mut self,
        larger: bool,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.book.zoom(self.sheet);
        let new = step(now, larger);
        if new == now {
            return;
        }
        if self.on_paper() {
            self.zoom_paper(new, at);
            return self.done(cx);
        }
        let under = self.layout.as_ref().map(|l| {
            let local = at - l.bounds.origin;
            let (x, y) = (f32::from(local.x), f32::from(local.y));
            // Both counted from the part that scrolls.
            let from = |v: f32, head: f32, split: f32, bar: f32| match bar > 0.0 && v >= split {
                true => v - split - bar,
                false => v - head,
            };
            let y_in = from(y, l.header_h, l.split.1, l.bar.1);
            let x_in = from(x, l.header_w, l.split.0, l.bar.0);
            (l.row_at(y), y_in, l.col_at(x), x_in)
        });
        self.book.set_zoom(self.sheet, new);
        let part = self.part_under(at);
        self.in_part(part, |v| v.keep_under(under, window));
        self.done(cx);
    }

    /// Scrolls so that a cell is as far from the start of the part as given.
    fn keep_under(&mut self, under: Option<(u32, f32, u32, f32)>, window: &Window) {
        if let Some((row, y, col, x)) = under {
            let frozen = self.frozen();
            if row >= frozen.rows {
                let (mut top, mut above) = (row, 0.0);
                while let Some(before) = top.checked_sub(1).and_then(|r| self.row_before(r)) {
                    above += self.row_h(before, window);
                    if above > y {
                        break;
                    }
                    top = before;
                }
                self.top = top.max(frozen.rows);
            }
            if col >= frozen.cols {
                let (mut left, mut before) = (col, 0.0);
                while left > frozen.cols {
                    before += self.col_w(left - 1);
                    if before > x {
                        break;
                    }
                    left -= 1;
                }
                self.left = left;
            }
        }
    }

    /// As large as the selected cells still show whole.
    pub fn zoom_to_selection(&mut self, cx: &mut Context<Self>) {
        // Done with the next frame, which can measure rows.
        self.fit_zoom = true;
        cx.notify();
    }

    pub(crate) fn fit_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.fit_zoom) {
            return;
        }
        let r = self.rect();
        let Some(l) = &self.layout else {
            return;
        };
        let clip: Bounds<Pixels> = l.cells_clip();
        let mut room = (f32::from(clip.size.width), f32::from(clip.size.height));
        if l.bar.0 > 0.0 {
            room.0 = l.cells_width();
        }
        if l.bar.1 > 0.0 {
            room.1 = l.cells_height();
        }
        // Whole columns say nothing about the height, whole rows nothing
        // about the width; what never fits needs no sum to the end.
        let zoom = self.zoom();
        let far = |room: f32| room * zoom / 0.1;
        let mut width = 0.0;
        for c in (r.left..=r.right).take_while(|_| !r.full_rows()) {
            width += self.col_w(c);
            if width > far(room.0) {
                break;
            }
        }
        let mut height = 0.0;
        for row in (r.top..=r.bottom).take_while(|_| !r.full_cols()) {
            height += self.row_h(row, window);
            if height > far(room.1) {
                break;
            }
        }
        if width == 0.0 && height == 0.0 {
            return;
        }
        let zoom = self.own_zoom();
        let percent = fitting(zoom, (width + 2.0, height + 2.0), room);
        self.book.set_zoom(self.sheet, percent);
        // The ribbon and the status bar are drawn before the sheet.
        cx.on_next_frame(window, |_, _, cx| cx.notify());
        self.in_active_part(|v| {
            if !r.full_cols() {
                v.top = r.top;
            }
            if !r.full_rows() {
                v.left = r.left;
            }
        });
    }

    pub fn shows_formula_bar(&self) -> bool {
        self.formula_bar
    }

    pub fn show_formula_bar(&mut self, on: bool, cx: &mut Context<Self>) {
        self.formula_bar = on;
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wheel_goes_by_tens() {
        assert_eq!(step(100, true), 110);
        assert_eq!(step(100, false), 90);
        assert_eq!(step(87, true), 90);
        assert_eq!(step(87, false), 80);
        assert_eq!((step(10, false), step(400, true)), (10, 400));
    }

    #[test]
    fn a_selection_fills_the_window() {
        // Twice as wide as the window and half as high.
        assert_eq!(fitting(1.0, (2000.0, 300.0), (1000.0, 600.0)), 50);
        assert_eq!(fitting(0.5, (100.0, 100.0), (1000.0, 400.0)), 200);
        assert_eq!(fitting(1.0, (1.0, 1.0), (1000.0, 1000.0)), 400);
    }
}
