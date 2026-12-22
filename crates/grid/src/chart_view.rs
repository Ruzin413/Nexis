//! Charts and pictures over the cells: where they are, drawing them, and
//! moving and sizing them with the mouse.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use ed_chart::{Chart, Options};
use ed_model::sheet::{Anchor, CellRef, Corner, DrawingKind, SheetDrawing};
use ed_model::sheet_ops::{MAX_COLS, MAX_ROWS};
use ed_render::{DisplayList, Scale};
use ed_text::Shaper;
use gpui::{
    App, Bounds, Context, CursorStyle, Image, ImageFormat, Pixels, Point, RenderImage, Window,
    point, px, size,
};

use crate::format::format_number;
use crate::paint::{Layout, Pane, zoomed};
use crate::view::{Drag, SheetView, short_message};

/// Draws the engine's display lists in the window. The app has one.
pub trait ListPainter {
    fn shaper(&self) -> &dyn Shaper;
    fn paint(
        &mut self,
        list: &DisplayList,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    );
}

pub(crate) type SharedPainter = Rc<std::cell::RefCell<dyn ListPainter>>;

const EMU_PER_PX: f32 = 9525.0;
/// The size Excel gives a new chart, in pixels.
const NEW_SIZE: (f32, f32) = (480.0, 288.0);
/// Smallest side a drawing can be dragged to.
const MIN_SIDE: f32 = 16.0;
/// Half the side of a handle.
const HANDLE: f32 = 4.0;

/// Which sides a drag moves: -1 the left or top one, 1 the right or bottom
/// one. (0, 0) moves the whole drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Edge {
    pub x: i8,
    pub y: i8,
}

impl Edge {
    const ALL: [Edge; 8] = {
        const fn e(x: i8, y: i8) -> Edge {
            Edge { x, y }
        }
        [
            e(-1, -1),
            e(1, -1),
            e(-1, 1),
            e(1, 1),
            e(0, -1),
            e(0, 1),
            e(-1, 0),
            e(1, 0),
        ]
    };

    pub fn cursor(self) -> CursorStyle {
        match (self.x, self.y) {
            (0, 0) => CursorStyle::PointingHand,
            (0, _) => CursorStyle::ResizeUpDown,
            (_, 0) => CursorStyle::ResizeLeftRight,
            (x, y) if x == y => CursorStyle::ResizeUpLeftDownRight,
            _ => CursorStyle::ResizeUpRightDownLeft,
        }
    }
}

/// A drawing on screen: where it is in the window, off screen parts
/// included, and the part of the grid that shows it.
#[derive(Clone, Debug)]
pub(crate) struct Placed {
    pub index: usize,
    pub area: Bounds<Pixels>,
    pub clip: Bounds<Pixels>,
    pane: usize,
}

impl Placed {
    fn handles(&self) -> impl Iterator<Item = (Edge, Bounds<Pixels>)> + use<> {
        let (c, half) = (self.area.center(), self.area.size / 2.0);
        Edge::ALL.into_iter().map(move |e| {
            let at = c + point(half.width * f32::from(e.x), half.height * f32::from(e.y));
            let corner = at - point(px(HANDLE), px(HANDLE));
            (
                e,
                Bounds::new(corner, size(px(HANDLE * 2.0), px(HANDLE * 2.0))),
            )
        })
    }
}

struct Drawn {
    chart: Arc<Chart>,
    /// At 100%.
    size: (f32, f32),
    zoom: f32,
    list: Rc<DisplayList>,
}

/// What the view keeps for its drawings.
#[derive(Default)]
pub(crate) struct Drawings {
    pub painter: Option<SharedPainter>,
    /// From the last frame, the one on top last.
    pub placed: Vec<Placed>,
    /// The selected one.
    pub picked: Option<usize>,
    /// A chart as the open dialog would change it.
    pub preview: Option<(usize, Arc<Chart>)>,
    charts: HashMap<(usize, usize), Drawn>,
    /// Decoded pictures by the address and length of their file.
    pictures: HashMap<(usize, usize), Option<Arc<RenderImage>>>,
}

