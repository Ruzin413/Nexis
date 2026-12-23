//! Arrows from the cells a formula reads, and to the formulas that read a
//! cell. They follow what changes, and go when rows or sheets move.

use std::collections::HashSet;

use ed_formula::{Area, CellAddr};
use ed_model::sheet::{CellRef, CellValue};
use gpui::{
    BorderStyle, Bounds, Context, PathBuilder, Pixels, Point, point, px, quad, size,
    transparent_black,
};

use crate::book::Book;
use crate::nav::Rect;
use crate::paint::{Draw, Layout, color, rect_quad};
use crate::view::{Button, ROW_H, SheetView, theme};

/// Arrows drawn at once; more would only cover the sheet.
const MOST: usize = 300;
/// Cells looked at for one arrow's next level.
const LOOKED_AT: usize = 20_000;
const BLUE: u32 = 0x2f6fd0;
const RED: u32 = 0xd1_34_38;

/// From cells to a formula that reads them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Arrow {
    pub from: (usize, Rect),
    pub to: (usize, CellRef),
    /// An error comes this way.
    pub error: bool,
}

/// How many steps are shown from a cell, back and on.
#[derive(Clone, Copy, Debug)]
struct Traced {
    cell: (usize, CellRef),
    back: u32,
    on: u32,
}

#[derive(Default)]
pub(crate) struct Traces {
    cells: Vec<Traced>,
    pub arrows: Vec<Arrow>,
    /// The versions of the book they are right for.
    seen: (u64, u64),
}

fn rect_of(a: &Area) -> (usize, Rect) {
    let r = Rect {
        top: a.first_row,
        left: a.first_col,
        bottom: a.last_row,
        right: a.last_col,
    };
    (a.sheet as usize, r)
}

fn cell_of(a: CellAddr) -> (usize, CellRef) {
    let at = CellRef {
        row: a.row,
        col: a.col,
    };
    (a.sheet as usize, at)
}

fn addr((sheet, at): (usize, CellRef)) -> CellAddr {
    CellAddr::new(sheet as u32, at.row, at.col)
}

impl Book {
    /// The cells that the formula in a cell reads itself.
    pub fn precedents(&self, sheet: usize, at: CellRef) -> Vec<(usize, Rect)> {
        let cell = addr((sheet, at));
        let cell = self.graph().spill_anchor(cell).unwrap_or(cell);
        let mut out: Vec<_> = Vec::new();
        for r in self.graph().precedents(cell).iter().map(rect_of) {
            if !out.contains(&r) {
                out.push(r);
            }
        }
        out
    }

    /// The formulas that read a cell themselves.
    pub fn dependents(&self, sheet: usize, at: CellRef) -> Vec<(usize, CellRef)> {
        let cells = self.graph().dependents(addr((sheet, at)));
        cells.into_iter().map(cell_of).collect()
    }

    fn has_error(&self, (sheet, r): (usize, Rect)) -> bool {
        let mut cells = self.cells_in(sheet, r).take(LOOKED_AT);
        cells.any(|(_, c)| matches!(c.value, CellValue::Error(_)))
    }

    /// The arrows so many steps back and on from a cell, each step's after
    /// those of the one before, and how many steps there were.
    pub fn trace(&self, cell: (usize, CellRef), back: u32, on: u32) -> (Vec<Arrow>, [u32; 2]) {
        let mut out = Vec::new();
        let mut steps = [0, 0];
        let mut seen = HashSet::from([cell]);
        let mut now = vec![cell];
        for step in 1..=back {
            let before = out.len();
            let mut next = Vec::new();
            for to in std::mem::take(&mut now) {
                let bad = self.has_error((to.0, Rect::cell(to.1)));
                for from in self.precedents(to.0, to.1) {
                    if out.len() == MOST {
                        break;
                    }
                    out.push(Arrow {
                        from,
                        to,
                        error: bad && self.has_error(from),
                    });
                    let cells = self.cells_in(from.0, from.1).take(LOOKED_AT);
                    let formulas = cells.filter(|(_, c)| c.formula.is_some());
                    let new = formulas.map(|(at, _)| (from.0, *at));
                    next.extend(new.filter(|c| seen.insert(*c)).take(MOST));
                }
            }
            if out.len() == before {
                break;
            }
            steps[0] = step;
            now = next;
        }
        let mut seen = HashSet::from([cell]);
        let mut now = vec![cell];
        for step in 1..=on {
            let before = out.len();
            let mut next = Vec::new();
            for from in std::mem::take(&mut now) {
                let bad = self.has_error((from.0, Rect::cell(from.1)));
                for to in self.dependents(from.0, from.1) {
                    if out.len() == MOST {
                        break;
                    }
                    out.push(Arrow {
                        from: (from.0, Rect::cell(from.1)),
                        to,
                        error: bad && self.has_error((to.0, Rect::cell(to.1))),
                    });
                    if seen.insert(to) {
                        next.push(to);
                    }
                }
            }
            if out.len() == before {
                break;
            }
            steps[1] = step;
            now = next;
        }
        (out, steps)
    }
}

