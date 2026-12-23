//! Several pages side by side. Each page is shown as if it were the whole
//! view: the editor is scrolled to it, and the page under the mouse or with
//! the caret is the one it stays at. So all that works on one page works on
//! every page.

use ed_editor::rich::PageBox;
use ed_render::{DisplayList, Scale};
use ed_ui::actions::TextView;
use gpui::{Bounds, Context, Pixels, Point, point, px};

use super::{DocumentView, PAGE_GAP, SCROLLBAR_WIDTH, viewing::MIN_ZOOM};

#[derive(Default)]
pub(super) struct Spread {
    /// How far the rows are scrolled, in pixels of the screen.
    top: f32,
    grid: Grid,
    /// The page the editor is at.
    at: usize,
}

/// How pages stand in the view.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Grid {
    across: usize,
    count: usize,
    /// A page with the grey to its right and below it.
    cell: (f32, f32),
    /// Left of the first page.
    left: f32,
}

impl Grid {
    /// `page` is the size on the screen of the largest page and `free` the
    /// width there is.
    fn new(count: usize, page: (f32, f32), free: f32) -> Grid {
        let cell = (page.0 + PAGE_GAP, page.1 + PAGE_GAP);
        let fit = ((free - PAGE_GAP) / cell.0).floor().max(1.0) as usize;
        let across = fit.min(count.max(1));
        let wide = across as f32 * cell.0 - PAGE_GAP;
        Grid {
            across,
            count,
            cell,
            left: ((free - wide) / 2.0).max(PAGE_GAP),
        }
    }

    /// Top left of page `p` in all rows.
    fn place(&self, p: usize) -> (f32, f32) {
        let (row, col) = (p / self.across, p % self.across);
        (
            self.left + col as f32 * self.cell.0,
            PAGE_GAP + row as f32 * self.cell.1,
        )
    }

    fn height(&self) -> f32 {
        PAGE_GAP + self.count.div_ceil(self.across) as f32 * self.cell.1
    }

    /// The page at a place, or the nearest in its row.
    fn page_at(&self, x: f32, y: f32) -> usize {
        let row = ((y - PAGE_GAP / 2.0) / self.cell.1).floor().max(0.0) as usize;
        let col = ((x - self.left + PAGE_GAP / 2.0) / self.cell.0).floor();
        let col = (col.max(0.0) as usize).min(self.across - 1);
        (row * self.across + col).min(self.count.saturating_sub(1))
    }

    /// The pages of the rows between two heights.
    fn between(&self, from: f32, to: f32) -> std::ops::Range<usize> {
        let row = |y: f32| ((y - PAGE_GAP) / self.cell.1).floor().max(0.0) as usize;
        let start = (row(from) * self.across).min(self.count);
        start..((row(to) + 1) * self.across).min(self.count)
    }
}

/// The zoom at which two pages of `page` are seen whole beside each other.
fn zoom_for(page: (f32, f32), free: f32, height: f32) -> f32 {
    let wide = (free - 3.0 * PAGE_GAP - 1.0) / 2.0 / page.0;
    let tall = (height - 2.0 * PAGE_GAP) / page.1;
    wide.min(tall).clamp(MIN_ZOOM, 1.0)
}

impl DocumentView {
    /// Shows as many whole pages beside each other as fit, two at least.
    pub(super) fn show_spread(&mut self, cx: &mut Context<Self>) {
        self.show_as(TextView::Print, cx);
        self.split = None;
        let free = self.viewport.0 - SCROLLBAR_WIDTH;
        let height = self.viewport.1;
        let Some(e) = self.word_mut() else { return };
        let page = largest(&e.page_list());
        self.zoom = zoom_for(page, free, height);
        self.spread = Some(Spread::default());
        self.pan = 0.0;
        self.follow = true;
        cx.notify();
    }

    /// One page below the other again, at the caret.
    pub(super) fn end_spread(&mut self) {
        if self.spread.take().is_some() {
            self.follow = true;
        }
    }

    pub(super) fn spread_scrolled(&self) -> Option<(f32, f32)> {
        let s = self.spread.as_ref()?;
        Some((s.top, s.grid.height()))
    }

    /// Moves the rows; what is too far is put right when they are drawn.
    pub(super) fn scroll_spread(&mut self, to: f32, cx: &mut Context<Self>) {
        if let Some(s) = &mut self.spread {
            s.top = to.max(0.0);
        }
        cx.notify();
    }

    /// Puts the editor at page `p`.
    fn stand_at(&mut self, p: usize, page: &PageBox) {
        let Some(s) = &mut self.spread else { return };
        s.at = p;
        let (x, y) = s.grid.place(p);
        let top = y - s.top;
        self.origin = self.bounds.origin + point(px(x), px(top));
        if let Some(e) = self.word_mut() {
            e.stand_at(page);
        }
    }