impl Drawings {
    /// Forgets the drawings of the workbook before.
    pub fn clear(&mut self) {
        *self = Drawings {
            painter: self.painter.take(),
            ..Drawings::default()
        };
    }
}

pub(crate) enum Face {
    List(Rc<DisplayList>, SharedPainter),
    Picture(Arc<RenderImage>),
    /// Cannot be drawn.
    Blank,
}

fn picture_format(bytes: &[u8]) -> Option<ImageFormat> {
    Some(match bytes {
        [0x89, b'P', b'N', b'G', ..] => ImageFormat::Png,
        [0xff, 0xd8, ..] => ImageFormat::Jpeg,
        [b'G', b'I', b'F', ..] => ImageFormat::Gif,
        [b'B', b'M', ..] => ImageFormat::Bmp,
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => ImageFormat::Webp,
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => ImageFormat::Tiff,
        _ => return None,
    })
}

/// `area` after its sides in `edge` moved by `by`.
fn dragged(area: Bounds<Pixels>, edge: Edge, by: Point<Pixels>) -> Bounds<Pixels> {
    if edge == (Edge { x: 0, y: 0 }) {
        return Bounds::new(area.origin + by, area.size);
    }
    let least = px(MIN_SIDE);
    let side = |from: Pixels, len: Pixels, edge: i8, by: Pixels| match edge {
        -1 => {
            let by = by.min(len - least);
            (from + by, len - by)
        }
        1 => (from, (len + by).max(least)),
        _ => (from, len),
    };
    let (x, w) = side(area.origin.x, area.size.width, edge.x, by.x);
    let (y, h) = side(area.origin.y, area.size.height, edge.y, by.y);
    Bounds::new(point(x, y), size(w, h))
}

fn emu(pixels: f32) -> i64 {
    (f64::from(pixels) * f64::from(EMU_PER_PX)).round() as i64
}

fn pixels(emu: i64) -> f32 {
    (emu as f64 / f64::from(EMU_PER_PX)) as f32
}

/// From a line's place, `offset` further, back to the line it falls in and
/// the rest. `size` gives each line's size; the first line shown is `from`.
fn line_at(offset: f32, from: u32, count: u32, size: impl Fn(u32) -> f32) -> (u32, f32) {
    let (mut line, mut rest) = (from, offset);
    while rest < 0.0 {
        if line == 0 {
            return (0, 0.0);
        }
        line -= 1;
        rest += size(line);
    }
    while line + 1 < count {
        let s = size(line);
        if rest < s {
            break;
        }
        rest -= s;
        line += 1;
    }
    (line, rest)
}

impl SheetView {
    /// Gives the view what draws its charts.
    pub fn set_painter(&mut self, painter: impl ListPainter + 'static) {
        self.drawings.painter = Some(Rc::new(std::cell::RefCell::new(painter)));
    }

    /// The top of `row` in a pane, or `None` when it is further than `far`
    /// above it.
    fn row_top(&mut self, l: &Layout, row: u32, far: f32, window: &Window) -> Option<f32> {
        let (first, last) = (l.rows.first()?, l.rows.last()?);
        if row >= first.0 {
            let i = l.rows.partition_point(|r| r.0 < row);
            if let Some(r) = l.rows.get(i) {
                return Some(r.1);
            }
            let below = (last.0 + 1..row).map(|r| self.row_h(r, window));
            return Some(last.1 + last.2 + below.sum::<f32>());
        }
        let mut up = 0.0;
        for r in (row..first.0).rev() {
            up += self.row_h(r, window);
            if up > far {
                return None;
            }
        }
        Some(first.1 - up)
    }

    fn col_start(&self, l: &Layout, col: u32, far: f32) -> Option<f32> {
        let (first, last) = (l.cols.first()?, l.cols.last()?);
        if col >= first.0 {
            let i = l.cols.partition_point(|c| c.0 < col);
            if let Some(c) = l.cols.get(i) {
                return Some(c.1);
            }
            let past = (last.0 + 1..col).map(|c| self.col_w(c));
            return Some(last.1 + last.2 + past.sum::<f32>());
        }
        let mut before = 0.0;
        for c in (col..first.0).rev() {
            before += self.col_w(c);
            if before > far {
                return None;
            }
        }
        Some(first.1 - before)
    }

