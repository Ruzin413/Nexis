//! Page Break Preview: the cells with the pages they are printed on, whose
//! ends can be moved with the mouse. And the picture behind the cells.

use std::rc::Rc;
use std::sync::Arc;

use ed_model::sheet::{PageSetup, SheetPart, SheetViewKind};
use ed_model::sheet_ops::{Axis, SheetOp};
use ed_text::Shaper;
use gpui::{
    App, Bounds, Context, CursorStyle, Image, Pixels, Point, RenderImage, Window, point, px, rgba,
    size,
};

use crate::book::{Book, BookError};
use crate::chart_view::picture_format;
use crate::nav::Rect;
use crate::pages::{PageArea, SheetPages};
use crate::paint::{Draw, Layout, Pane, dashes, rect_quad};
use crate::view::{SheetView, short_message};

const BLUE: u32 = 0x1F5F_D6FF;
const DRAGGED: u32 = 0x1F5F_D699;
const OUTSIDE: u32 = 0x7F7F_7F59;
const NUMBER: u32 = 0x3F3F_3F40;
/// Most tiles of the background picture in a window.
const MAX_TILES: f32 = 600.0;

/// An end of a page that can be moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageEdge {
    /// Its place among the areas of the pages.
    pub area: usize,
    pub axis: Axis,
    pub kind: EdgeKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeKind {
    /// Between two pages: the first line of the second.
    Break(u32),
    /// The first line of the area.
    Start(u32),
    /// The line behind the last one of the area.
    End(u32),
}

