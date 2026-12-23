//! Bars that divide the window into parts, each scrolling on its own.

use ed_model::sheet::{CellRef, Frozen, SheetPart, SheetViewKind, Split};
use ed_model::sheet_ops::MAX_COLS;
use gpui::{Context, CursorStyle, Pixels, Point};

use crate::book::{Book, BookError};
use crate::paint::Layout;
use crate::view::{Drag, SheetView};

pub(crate) const BAR: f32 = 5.0;
/// Room that a part keeps when the window gets small.
const LEAST: f32 = 24.0;
/// Twips in a pixel.
const TWIPS: f32 = 15.0;

/// The parts of the window, next to `top` and `left`, which are where the
/// lower right one begins.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Parts {
    /// Where the upper left part begins.
    pub first: CellRef,
    /// The part with the active cell is right of the bar, and below it.
    pub right: bool,
    pub lower: bool,
    /// The bars of the last frame: beside columns, and between rows.
    on: (bool, bool),
}

impl Default for Parts {
    fn default() -> Self {
        Parts {
            first: CellRef::default(),
            right: true,
            lower: true,
            on: (false, false),
        }
    }
}

impl Parts {
    #[cfg(test)]
    pub fn between_rows(first: u32) -> Parts {
        Parts {
            first: CellRef { row: first, col: 0 },
            on: (false, true),
            ..Parts::default()
        }
    }

    /// The first cells of the first part and of the last, when bars show.
    pub fn starts(&self, top: u32, left: u32) -> Option<(CellRef, CellRef)> {
        let rest = CellRef {
            row: top,
            col: left,
        };
        let first = CellRef {
            row: if self.on.1 { self.first.row } else { top },
            col: if self.on.0 { self.first.col } else { left },
        };
        (self.on != (false, false)).then_some((first, rest))
    }
}

impl Book {
    /// Divides the window, or makes it whole again. Frozen rows and columns
    /// scroll again.
    pub fn set_split(&mut self, sheet: usize, split: Option<Split>) -> Result<(), BookError> {
        let split = split.filter(|s| s.x + s.y > 0);
        let label = match split {
            Some(_) => "Split",
            None => "Remove split",
        };
        self.as_one(label, |book| {
            let frozen = book.sheet(sheet).map(|s| s.frozen).unwrap_or_default();
            if split.is_some() && frozen != Frozen::default() {
                book.set_part(label, sheet, SheetPart::Frozen(Frozen::default()))?;
            }
            book.set_screen(sheet, label, |s| s.split = split)
        })
    }
}

/// Where a bar is drawn between `from` and `to`, `at` pixels after `from`.
pub(crate) fn bar_place(from: f32, to: f32, at: f32) -> f32 {
    (from + at).min(to - BAR - LEAST).max(from + LEAST)
}

impl SheetView {
    /// The bars that show, in pixels from the headings; 0 for none.
    pub(crate) fn bars(&self) -> Option<(f32, f32)> {
        if let Drag::Split { at, .. } = self.drag {
            return Some(at);
        }
        let s = self.split_shown()?;
        Some((s.x as f32 / TWIPS, s.y as f32 / TWIPS))
    }

    fn split_shown(&self) -> Option<Split> {
        if self.frozen() != Frozen::default() {
            return None;
        }
        let screen = self.screen()?;
        screen
            .split
            .filter(|_| screen.view == SheetViewKind::Normal)
    }

    pub fn is_split(&self) -> bool {
        self.split_shown().is_some()
    }

    /// Finds out about bars that came or went, also by undo or with
    /// another sheet.
    pub(crate) fn follow_split(&mut self) {
        let split = self.split_shown();
        let s = split.unwrap_or_default();
        let on = (s.x > 0, s.y > 0);
        let was = std::mem::replace(&mut self.parts.on, on);
        if on.0 != was.0 {
            self.parts.right = true;
            if on.0 {
                self.parts.first.col = s.first.col;
                self.left = s.rest.col;
            } else {
                self.left = self.parts.first.col;
            }
        }
        if on.1 != was.1 {
            self.parts.lower = true;
            if on.1 {
                self.parts.first.row = s.first.row;
                self.top = s.rest.row;
            } else {
                self.top = self.parts.first.row;
            }
        }
    }

    /// Whether the active part is left of the bar, and above it.
    pub(crate) fn in_first(&self) -> (bool, bool) {
        let Parts {
            right, lower, on, ..
        } = self.parts;
        (on.0 && !right, on.1 && !lower)
    }