    /// Where an anchor is in a pane, or `None` when it is out of view.
    fn place(&mut self, l: &Layout, a: &Anchor, window: &Window) -> Option<Bounds<Pixels>> {
        let (from, to) = match *a {
            Anchor::Cells { from, to, .. } => (from, Err(to)),
            Anchor::Cell {
                from,
                width,
                height,
            } => (from, Ok((width, height))),
            Anchor::Sheet {
                x,
                y,
                width,
                height,
            } => (
                Corner {
                    cell: CellRef { row: 0, col: 0 },
                    dx: x,
                    dy: y,
                },
                Ok((width, height)),
            ),
        };
        let (last_row, last_col) = (l.rows.last()?.0, l.cols.last()?.0);
        if from.cell.row > last_row || from.cell.col > last_col {
            return None;
        }
        let zoom = self.zoom();
        let pixels = |emu| pixels(emu) * zoom;
        // Offsets in a cell end with the cell.
        let (dx, dy) = (pixels(from.dx).max(0.0), pixels(from.dy).max(0.0));
        let (x, y, w, h) = match to {
            Ok((width, height)) => {
                let (w, h) = (pixels(width).max(1.0), pixels(height).max(1.0));
                let x = self.col_start(l, from.cell.col, dx + w)? + dx;
                let y = self.row_top(l, from.cell.row, dy + h, window)? + dy;
                (x, y, w, h)
            }
            Err(to) => {
                if to.cell.row < l.rows.first()?.0 || to.cell.col < l.cols.first()?.0 {
                    return None;
                }
                let all = f32::INFINITY;
                let x = self.col_start(l, from.cell.col, all)? + dx.min(self.col_w(from.cell.col));
                let row_h = self.row_h(from.cell.row, window);
                let y = self.row_top(l, from.cell.row, all, window)? + dy.min(row_h);
                let right = pixels(to.dx).clamp(0.0, self.col_w(to.cell.col));
                let right = self.col_start(l, to.cell.col, all)? + right;
                let bottom = pixels(to.dy).clamp(0.0, self.row_h(to.cell.row, window));
                let bottom = self.row_top(l, to.cell.row, all, window)? + bottom;
                (x, y, right - x, bottom - y)
            }
        };
        let area = Bounds::new(
            l.bounds.origin + point(px(x), px(y)),
            size(px(w.max(0.0)), px(h.max(0.0))),
        );
        // Hidden rows or columns can leave nothing of it.
        (w >= 1.0 && h >= 1.0).then_some(area)
    }

    /// The drawings one pane shows, from back to front.
    pub(crate) fn place_drawings(&mut self, pane: usize, l: &Pane, window: &Window) -> Vec<Placed> {
        let anchors: Vec<Anchor> = self
            .book
            .drawings(self.sheet)
            .iter()
            .map(|d| d.anchor)
            .collect();
        let mut out = Vec::new();
        for (index, anchor) in anchors.iter().enumerate() {
            let Some(area) = self.place(l, anchor, window) else {
                continue;
            };
            let on_screen = |b: Bounds<Pixels>| b.intersects(&l.clip);
            if on_screen(area) || self.is_dragged(index) {
                out.push(Placed {
                    index,
                    area,
                    clip: l.clip,
                    pane,
                });
            }
        }
        out
    }

    fn is_dragged(&self, index: usize) -> bool {
        matches!(self.drag, Drag::Drawing { index: i, .. } if i == index)
    }

    /// Where a drawing shows while it is dragged.
    pub(crate) fn shown_area(&self, p: &Placed) -> Bounds<Pixels> {
        match self.drag {
            Drag::Drawing {
                index, edge, by, ..
            } if index == p.index => dragged(p.area, edge, by),
            _ => p.area,
        }
    }

    pub(crate) fn handles_of(&self, p: &Placed) -> Vec<Bounds<Pixels>> {
        let shown = Placed {
            area: self.shown_area(p),
            ..p.clone()
        };
        shown.handles().map(|(_, b)| b).collect()
    }