impl Traces {
    /// Brings the arrows up to date with the book.
    pub fn follow(&mut self, book: &Book) {
        let now = (book.structure_version(), book.version());
        if self.cells.is_empty() || self.seen == now {
            return;
        }
        if self.seen.0 != now.0 {
            return self.clear();
        }
        self.seen = now;
        self.draw(book);
    }

    fn draw(&mut self, book: &Book) {
        let mut seen = HashSet::new();
        self.arrows.clear();
        for t in &self.cells {
            let (arrows, _) = book.trace(t.cell, t.back, t.on);
            let new = arrows.into_iter().filter(|a| seen.insert(*a));
            self.arrows.extend(new);
        }
        self.arrows.truncate(MOST);
    }

    pub fn clear(&mut self) {
        self.cells.clear();
        self.arrows.clear();
    }

    /// Shows one step more; false when there is none.
    fn more(&mut self, book: &Book, cell: (usize, CellRef), back: bool) -> bool {
        self.follow(book);
        self.seen = (book.structure_version(), book.version());
        let known = self.cells.iter().position(|t| t.cell == cell);
        let mut t = known.map_or(
            Traced {
                cell,
                back: 0,
                on: 0,
            },
            |i| self.cells[i],
        );
        let (which, steps) = match back {
            true => (0, &mut t.back),
            false => (1, &mut t.on),
        };
        *steps += 1;
        let wanted = *steps;
        let (_, found) = book.trace(cell, t.back, t.on);
        if found[which] < wanted {
            return false;
        }
        match known {
            Some(i) => self.cells[i] = t,
            None => self.cells.push(t),
        }
        self.draw(book);
        true
    }
}

/// An end of an arrow on the screen: the middle of its first cell.
fn middle(b: Bounds<Pixels>) -> Point<Pixels> {
    // In a wide cell near the start, where the text of labels is.
    let x = (b.size.width / 2.).min(px(40.));
    b.origin + point(x, b.size.height / 2.)
}

fn far(from: Point<Pixels>, to: Point<Pixels>) -> f32 {
    let d = to - from;
    f32::from(d.x).hypot(f32::from(d.y))
}

impl SheetView {
    /// Shows where the numbers of the active cell come from (`back`), or
    /// where they go, one step more each time.
    pub fn trace(&mut self, back: bool, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let cell = (self.sheet, self.sel.active);
        self.message = None;
        if !self.traces.more(&self.book, cell, back) {
            let shown = self.traces.cells.iter().find(|t| t.cell == cell);
            let steps = shown.map_or(0, |t| if back { t.back } else { t.on });
            self.message = Some(
                match (back, steps) {
                    (true, 0) => "This cell has no formula that reads other cells",
                    (false, 0) => "No formula reads this cell",
                    (true, _) => "All the cells that lead here are shown",
                    (false, _) => "All the formulas that this cell leads to are shown",
                }
                .into(),
            );
        }
        self.done(cx);
    }

    pub fn remove_arrows(&mut self, cx: &mut Context<Self>) {
        self.traces.clear();
        self.message = None;
        self.done(cx);
    }

    pub fn has_arrows(&self) -> bool {
        !self.traces.arrows.is_empty()
    }

    /// Goes to the first cells that the active one reads, or to the first
    /// formula that reads it.
    pub fn go_along(&mut self, back: bool, cx: &mut Context<Self>) {
        let at = self.sel.active;
        let to = match back {
            true => self.book.precedents(self.sheet, at).first().copied(),
            false => {
                let to = self.book.dependents(self.sheet, at).first().copied();
                to.map(|(sheet, at)| (sheet, Rect::cell(at)))
            }
        };
        match to {
            Some((sheet, r)) => {
                self.message = None;
                self.go_to(sheet, r, cx);
            }
            None => {
                let why = match back {
                    true => "This cell has no formula that reads other cells",
                    false => "No formula reads this cell",
                };
                self.message = Some(why.into());
                self.done(cx);
            }
        }
    }