    /// Goes to the page under the mouse before anything else asks what is
    /// there.
    pub(super) fn come_to(&mut self, at: Point<Pixels>) {
        let Some(s) = &self.spread else { return };
        if s.grid.count == 0 {
            return;
        }
        let x = (at.x - self.bounds.origin.x).as_f32();
        let y = (at.y - self.bounds.origin.y).as_f32() + s.top;
        let p = s.grid.page_at(x, y);
        let here = s.at == p;
        if here {
            return;
        }
        let Some(page) = self.word_mut().and_then(|e| e.page_list().get(p).copied()) else {
            return;
        };
        self.stand_at(p, &page);
    }

    /// The pages in view, each drawn at its place. The origin is that of
    /// the caret's page after that, or of the one the mouse is at.
    pub(super) fn build_spread(&mut self, bounds: Bounds<Pixels>) -> DisplayList {
        let z = self.zoom;
        let free = bounds.size.width.as_f32() - SCROLLBAR_WIDTH;
        let height = bounds.size.height.as_f32();
        let follow = std::mem::take(&mut self.follow);
        let pages = self.word_mut().map(|e| e.page_list()).unwrap_or_default();
        let size = largest(&pages);
        let grid = Grid::new(pages.len(), (size.0 * z, size.1 * z), free);
        let mut at = 0;
        if let Some(s) = &mut self.spread {
            s.grid = grid;
            at = s.at.min(pages.len().saturating_sub(1));
        }
        if follow {
            at = self.word_mut().map_or(0, |e| e.page_info().0 - 1);
            if let Some(page) = pages.get(at) {
                self.stand_at(at, page);
            }
            let caret = self.word_mut().map(|e| e.caret_box()).unwrap_or_default();
            if let Some(s) = &mut self.spread {
                let top = grid.place(at).1 + caret.y * z;
                let bottom = top + caret.h * z + PAGE_GAP;
                let top = top - PAGE_GAP;
                s.top = s.top.max(bottom - height).min(top);
            }
        }
        let Some(s) = &mut self.spread else {
            return DisplayList::default();
        };
        s.top = s.top.min(grid.height() - height).max(0.0);
        let top = s.top;
        let (ox, oy) = grid.place(at);
        let mut items = Vec::new();
        for (k, p) in grid.between(top, top + height).enumerate() {
            let Some(page) = pages.get(p) else { break };
            self.stand_at(p, page);
            let (x, y) = grid.place(p);
            let Some(e) = self.word_mut() else { break };
            e.set_further_part(k > 0);
            let mut list = e.display_list();
            if p == at {
                self.object_marks(&mut list.items);
            }
            let to_place = Scale {
                s: z,
                dx: x - ox,
                dy: y - oy,
            };
            items.extend(to_place.items(&list.items));
        }
        if let Some(page) = pages.get(at) {
            self.stand_at(at, page);
        }
        DisplayList { items }
    }
}

/// The width and height that every page fits in.
fn largest(pages: &[PageBox]) -> (f32, f32) {
    pages.iter().fold((96.0, 96.0), |m, p| {
        (m.0.max(p.x + p.width), m.1.max(p.height))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_many_pages_beside_each_other_as_fit() {
        // Pages of 300 x 400 with 20 of grey around them.
        let grid = Grid::new(7, (300.0, 400.0), 1000.0);
        assert_eq!(grid.across, 3);
        assert_eq!(grid.left, 30.0);
        assert_eq!(grid.place(0), (30.0, 20.0));
        assert_eq!(grid.place(4), (350.0, 440.0));
        assert_eq!(grid.height(), 20.0 + 3.0 * 420.0);
        assert_eq!(Grid::new(1, (300.0, 400.0), 1000.0).across, 1);
        assert_eq!(Grid::new(7, (3000.0, 400.0), 1000.0).across, 1);
    }

    #[test]
    fn a_place_belongs_to_the_nearest_page() {
        let grid = Grid::new(7, (300.0, 400.0), 1000.0);
        assert_eq!(grid.page_at(31.0, 21.0), 0);
        assert_eq!(grid.page_at(400.0, 500.0), 4);
        assert_eq!(grid.page_at(0.0, 0.0), 0);
        // Right of the last page of a row, and where there is no page.
        assert_eq!(grid.page_at(999.0, 500.0), 5);
        assert_eq!(grid.page_at(999.0, 5000.0), 6);
        assert_eq!(grid.between(0.0, 300.0), 0..3);
        assert_eq!(grid.between(430.0, 900.0), 0..7);
    }

    #[test]
    fn two_pages_are_seen_whole() {
        let z = zoom_for((794.0, 1123.0), 1600.0, 800.0);
        assert!(1123.0 * z + 40.0 <= 800.5);
        let z = zoom_for((794.0, 1123.0), 900.0, 2000.0);
        assert!(2.0 * 794.0 * z + 60.0 <= 900.0);
        assert_eq!(Grid::new(9, (794.0 * z, 1123.0 * z), 900.0).across, 2);
    }
}