    /// Where the mouse takes hold of a drawing: all of it, then the handles
    /// of the selected one.
    pub(crate) fn drawing_grips(&self) -> Vec<(Edge, Bounds<Pixels>)> {
        let whole = Edge { x: 0, y: 0 };
        let mut out = Vec::new();
        for p in &self.drawings.placed {
            out.push((whole, p.area.intersect(&p.clip)));
        }
        for p in &self.drawings.placed {
            if self.drawings.picked == Some(p.index) {
                out.extend(p.handles().map(|(e, b)| (e, b.intersect(&p.clip))));
            }
        }
        out
    }

    /// What to draw for a drawing that is this large on the screen.
    pub(crate) fn face(&mut self, index: usize, w: f32, h: f32) -> Option<Face> {
        let sheet = self.sheet;
        match &self.book.drawings(sheet).get(index)?.kind {
            DrawingKind::Other | DrawingKind::Shape(_) => None,
            DrawingKind::Picture(bytes) => {
                let key = (bytes.as_ptr() as usize, bytes.len());
                let image = self.drawings.pictures.get(&key).cloned().flatten();
                Some(image.map_or(Face::Blank, Face::Picture))
            }
            DrawingKind::Chart(_) => {
                let preview = self.drawings.preview.as_ref();
                let preview = preview.filter(|p| p.0 == index).map(|p| p.1.clone());
                let chart = preview.or_else(|| self.book.chart(sheet, index));
                let (Some(painter), Some(chart)) = (self.drawings.painter.clone(), chart) else {
                    return Some(Face::Blank);
                };
                // Laid out at 100%, so that nothing moves in it.
                let zoom = self.zoom();
                let size = ((w / zoom).round(), (h / zoom).round());
                if let Some(d) = self.drawings.charts.get(&(sheet, index))
                    && Arc::ptr_eq(&d.chart, &chart)
                    && d.size == size
                    && d.zoom == zoom
                {
                    return Some(Face::List(d.list.clone(), painter));
                }
                let mut list = self.draw_chart(&chart, &painter, size.0, size.1);
                if zoom != 1.0 {
                    let scale = Scale {
                        s: zoom,
                        dx: 0.0,
                        dy: 0.0,
                    };
                    list.items = scale.items(&list.items);
                }
                let list = Rc::new(list);
                let drawn = Drawn {
                    chart,
                    size,
                    zoom,
                    list: list.clone(),
                };
                self.drawings.charts.insert((sheet, index), drawn);
                Some(Face::List(list, painter))
            }
        }
    }

    pub(crate) fn draw_chart(
        &self,
        chart: &Chart,
        painter: &SharedPainter,
        w: f32,
        h: f32,
    ) -> DisplayList {
        let date1904 = chart.date1904 || self.book.workbook().date1904;
        let format = |n: f64, code: &str| {
            let shown = format_number(n, code, date1904).text;
            shown.unwrap_or_else(|| ed_formula::number_to_text(n))
        };
        let options = Options {
            format: &format,
            ..Options::default()
        };
        ed_chart::draw(chart, painter.borrow().shaper(), &options, w, h).list
    }

    /// Decodes the pictures of this sheet that were not needed before.
    pub(crate) fn load_pictures(&mut self, cx: &App) {
        for d in self.book.drawings(self.sheet) {
            let DrawingKind::Picture(bytes) = &d.kind else {
                continue;
            };
            let key = (bytes.as_ptr() as usize, bytes.len());
            self.drawings.pictures.entry(key).or_insert_with(|| {
                let image = Image::from_bytes(picture_format(bytes)?, bytes.to_vec());
                image.to_image_data(cx.svg_renderer()).ok()
            });
        }
    }

    /// The drawing at `pos` and the sides a drag from there moves.
    pub(crate) fn drawing_at(&self, pos: Point<Pixels>) -> Option<(usize, Edge)> {
        let on = |p: &&Placed| p.clip.contains(&pos);
        if let Some(picked) = self.drawings.picked {
            let same = self.drawings.placed.iter().filter(|p| p.index == picked);
            for p in same.filter(on) {
                let reach = |b: Bounds<Pixels>| b.dilate(px(2.0)).contains(&pos);
                if let Some((edge, _)) = p.handles().find(|(_, b)| reach(*b)) {
                    return Some((picked, edge));
                }
            }
        }
        let drawn = |i: usize| {
            let d = self.book.drawings(self.sheet).get(i);
            d.is_some_and(|d| d.kind != DrawingKind::Other)
        };
        let mut hit = self.drawings.placed.iter().rev().filter(on);
        hit.find(|p| p.area.contains(&pos) && drawn(p.index))
            .map(|p| (p.index, Edge { x: 0, y: 0 }))
    }