    /// Runs `f` with the start of one part in `top` and `left`.
    pub(crate) fn in_part<T>(
        &mut self,
        (left, upper): (bool, bool),
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let swap = |v: &mut Self| {
            if left && v.parts.on.0 {
                std::mem::swap(&mut v.left, &mut v.parts.first.col);
            }
            if upper && v.parts.on.1 {
                std::mem::swap(&mut v.top, &mut v.parts.first.row);
            }
        };
        swap(self);
        let out = f(self);
        swap(self);
        out
    }

    pub(crate) fn in_active_part<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        self.in_part(self.in_first(), f)
    }

    /// The first cell of the active part.
    pub(crate) fn part_start(&self) -> CellRef {
        let (left, upper) = self.in_first();
        let first = self.parts.first;
        CellRef {
            row: if upper { first.row } else { self.top },
            col: if left { first.col } else { self.left },
        }
    }

    /// The part under the pointer: left of the bar, and above it.
    pub(crate) fn part_under(&self, pos: Point<Pixels>) -> (bool, bool) {
        let Some(l) = &self.layout else {
            return self.in_first();
        };
        let local = pos - l.bounds.origin;
        (
            self.parts.on.0 && f32::from(local.x) < l.split.0,
            self.parts.on.1 && f32::from(local.y) < l.split.1,
        )
    }

    /// Makes the part under the pointer the one that keys work in.
    pub(crate) fn press_part(&mut self, pos: Point<Pixels>) {
        let (left, upper) = self.part_under(pos);
        let Some(l) = &self.layout else { return };
        let local = pos - l.bounds.origin;
        if f32::from(local.x) >= l.header_w {
            self.parts.right = !left;
        }
        if f32::from(local.y) >= l.header_h {
            self.parts.lower = !upper;
        }
    }

    /// Divides the window above and left of the active cell, or in the
    /// middle, or makes it whole again.
    pub fn toggle_split(&mut self, cx: &mut Context<Self>) {
        if self.is_split() {
            let at = self.sel.active;
            self.formatting(cx, |book, sheet, _| book.set_split(sheet, None));
            self.follow_split();
            return self.scroll_to(at);
        }
        let Some(l) = self.layout.clone() else {
            return;
        };
        if self
            .screen()
            .is_some_and(|s| s.view != SheetViewKind::Normal)
        {
            self.warn("Only the Normal view can be split", cx);
            return;
        }
        let split = divided(&l, self.sel.active);
        self.formatting(cx, |book, sheet, _| book.set_split(sheet, Some(split)));
    }

    pub(crate) fn drag_split(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let (Drag::Split { across, down, at }, Some(l)) = (&mut self.drag, &self.layout) else {
            return;
        };
        let local = pos - l.bounds.origin;
        // The bar goes with the middle of it under the pointer.
        if *across {
            at.0 = (f32::from(local.x) - l.header_w - BAR / 2.0).max(1.0);
        }
        if *down {
            at.1 = (f32::from(local.y) - l.header_h - BAR / 2.0).max(1.0);
        }
        cx.notify();
    }

    /// Lets go of the bars; at an edge of the window they go away.
    pub(crate) fn drop_split(&mut self, cx: &mut Context<Self>) {
        let (Drag::Split { across, down, at }, Some(l)) = (self.drag, &self.layout) else {
            return;
        };
        let room = (
            f32::from(l.bounds.size.width) - l.header_w,
            f32::from(l.bounds.size.height) - l.header_h,
        );
        let keep = |at: f32, room: f32| (LEAST / 2.0..room - LEAST).contains(&at);
        let twips = |v: f32| (v * TWIPS).round() as u32;
        self.drag = Drag::None;
        let Some(mut s) = self.split_shown() else {
            return;
        };
        if across {
            s.x = if keep(at.0, room.0) { twips(at.0) } else { 0 };
        }
        if down {
            s.y = if keep(at.1, room.1) { twips(at.1) } else { 0 };
        }
        self.formatting(cx, |book, sheet, _| book.set_split(sheet, Some(s)));
    }

    /// A double click on a bar takes it away.
    pub(crate) fn remove_bar(&mut self, across: bool, down: bool, cx: &mut Context<Self>) {
        let Some(mut s) = self.split_shown() else {
            return;
        };
        if across {
            s.x = 0;
        }
        if down {
            s.y = 0;
        }
        self.formatting(cx, |book, sheet, _| book.set_split(sheet, Some(s)));
    }
}