    /// Where a cell is, also when it is scrolled away: then about, as the
    /// rows in between are not measured.
    fn cell_place(&self, l: &Layout, at: CellRef) -> Bounds<Pixels> {
        if let Some(b) = l.cell_bounds(at) {
            return b;
        }
        const LIMIT: f32 = 4000.0;
        let row_h = ROW_H * self.zoom();
        let (x, w) = l.col(at.col).unwrap_or_else(|| {
            let w = self.col_w(at.col);
            let last = l.cols.last().map_or((0, 0.0), |c| (c.0, c.1 + c.2));
            if at.col > last.0 {
                let mut x = last.1;
                for c in last.0 + 1..at.col {
                    x += self.col_w(c);
                    if x > last.1 + LIMIT {
                        break;
                    }
                }
                return (x, w);
            }
            let mut x = l.split.0;
            for c in (at.col..l.from.0).rev().take(200) {
                x -= self.col_w(c);
            }
            (x, w)
        });
        let (y, h) = l.row(at.row).unwrap_or_else(|| {
            let last = l.rows.last().map_or((0, 0.0), |r| (r.0, r.1 + r.2));
            if at.row > last.0 {
                let rows = (at.row - last.0 - 1) as f32;
                return (last.1 + (rows * row_h).min(LIMIT), row_h);
            }
            let rows = l.from.1.saturating_sub(at.row) as f32;
            (l.split.1 - (rows * row_h).min(LIMIT), row_h)
        });
        l.abs(x, y, w, h)
    }

    /// Both ends of an arrow on this sheet. What lies on another sheet is
    /// next to the cell that is on this one.
    fn arrow_ends(&self, l: &Layout, a: &Arrow) -> Option<(Point<Pixels>, Point<Pixels>)> {
        let here = |at| middle(self.cell_place(l, at));
        let near = |at, up: bool| {
            let b = self.cell_place(l, at);
            let away = point(px(34.), px(26.));
            let m = middle(b);
            // Up and to the left, unless the headers are there.
            let free = (m - away).x > l.bounds.left() + px(l.header_w)
                && (m - away).y > l.bounds.top() + px(l.header_h);
            if up && free { m - away } else { m + away }
        };
        match (a.from.0 == self.sheet, a.to.0 == self.sheet) {
            (true, true) => Some((here(a.from.1.top_left()), here(a.to.1))),
            (false, true) => Some((near(a.to.1, true), here(a.to.1))),
            (true, false) => {
                let at = a.from.1.top_left();
                Some((here(at), near(at, false)))
            }
            (false, false) => None,
        }
    }

    /// Marks for what is on other sheets: a click goes there.
    pub(crate) fn trace_buttons(&self, l: &Layout, out: &mut Vec<(Button, Bounds<Pixels>)>) {
        for (i, a) in self.traces.arrows.iter().enumerate() {
            let at = match (a.from.0 == self.sheet, a.to.0 == self.sheet) {
                (false, true) => self.arrow_ends(l, a).map(|e| e.0),
                (true, false) => self.arrow_ends(l, a).map(|e| e.1),
                _ => None,
            };
            let Some(at) = at.filter(|p| l.cells_clip().contains(p)) else {
                continue;
            };
            let half = point(px(8.), px(7.));
            out.push((
                Button::Trace(i),
                Bounds::new(at - half, size(px(16.), px(14.))),
            ));
        }
    }

    /// A small table, for another sheet.
    pub(crate) fn draw_trace_button(
        &self,
        b: Bounds<Pixels>,
        d: &mut Vec<Draw>,
        clip: Bounds<Pixels>,
    ) {
        let ink = color(theme::TEXT);
        let frame = quad(
            b,
            px(1.),
            color(theme::SURFACE),
            px(1.),
            ink,
            BorderStyle::Solid,
        );
        d.push(Draw::Quad(frame, clip));
        let mut line = |x: f32, y: f32, w: f32, h: f32| {
            let at = b.origin + point(px(x), px(y));
            rect_quad(d, Bounds::new(at, size(px(w), px(h))), ink, clip);
        };
        line(1., 3., 14., 2.);
        line(1., 9., 14., 1.);
        line(8., 5., 1., 8.);
    }