impl EdgeKind {
    /// The line that begins at this edge.
    pub fn line(self) -> u32 {
        match self {
            EdgeKind::Break(line) | EdgeKind::Start(line) | EdgeKind::End(line) => line,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PageDrag {
    edge: PageEdge,
    /// The line before which it would be put.
    to: u32,
}

/// The pages of a sheet as it was at some version of the book.
type Known = Option<((u64, usize), Rc<SheetPages>)>;
type Behind = Option<((usize, usize), Option<Arc<RenderImage>>)>;

/// What the view keeps for this file.
#[derive(Default)]
pub(crate) struct PagesShown {
    pages: Known,
    behind: Behind,
    pub paper: crate::pages_paper_view::PaperView,
    /// The theme in which charts and shapes were drawn.
    pub design: Option<std::sync::Arc<ed_model::doc::Theme>>,
}

fn span(area: &PageArea, axis: Axis) -> (u32, u32) {
    let r = area.range;
    match axis {
        Axis::Rows => (r.top, r.bottom),
        Axis::Cols => (r.left, r.right),
    }
}

fn divisions(area: &PageArea, axis: Axis) -> &[(u32, u32)] {
    match axis {
        Axis::Rows => &area.rows,
        Axis::Cols => &area.cols,
    }
}

impl Book {
    /// Moves an end of a page before line `to`, as one step to undo. A page
    /// that gets more than fits makes the whole sheet smaller. Moved out of
    /// its area, a break goes away; moved over others, they do.
    pub fn move_page_edge(
        &mut self,
        sheet: usize,
        pages: &SheetPages,
        edge: PageEdge,
        to: u32,
        shaper: &dyn Shaper,
    ) -> Result<(), BookError> {
        let from = edge.kind.line();
        let (Some(s), Some(area)) = (self.sheet(sheet), pages.areas.get(edge.area)) else {
            return Ok(());
        };
        if from == to {
            return Ok(());
        }
        let (first, last) = span(area, edge.axis);
        if !matches!(edge.kind, EdgeKind::Break(_)) {
            let mut areas: Vec<Rect> = pages.areas.iter().map(|a| a.range).collect();
            let r = &mut areas[edge.area];
            let (start, end) = match edge.axis {
                Axis::Rows => (&mut r.top, &mut r.bottom),
                Axis::Cols => (&mut r.left, &mut r.right),
            };
            match edge.kind {
                EdgeKind::Start(_) => *start = to.min(last),
                _ => *end = to.saturating_sub(1).max(first),
            }
            return self.set_print_area(sheet, &areas);
        }
        let mut page = s.page.clone();
        if page.fit.on {
            // Breaks by hand count only at a scale of one's own.
            page.fit.on = false;
            page.scale = ((pages.scale * 100.0).round() as u16).clamp(10, 400);
        }
        let ends = divisions(area, edge.axis);
        let at = ends.partition_point(|e| e.1 < from);
        // A break inside hidden lines ends the page at the last one before.
        let before = at.checked_sub(1).map_or(first, |i| ends[i].1 + 1);
        let breaks = page.breaks_mut(edge.axis);
        breaks.retain(|b| !(before.min(to)..=from.max(to)).contains(b));
        if to > first && to <= last {
            breaks.insert(to);
        }
        if to > from && to <= last {
            // As many pages before the break as there were, at the largest
            // scale that allows it.
            let fits = |scale: u16| {
                let page = PageSetup {
                    scale,
                    ..page.clone()
                };
                let pages = self.pages_with(sheet, &page, shaper);
                pages
                    .areas
                    .get(edge.area)
                    .is_none_or(|a| divisions(a, edge.axis).partition_point(|e| e.1 < to) <= at)
            };
            let now = page.scale;
            if !fits(now) {
                let (mut low, mut high) = (10, now);
                while high - low > 1 {
                    let middle = (low + high) / 2;
                    match fits(middle) {
                        true => low = middle,
                        false => high = middle,
                    }
                }
                page.scale = low;
            }
        }
        if page == s.page {
            return Ok(());
        }
        let part = SheetPart::PageSetup(Box::new(page));
        Ok(self.apply("Move page break", &[SheetOp::SetPart { sheet, part }])?)
    }
}

/// `r` without what is inside `hole`.
fn without(r: Rect, hole: Rect) -> Vec<Rect> {
    if !r.intersects(&hole) {
        return vec![r];
    }
    let mut out = Vec::new();
    let mut rest = r;
    if rest.top < hole.top {
        out.push(Rect {
            bottom: hole.top - 1,
            ..rest
        });
        rest.top = hole.top;
    }
    if rest.bottom > hole.bottom {
        out.push(Rect {
            top: hole.bottom + 1,
            ..rest
        });
        rest.bottom = hole.bottom;
    }
    if rest.left < hole.left {
        out.push(Rect {
            right: hole.left - 1,
            ..rest
        });
    }
    if rest.right > hole.right {
        out.push(Rect {
            left: hole.right + 1,
            ..rest
        });
    }
    out
}

/// Where `line` begins among those that show, `None` when that is not in
/// sight. `fixed` of them are frozen, and the others start with `from`.
fn edge_at(lines: &[(u32, f32, f32)], fixed: usize, from: u32, line: u32) -> Option<f32> {
    let i = lines.partition_point(|l| l.0 < line);
    match lines.get(i) {
        Some(l) if i < fixed || line >= from => Some(l.1),
        Some(_) => None,
        None => {
            let last = lines.last()?;
            (last.0 + 1 == line).then_some(last.1 + last.2)
        }
    }
}

impl SheetView {
    /// The pages, while they show.
    pub(crate) fn shown_pages(&self) -> Option<&Rc<SheetPages>> {
        let on = self.screen()?.view == SheetViewKind::PageBreaks;
        self.paged.pages.as_ref().filter(|_| on).map(|p| &p.1)
    }

    /// Divides the sheet into pages again when something changed.
    pub(crate) fn find_pages(&mut self) {
        if self
            .screen()
            .is_none_or(|s| s.view != SheetViewKind::PageBreaks)
        {
            return;
        }
        let key = (self.book.version(), self.sheet);
        if self.paged.pages.as_ref().is_some_and(|p| p.0 == key) {
            return;
        }
        if let Some(painter) = &self.drawings.painter {
            let pages = self.book.pages(self.sheet, painter.borrow().shaper());
            self.paged.pages = Some((key, Rc::new(pages)));
        }
    }

    /// Numbers and ends of the pages, above the cells.
    pub(crate) fn page_marks(&self, l: &Pane, window: &Window, d: &mut Vec<Draw>) {
        let Some(pages) = self.shown_pages() else {
            return;
        };
        let (Some(cols), Some(rows)) = (
            l.cols.first().zip(l.cols.last()),
            l.rows.first().zip(l.rows.last()),
        ) else {
            return;
        };
        let clip = l.clip;
        let seen = Rect {
            top: rows.0.0,
            bottom: rows.1.0,
            left: cols.0.0,
            right: cols.1.0,
        };
        let mut rest = vec![seen];
        for area in &pages.areas {
            rest = rest
                .into_iter()
                .flat_map(|r| without(r, area.range))
                .collect();
        }
        for b in rest.into_iter().filter_map(|r| l.rect_bounds(r)) {
            rect_quad(d, b, rgba(OUTSIDE), clip);
        }
        let mut before = 0;
        for area in &pages.areas {
            let (down, across) = (area.rows.len(), area.cols.len());
            let near = |list: &[(u32, u32)], from: u32, to: u32| {
                let a = list.partition_point(|s| s.1 < from);
                a..list.partition_point(|s| s.0 <= to).max(a)
            };
            for r in near(&area.rows, seen.top, seen.bottom) {
                for c in near(&area.cols, seen.left, seen.right) {
                    let cells = Rect {
                        top: area.rows[r].0,
                        bottom: area.rows[r].1,
                        left: area.cols[c].0,
                        right: area.cols[c].1,
                    };
                    let Some(b) = l.rect_bounds(cells) else {
                        continue;
                    };
                    let b = b.intersect(&clip);
                    let index = match pages.across {
                        true => r * across + c,
                        false => c * down + r,
                    };
                    let text = format!("Page {}", before + index + 1);
                    let high = (f32::from(b.size.width) / 5.0).min(f32::from(b.size.height) / 2.0);
                    if high < 8.0 {
                        continue;
                    }
                    let line =
                        crate::paint::plain_line(window, &text, high.min(48.0), rgba(NUMBER));
                    let high = high.min(48.0) * 1.3;
                    let at = b.center() - point(line.width / 2.0, px(high / 2.0));
                    d.push(Draw::Line(Box::new(line), at, clip, high));
                }
            }
            before += down * across;
            let Some(frame) = l.rect_bounds(area.range) else {
                continue;
            };
            for axis in [Axis::Rows, Axis::Cols] {
                for kind in self.edges(area, axis) {
                    let Some(at) = self.edge_place(l, axis, kind.line()) else {
                        continue;
                    };
                    let by_hand = match kind {
                        EdgeKind::Break(line) => self.is_by_hand(area, axis, line),
                        _ => true,
                    };
                    line_across(d, l, axis, at, frame, by_hand, BLUE, clip);
                }
            }
        }
        if let Some(drag) = self.page_drag()
            && let Some(area) = pages.areas.get(drag.edge.area)
            && let Some(frame) = l.rect_bounds(area.range)
            && let Some(at) = self.edge_place(l, drag.edge.axis, drag.to)
        {
            line_across(d, l, drag.edge.axis, at, frame, true, DRAGGED, clip);
        }
    }

    fn page_drag(&self) -> Option<PageDrag> {
        match self.drag {
            crate::view::Drag::Page(drag) => Some(drag),
            _ => None,
        }
    }

    fn edges(&self, area: &PageArea, axis: Axis) -> impl Iterator<Item = EdgeKind> {
        let (first, last) = span(area, axis);
        let breaks: Vec<EdgeKind> = divisions(area, axis)
            .iter()
            .skip(1)
            .map(|s| EdgeKind::Break(s.0))
            .collect();
        [EdgeKind::Start(first), EdgeKind::End(last + 1)]
            .into_iter()
            .chain(breaks)
    }

    fn is_by_hand(&self, area: &PageArea, axis: Axis, line: u32) -> bool {
        let list = divisions(area, axis);
        let i = list.partition_point(|s| s.1 < line);
        let after = i.checked_sub(1).map_or(0, |i| list[i].1 + 1);
        let page = self.page_setup();
        page.is_some_and(|p| !p.fit.on && p.breaks(axis).range(after..=line).next().is_some())
    }

    fn edge_place(&self, l: &Layout, axis: Axis, line: u32) -> Option<f32> {
        match axis {
            Axis::Rows => edge_at(&l.rows, l.fixed.1, l.from.1, line),
            Axis::Cols => edge_at(&l.cols, l.fixed.0, l.from.0, line),
        }
    }

    /// The ends in sight with the strip where the mouse takes them.
    pub(crate) fn page_edges(&self) -> Vec<(PageEdge, Bounds<Pixels>)> {
        let (Some(pages), Some(l)) = (self.shown_pages(), &self.layout) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (i, area) in pages.areas.iter().enumerate() {
            // Those of a frozen part and of the one that scrolls.
            let frame = l
                .split_up()
                .iter()
                .filter_map(|(pane, clip)| Some(pane.rect_bounds(area.range)?.intersect(clip)))
                .reduce(|a, b| a.union(&b));
            let Some(frame) = frame else { continue };
            for axis in [Axis::Rows, Axis::Cols] {
                for kind in self.edges(area, axis) {
                    let Some(at) = self.edge_place(l, axis, kind.line()) else {
                        continue;
                    };
                    let edge = PageEdge {
                        area: i,
                        axis,
                        kind,
                    };
                    let strip = match axis {
                        Axis::Rows => l.abs(0.0, at - 3.0, 0.0, 6.0),
                        Axis::Cols => l.abs(at - 3.0, 0.0, 6.0, 0.0),
                    };
                    let strip = match axis {
                        Axis::Rows => Bounds::new(
                            point(frame.origin.x, strip.origin.y),
                            size(frame.size.width, strip.size.height),
                        ),
                        Axis::Cols => Bounds::new(
                            point(strip.origin.x, frame.origin.y),
                            size(strip.size.width, frame.size.height),
                        ),
                    };
                    out.push((edge, strip.intersect(&l.cells_clip())));
                }
            }
        }
        // Breaks first: they win over the end of the area at the same place.
        out.sort_by_key(|(e, _)| !matches!(e.kind, EdgeKind::Break(_)));
        out
    }

    /// Takes hold of the end of a page under the mouse.
    pub(crate) fn take_page_edge(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let edges = self.page_edges();
        let Some((edge, _)) = edges.into_iter().find(|(_, b)| b.contains(&at)) else {
            return false;
        };
        if !self.finish_edit(cx) {
            return true;
        }
        let to = edge.kind.line();
        self.drag = crate::view::Drag::Page(PageDrag { edge, to });
        cx.notify();
        true
    }

    pub(crate) fn drag_page_edge(
        &mut self,
        drag: PageDrag,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        // Scrolls when the mouse is outside.
        self.cell_toward(at);
        let Some(l) = &self.layout else { return };
        let local = at - l.bounds.origin;
        let (lines, at) = match drag.edge.axis {
            Axis::Rows => (&l.rows, f32::from(local.y)),
            Axis::Cols => (&l.cols, f32::from(local.x)),
        };
        let near = lines
            .iter()
            .flat_map(|&(line, start, size)| [(line, start), (line + 1, start + size)])
            .min_by(|a, b| (a.1 - at).abs().total_cmp(&(b.1 - at).abs()));
        let to = near.map_or(drag.to, |n| n.0);
        if to != drag.to {
            self.drag = crate::view::Drag::Page(PageDrag { to, ..drag });
        }
        cx.notify();
    }

    pub(crate) fn drop_page_edge(&mut self, drag: PageDrag, cx: &mut Context<Self>) {
        let (Some(pages), Some(painter)) =
            (self.shown_pages().cloned(), self.drawings.painter.clone())
        else {
            return;
        };
        let painter = painter.borrow();
        let moved =
            self.book
                .move_page_edge(self.sheet, &pages, drag.edge, drag.to, painter.shaper());
        self.message = moved.err().map(|e| short_message(&e));
        self.after_book_change(cx);
    }

    /// Reads the picture behind the cells when it changed.
    pub(crate) fn load_background(&mut self, cx: &App) {
        let bytes = self.screen().and_then(|s| s.background.clone());
        let key = bytes.as_ref().map(|b| (b.as_ptr() as usize, b.len()));
        if self.paged.behind.as_ref().map(|b| b.0) == key {
            return;
        }
        self.paged.behind = bytes.zip(key).map(|(bytes, key)| {
            let image = picture_format(&bytes)
                .map(|format| Image::from_bytes(format, bytes.to_vec()))
                .and_then(|image| image.to_image_data(cx.svg_renderer()).ok());
            (key, image)
        });
    }

    /// The picture behind the cells, side by side over the window.
    pub(crate) fn background(&self, l: &Layout, d: &mut Vec<Draw>) {
        let Some(image) = self.paged.behind.as_ref().and_then(|b| b.1.as_ref()) else {
            return;
        };
        let clip = l.cells_clip();
        let (w, h) = (
            f32::from(clip.size.width).max(1.0),
            f32::from(clip.size.height).max(1.0),
        );
        let pixels = image.size(0);
        let zoom = self.zoom();
        let (mut tw, mut th) = (
            (pixels.width.0.max(1) as f32 * zoom).max(1.0),
            (pixels.height.0.max(1) as f32 * zoom).max(1.0),
        );
        // A tiny picture is drawn larger rather than thousands of times.
        let tiles = (w / tw).ceil() * (h / th).ceil();
        if tiles > MAX_TILES {
            let grow = (tiles / MAX_TILES).sqrt().ceil();
            (tw, th) = (tw * grow, th * grow);
        }
        for down in 0..(h / th).ceil() as u32 {
            for across in 0..(w / tw).ceil() as u32 {
                let corner = point(px(across as f32 * tw), px(down as f32 * th));
                let b = Bounds::new(clip.origin + corner, size(px(tw), px(th)));
                d.push(Draw::Picture(image.clone(), b, clip));
            }
        }
    }
}

impl PageEdge {
    pub(crate) fn cursor(&self) -> CursorStyle {
        match self.axis {
            Axis::Rows => CursorStyle::ResizeUpDown,
            Axis::Cols => CursorStyle::ResizeLeftRight,
        }
    }
}

/// A line over the pages: whole when set by hand, else dashed.
#[allow(clippy::too_many_arguments)]
fn line_across(
    d: &mut Vec<Draw>,
    l: &Layout,
    axis: Axis,
    at: f32,
    frame: Bounds<Pixels>,
    whole: bool,
    color: u32,
    clip: Bounds<Pixels>,
) {
    let frame = frame.intersect(&clip);
    let (start, long) = match axis {
        Axis::Rows => (frame.origin.x, frame.size.width),
        Axis::Cols => (frame.origin.y, frame.size.height),
    };
    let pattern: &[f32] = if whole { &[] } else { &[8.0, 5.0] };
    let place = l.abs(at - 1.5, at - 1.5, 3.0, 3.0);
    for (from, len) in dashes(pattern, f32::from(long)) {
        let b = match axis {
            Axis::Rows => Bounds::new(
                point(start + px(from), place.origin.y),
                size(px(len), px(3.)),
            ),
            Axis::Cols => Bounds::new(
                point(place.origin.x, start + px(from)),
                size(px(3.), px(len)),
            ),
        };
        rect_quad(d, b, rgba(color), clip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(top: u32, left: u32, bottom: u32, right: u32) -> Rect {
        Rect {
            top,
            left,
            bottom,
            right,
        }
    }

    #[test]
    fn what_is_left_around_an_area_covers_the_rest_once() {
        let all = rect(0, 0, 9, 9);
        for hole in [
            rect(2, 3, 5, 6),
            rect(0, 0, 4, 9),
            rect(8, 8, 20, 20),
            rect(0, 0, 9, 9),
            rect(30, 30, 40, 40),
        ] {
            let rest = without(all, hole);
            for row in 0..10 {
                for col in 0..10 {
                    let at = ed_model::sheet::CellRef { row, col };
                    let times = rest.iter().filter(|r| r.contains(at)).count();
                    assert_eq!(times, usize::from(!hole.contains(at)), "{hole:?} {at:?}");
                }
            }
        }
    }

    #[test]
    fn an_edge_is_where_its_line_begins() {
        // One frozen line, then from line 5 on.
        let lines = [(0, 20.0, 10.0), (5, 30.0, 10.0), (7, 40.0, 10.0)];
        assert_eq!(edge_at(&lines, 1, 5, 0), Some(20.0));
        assert_eq!(edge_at(&lines, 1, 5, 3), None);
        assert_eq!(edge_at(&lines, 1, 5, 5), Some(30.0));
        // Line 6 is hidden.
        assert_eq!(edge_at(&lines, 1, 5, 6), Some(40.0));
        assert_eq!(edge_at(&lines, 1, 5, 8), Some(50.0));
        assert_eq!(edge_at(&lines, 1, 5, 9), None);
    }
}