    /// The height of a row on the screen, without measuring one that was
    /// never shown.
    fn known_row_h(&self, row: u32) -> f32 {
        zoomed(self.known_row_px(row), self.zoom())
    }

    fn known_row_px(&self, row: u32) -> f32 {
        let Some(s) = self.book.sheet(self.sheet) else {
            return crate::view::ROW_H;
        };
        if s.hidden_rows.contains(row) {
            return 0.0;
        }
        match s.row_heights.get(row) {
            Some(points) => (points * 96.0 / 72.0).round() as f32,
            None => self.heights.known(row),
        }
    }

    /// The cell corner at a point relative to the grid, not above or left of
    /// the first cell.
    fn corner_at(&self, l: &Layout, x: f32, y: f32) -> Option<Corner> {
        let (row, col) = (l.rows.first()?, l.cols.first()?);
        let (r, dy) = line_at(y - row.1, row.0, MAX_ROWS, |r| self.known_row_h(r));
        let (c, dx) = line_at(x - col.1, col.0, MAX_COLS, |c| self.col_w(c));
        Some(Corner {
            cell: CellRef { row: r, col: c },
            dx: emu(dx / self.zoom()),
            dy: emu(dy / self.zoom()),
        })
    }

    /// The anchor that puts a drawing at `area` of a pane.
    fn anchor_at(&self, l: &Layout, old: &Anchor, area: Bounds<Pixels>) -> Option<Anchor> {
        let local = area.origin - l.bounds.origin;
        let (x, y) = (f32::from(local.x), f32::from(local.y));
        let (w, h) = (f32::from(area.size.width), f32::from(area.size.height));
        let from = self.corner_at(l, x, y)?;
        let zoom = self.zoom();
        let pixels = |emu| pixels(emu) * zoom;
        let emu = |px: f32| emu(px / zoom);
        Some(match *old {
            Anchor::Cells { sized, .. } => {
                // Pushed back into the sheet it keeps its size.
                let left = self.col_start(l, from.cell.col, f32::INFINITY)? + pixels(from.dx);
                let first = l.rows.first()?;
                let above = (from.cell.row..first.0).map(|r| self.known_row_h(r));
                let inside = (first.0..from.cell.row).map(|r| self.known_row_h(r));
                let top = first.1 - above.sum::<f32>() + inside.sum::<f32>() + pixels(from.dy);
                Anchor::Cells {
                    from,
                    to: self.corner_at(l, left.max(x) + w, top.max(y) + h)?,
                    sized,
                }
            }
            Anchor::Cell { .. } => Anchor::Cell {
                from,
                width: emu(w),
                height: emu(h),
            },
            Anchor::Sheet { .. } => {
                let above = (0..from.cell.row).map(|r| self.known_row_h(r)).sum::<f32>();
                let before = (0..from.cell.col).map(|c| self.col_w(c)).sum::<f32>();
                Anchor::Sheet {
                    x: emu(before) + from.dx,
                    y: emu(above) + from.dy,
                    width: emu(w),
                    height: emu(h),
                }
            }
        })
    }

    /// Ends a drag of a drawing: it stays where it was dropped.
    pub(crate) fn drop_drawing(
        &mut self,
        index: usize,
        edge: Edge,
        by: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if by == Point::default() {
            return self.done(cx);
        }
        let list = self.book.drawings(self.sheet);
        let placed = self.drawings.placed.iter().find(|p| p.index == index);
        let anchor = placed.zip(self.layout.as_ref()).and_then(|(p, l)| {
            let (pane, _) = l.split_up().into_iter().nth(p.pane)?;
            self.anchor_at(&pane, &list.get(index)?.anchor, dragged(p.area, edge, by))
        });
        if let Some(anchor) = anchor {
            let mut list = list.to_vec();
            list[index].anchor = anchor;
            let label = match edge {
                Edge { x: 0, y: 0 } => "Move",
                _ => "Resize",
            };
            self.change_drawings(label, list, cx);
        }
        self.done(cx);
    }