    pub(crate) fn draw_arrows(&self, l: &Layout, clip: Bounds<Pixels>, d: &mut Vec<Draw>) {
        let mut framed = HashSet::new();
        for a in &self.traces.arrows {
            let Some((from, to)) = self.arrow_ends(l, a) else {
                continue;
            };
            let ink = color(match (a.error, a.from.0 == a.to.0) {
                (true, _) => RED,
                (_, true) => BLUE,
                _ => theme::TEXT,
            });
            let r = a.from.1;
            if a.from.0 == self.sheet && !r.is_cell() && framed.insert(r) {
                let last = CellRef {
                    row: r.bottom,
                    col: r.right,
                };
                let b = Bounds::from_corners(
                    self.cell_place(l, r.top_left()).origin,
                    self.cell_place(l, last).bottom_right(),
                );
                let none = transparent_black();
                let frame = quad(b, px(0.), none, px(1.), ink, BorderStyle::Solid);
                d.push(Draw::Quad(frame, clip));
            }
            let length = far(from, to);
            if length < 1.0 {
                continue;
            }
            let along = (to - from) * (1.0 / length);
            let side = point(-along.y, along.x);
            let mut line = PathBuilder::stroke(px(1.25));
            line.move_to(from);
            line.line_to(to - along * 8.);
            let mut head = PathBuilder::fill();
            head.move_to(to);
            head.line_to(to - along * 9. + side * 4.);
            head.line_to(to - along * 9. - side * 4.);
            head.close();
            for path in [line.build(), head.build()].into_iter().flatten() {
                d.push(Draw::Path(path, ink, clip));
            }
            let dot = Bounds::new(from - point(px(3.), px(3.)), size(px(6.), px(6.)));
            let none = transparent_black();
            let dot = quad(dot, px(3.), ink, px(0.), none, BorderStyle::Solid);
            d.push(Draw::Quad(dot, clip));
        }
    }

    /// A click on the mark of another sheet.
    pub(crate) fn press_trace(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(a) = self.traces.arrows.get(i).copied() else {
            return;
        };
        match a.to.0 == self.sheet {
            true => self.go_to(a.from.0, a.from.1, cx),
            false => self.go_to(a.to.0, Rect::cell(a.to.1), cx),
        }
    }

    /// A double click on an arrow goes to its other end.
    pub(crate) fn follow_arrow(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.layout.as_ref().filter(|_| self.has_arrows()) else {
            return false;
        };
        let mut panes = l.split_up().into_iter();
        let pane = panes.find(|(_, clip)| l.bar != (0.0, 0.0) && clip.contains(&pos));
        let l = pane.as_ref().map_or(l, |(pane, _)| pane);
        let on = |a: &&Arrow| {
            self.arrow_ends(l, a).is_some_and(|(from, to)| {
                // Inside the cells at its ends a double click edits them.
                far(from, pos) > 12.0 && far(to, pos) > 12.0 && off_line(from, to, pos) < 3.5
            })
        };
        let Some(a) = self.traces.arrows.iter().find(on).copied() else {
            return false;
        };
        let here = (self.sheet, self.sel.active);
        match a.to == here || a.to.0 != self.sheet && a.from.0 != self.sheet {
            true => self.go_to(a.from.0, a.from.1, cx),
            false => self.go_to(a.to.0, Rect::cell(a.to.1), cx),
        }
        true
    }
}

/// How far a point is from the line between two others.
fn off_line(a: Point<Pixels>, b: Point<Pixels>, p: Point<Pixels>) -> f32 {
    let (d, v) = (b - a, p - a);
    let (dx, dy) = (f32::from(d.x), f32::from(d.y));
    let (vx, vy) = (f32::from(v.x), f32::from(v.y));
    let t = ((vx * dx + vy * dy) / (dx * dx + dy * dy).max(1.0)).clamp(0.0, 1.0);
    (vx - t * dx).hypot(vy - t * dy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_is_as_far_as_it_looks() {
        let p = |x: f32, y: f32| point(px(x), px(y));
        assert_eq!(off_line(p(0., 0.), p(10., 0.), p(5., 3.)), 3.0);
        assert_eq!(off_line(p(0., 0.), p(10., 0.), p(14., 3.)), 5.0);
    }
}