/// The bars for a window that shows `l`, above and left of `at`.
fn divided(l: &Layout, at: CellRef) -> Split {
    let past = |lines: &[(u32, f32, f32)], line: u32, head: f32, end: f32| {
        let found = lines.iter().find(|p| p.0 == line);
        let place = found.map(|p| p.1).filter(|at| *at + LEAST < end)?;
        Some(((place - head).max(0.0), line))
    };
    let (w, h) = (
        f32::from(l.bounds.size.width),
        f32::from(l.bounds.size.height),
    );
    let mut x = past(&l.cols, at.col, l.header_w, w);
    let mut y = past(&l.rows, at.row, l.header_h, h);
    let nothing = |v: Option<(f32, u32)>| v.is_none_or(|v| v.0 < 1.0);
    if nothing(x) && nothing(y) {
        let col = l.col_at((l.header_w + w) / 2.0);
        let row = l.row_at((l.header_h + h) / 2.0);
        x = past(&l.cols, col, l.header_w, w);
        y = past(&l.rows, row, l.header_h, h);
    }
    let first = CellRef {
        row: l.rows.first().map_or(0, |r| r.0),
        col: l.cols.first().map_or(0, |c| c.0),
    };
    let (x, col) = x.unwrap_or((0.0, first.col));
    let (y, row) = y.unwrap_or((0.0, first.row));
    let twips = |v: f32| {
        if v < 1.0 {
            0
        } else {
            (v * TWIPS).round() as u32
        }
    };
    Split {
        x: twips(x),
        y: twips(y),
        first,
        rest: CellRef {
            row,
            col: col.min(MAX_COLS - 1),
        },
    }
}

/// The pointer over the bars it can pull.
pub(crate) fn cursor(across: bool, down: bool) -> CursorStyle {
    match (across, down) {
        (true, true) => CursorStyle::ClosedHand,
        (true, false) => CursorStyle::ResizeLeftRight,
        _ => CursorStyle::ResizeUpDown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Bounds, point, px, size};

    fn layout(first_row: u32) -> Layout {
        Layout {
            bounds: Bounds::new(point(px(0.), px(0.)), size(px(832.), px(420.))),
            header_h: 20.0,
            header_w: 32.0,
            cols: (0..13).map(|c| (c, 32.0 + 64.0 * c as f32, 64.0)).collect(),
            rows: (0..20)
                .map(|r| (first_row + r, 20.0 + 20.0 * r as f32, 20.0))
                .collect(),
            ..Layout::default()
        }
    }

    #[test]
    fn bars_stand_above_and_left_of_the_cell() {
        let s = divided(&layout(100), CellRef { row: 105, col: 2 });
        assert_eq!((s.x, s.y), (128 * 15, 100 * 15));
        assert_eq!(s.first, CellRef { row: 100, col: 0 });
        assert_eq!(s.rest, CellRef { row: 105, col: 2 });
        // Nothing left of the first column, so only one bar.
        let s = divided(&layout(0), CellRef { row: 3, col: 0 });
        assert_eq!((s.x, s.y), (0, 60 * 15));
    }

    #[test]
    fn from_the_first_cell_or_one_out_of_sight_the_middle_is_taken() {
        for at in [
            CellRef { row: 0, col: 0 },
            CellRef {
                row: 9000,
                col: 700,
            },
        ] {
            let s = divided(&layout(0), at);
            // x 432 is in the column from 416, y 220 begins a row.
            assert_eq!((s.x, s.y), (384 * 15, 200 * 15));
            assert_eq!(s.rest, CellRef { row: 10, col: 6 });
        }
    }

    #[test]
    fn a_split_and_frozen_rows_take_turns_and_undo_together() {
        let mut b = Book::new();
        b.freeze(0, 2, 1).unwrap();
        let split = Split {
            x: 900,
            y: 0,
            ..Split::default()
        };
        b.set_split(0, Some(split)).unwrap();
        let sheet = b.sheet(0).unwrap();
        assert_eq!(sheet.frozen, Frozen::default());
        assert_eq!(sheet.screen.split, Some(split));
        b.freeze(0, 1, 0).unwrap();
        let sheet = b.sheet(0).unwrap();
        assert_eq!((sheet.frozen.rows, sheet.screen.split), (1, None));
        assert!(b.undo());
        assert_eq!(b.sheet(0).unwrap().screen.split, Some(split));
        assert!(b.undo());
        let sheet = b.sheet(0).unwrap();
        assert_eq!((sheet.frozen.rows, sheet.screen.split), (2, None));
    }
}