    fn change_drawings(&mut self, label: &str, list: Vec<SheetDrawing>, cx: &mut Context<Self>) {
        let result = self.book.set_drawings(label, self.sheet, list);
        self.message = result.err().map(|e| short_message(&e));
        self.after_book_change(cx);
    }

    /// Whether a chart or picture is selected.
    pub fn has_drawing(&self) -> bool {
        let all = self.book.drawings(self.sheet).len();
        self.drawings.picked.is_some_and(|i| i < all)
    }

    /// Deletes the selected chart or picture.
    pub fn delete_drawing(&mut self, cx: &mut Context<Self>) {
        let mut list = self.book.drawings(self.sheet).to_vec();
        if let Some(i) = self.drawings.picked.take()
            && i < list.len()
        {
            list.remove(i);
            self.change_drawings("Delete chart", list, cx);
        }
        self.done(cx);
    }

    /// Puts the selected chart or picture over or behind the others.
    pub fn order_drawing(&mut self, front: bool, cx: &mut Context<Self>) {
        let mut list = self.book.drawings(self.sheet).to_vec();
        if let Some(i) = self.drawings.picked
            && i < list.len()
        {
            let d = list.remove(i);
            let to = if front { list.len() } else { 0 };
            list.insert(to, d);
            self.drawings.picked = Some(to);
            self.change_drawings("Order", list, cx);
        }
        self.done(cx);
    }

    /// Makes a chart of the selected cells in the middle of the window.
    pub fn insert_chart(&mut self, kind: impl Into<ed_chart::Kind>, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let Some((l, clip)) = self.layout.as_ref().and_then(|l| l.split_up().pop()) else {
            return;
        };
        let zoom = self.zoom();
        let new = size(px(NEW_SIZE.0 * zoom), px(NEW_SIZE.1 * zoom));
        let free = clip.size - new;
        let by = point(free.width.max(px(0.)) / 2.0, free.height.max(px(0.)) / 2.0);
        // Several new ones do not hide each other.
        let step = px(20.0 * (self.book.drawings(self.sheet).len() % 8) as f32);
        let area = Bounds::new(clip.origin + by + point(step, step), new);
        let zero = Corner {
            cell: CellRef { row: 0, col: 0 },
            dx: 0,
            dy: 0,
        };
        let cells = Anchor::Cells {
            from: zero,
            to: zero,
            sized: true,
        };
        let Some(anchor) = self.anchor_at(&l, &cells, area) else {
            return;
        };
        let r = self.rect();
        match self.book.add_chart(self.sheet, r, kind, anchor) {
            Ok(index) => {
                self.message = None;
                self.after_book_change(cx);
                self.drawings.picked = Some(index);
            }
            Err(e) => self.message = Some(e),
        }
        self.done(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_found_from_the_first_one_shown() {
        // Every line 20 high, the third one hidden.
        let size = |i: u32| if i == 2 { 0.0 } else { 20.0 };
        assert_eq!(line_at(5.0, 0, 100, size), (0, 5.0));
        assert_eq!(line_at(45.0, 0, 100, size), (3, 5.0));
        assert_eq!(line_at(-5.0, 3, 100, size), (1, 15.0));
        assert_eq!(line_at(-500.0, 3, 100, size), (0, 0.0));
        assert_eq!(line_at(1e4, 0, 4, size).0, 3);
    }

    #[test]
    fn sides_stop_before_they_meet() {
        let area = Bounds::new(point(px(100.), px(100.)), size(px(50.), px(40.)));
        let by = point(px(200.), px(-10.));
        let left = dragged(area, Edge { x: -1, y: 0 }, by);
        assert_eq!(left.right(), area.right());
        assert_eq!(left.size.width, px(MIN_SIDE));
        assert_eq!(left.size.height, area.size.height);
        let moved = dragged(area, Edge { x: 0, y: 0 }, by);
        assert_eq!(moved.origin, point(px(300.), px(90.)));
        assert_eq!(moved.size, area.size);
    }
}
