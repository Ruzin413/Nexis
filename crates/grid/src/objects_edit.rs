//! What the ribbon, the keys and the clipboard do to the objects over the
//! cells.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use ed_model::doc::{Color, Emu};
use ed_model::sheet::{Anchor, CellRef, Corner, DrawingKind, SheetDrawing};
use ed_model::slides::{Fill, ShapeKind, SlideError, TextAnchor, Transform};
use ed_render::Rect as Box2;
use ed_slides::{NewShape, TextState};
use gpui::{Bounds, ClipboardEntry, ClipboardItem, Context, point, px, size};

use crate::chart_view::line_at;
use crate::nav::Dir;
use crate::objects::{
    MediaMap, Stage, emu, exchanged, kind_of, link_of, new_picture, new_shape, on_side, shape_of,
    stage, staged,
};
use crate::objects_fancy::DIAGRAM_NAME;
use crate::view::SheetView;
use ed_model::sheet_ops::{MAX_COLS, MAX_ROWS};

/// How far a pasted object goes from the one it was copied from.
const AWAY: i64 = 20 * 9525;
/// Most drawings a sheet gets here.
const MOST: usize = 65_000;

/// Objects that were copied, and the mark on the clipboard that says so.
pub(crate) struct Copied {
    mark: String,
    sheet: usize,
    list: Vec<SheetDrawing>,
    /// How often they were pasted beside themselves.
    times: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectSort {
    Picture,
    Chart,
    Shape,
    TextBox,
    Line,
    Group,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectOrder {
    Forward,
    ToFront,
    Backward,
    ToBack,
}

/// The selected objects, for the ribbon. Looks are those of the first one.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectState {
    pub sort: ObjectSort,
    pub count: usize,
    pub can_group: bool,
    pub can_ungroup: bool,
    pub typing: bool,
    pub takes_text: bool,
    pub fill: Option<Color>,
    pub outline: Option<Color>,
    /// Width of the outline.
    pub weight: Option<Emu>,
    pub dash: Option<String>,
    /// Arrows at the ends of a line.
    pub arrows: Option<[bool; 2]>,
    /// Width and height.
    pub size: (Emu, Emu),
    /// In 60,000ths of a degree, clockwise.
    pub rotation: i32,
    pub text: TextState,
    /// Where the text stands in the shape.
    pub anchor: TextAnchor,
    pub description: String,
    pub link: Option<String>,
}

/// Where each of `count` objects goes when the chosen ones change their
/// place in the pile: the old places in the new order.
fn piled(count: usize, chosen: &[usize], how: ObjectOrder) -> Vec<usize> {
    let is = |i: &usize| chosen.contains(i);
    let mut all: Vec<usize> = (0..count).collect();
    match how {
        ObjectOrder::ToFront => all.sort_by_key(is),
        ObjectOrder::ToBack => all.sort_by_key(|i| !is(i)),
        ObjectOrder::Forward => {
            for i in (1..count).rev() {
                if is(&all[i - 1]) && !is(&all[i]) {
                    all.swap(i - 1, i);
                }
            }
        }
        ObjectOrder::Backward => {
            for i in 1..count {
                if is(&all[i]) && !is(&all[i - 1]) {
                    all.swap(i - 1, i);
                }
            }
        }
    }
    all
}

/// "Rectangle 12" is "Rectangle" and 12.
fn numbered(name: &str) -> (&str, u32) {
    let text = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let number = name[text.len()..].parse().unwrap_or(0);
    (text.trim_end(), number)
}

/// The places of `count` objects after the one at `from` went to `to`.
pub(crate) fn moved_to(count: usize, from: usize, to: usize) -> Vec<usize> {
    let mut all: Vec<usize> = (0..count).collect();
    let one = all.remove(from);
    all.insert(to, one);
    all
}

/// The corner where an anchor starts.
pub(crate) fn corner_of(anchor: &Anchor) -> Corner {
    match *anchor {
        Anchor::Cells { from, .. } | Anchor::Cell { from, .. } => from,
        Anchor::Sheet { x, y, .. } => Corner {
            cell: CellRef { row: 0, col: 0 },
            dx: x,
            dy: y,
        },
    }
}

/// All drawings after a change, and which are selected then.
type Changed = (Vec<SheetDrawing>, Vec<usize>);

impl SheetView {
    // ---- Places, in EMU at 100% ----

    /// The cell that places of these objects are counted from: near them,
    /// so that nobody has to add up a million rows.
    pub(crate) fn base_of(&self, list: &[usize]) -> CellRef {
        let all = self.book.drawings(self.sheet);
        let cells = list.iter().filter_map(|i| all.get(*i));
        let cells = cells.map(|d| corner_of(&d.anchor).cell);
        let least = |a: CellRef, b: CellRef| CellRef {
            row: a.row.min(b.row),
            col: a.col.min(b.col),
        };
        cells.reduce(least).unwrap_or(CellRef { row: 0, col: 0 })
    }

    /// How far a corner is from the start of the cell `base`.
    fn span(&self, base: CellRef, c: Corner) -> (i64, i64) {
        let sum = |from: u32, to: u32, size: &dyn Fn(u32) -> f32| -> i64 {
            let all = |a: u32, b: u32| (a..b).map(|i| emu(size(i))).sum::<i64>();
            match from <= to {
                true => all(from, to),
                false => -all(to, from),
            }
        };
        let (row, col) = (c.cell.row, c.cell.col);
        let x = sum(base.col, col, &|i| self.col_px(i));
        let y = sum(base.row, row, &|i| self.known_row_px(i));
        // Offsets in a cell end with the cell.
        let dx = c.dx.clamp(0, emu(self.col_px(col)));
        let dy = c.dy.clamp(0, emu(self.known_row_px(row)));
        (x + dx, y + dy)
    }

    /// The box of an anchor, from the start of `base`.
    pub(crate) fn box_of(&self, base: CellRef, a: &Anchor) -> (i64, i64, i64, i64) {
        let from = corner_of(a);
        match *a {
            Anchor::Cells { to, .. } => {
                let ((x, y), (r, b)) = (self.span(base, from), self.span(base, to));
                (x, y, (r - x).max(0), (b - y).max(0))
            }
            Anchor::Cell { width, height, .. } => {
                let (x, y) = self.span(base, from);
                (x, y, width, height)
            }
            Anchor::Sheet { width, height, .. } => {
                let zero = Corner {
                    dx: 0,
                    dy: 0,
                    ..from
                };
                let (x, y) = self.span(base, zero);
                (x + from.dx, y + from.dy, width, height)
            }
        }
    }

    fn corner_from(&self, base: CellRef, x: i64, y: i64) -> Corner {
        let px = |v: i64| (v as f64 / 9525.0) as f32;
        let (row, dy) = line_at(px(y), base.row, MAX_ROWS, |r| self.known_row_px(r));
        let (col, dx) = line_at(px(x), base.col, MAX_COLS, |c| self.col_px(c));
        Corner {
            cell: CellRef { row, col },
            dx: emu(dx),
            dy: emu(dy),
        }
    }

    /// An anchor of the same kind as `like` for a box.
    pub(crate) fn anchor_for(
        &self,
        base: CellRef,
        like: &Anchor,
        (x, y, width, height): (i64, i64, i64, i64),
    ) -> Anchor {
        let from = self.corner_from(base, x, y);
        match *like {
            Anchor::Cells { sized, .. } => {
                // Pushed back into the sheet it keeps its size.
                let (x, y) = self.span(base, from);
                let to = self.corner_from(base, x + width, y + height);
                Anchor::Cells { from, to, sized }
            }
            Anchor::Cell { .. } => Anchor::Cell {
                from,
                width,
                height,
            },
            Anchor::Sheet { .. } => {
                let (x, y) = self.span(CellRef { row: 0, col: 0 }, from);
                Anchor::Sheet {
                    x,
                    y,
                    width,
                    height,
                }
            }
        }
    }

    /// Where an anchor starts, from the first cell of the sheet.
    pub(crate) fn absolute(&self, a: &Anchor) -> (i64, i64) {
        let zero = CellRef { row: 0, col: 0 };
        match *a {
            Anchor::Sheet { x, y, .. } => (x, y),
            _ => self.span(zero, corner_of(a)),
        }
    }

    pub(crate) fn pushed(&self, a: &Anchor, dx: i64, dy: i64) -> Anchor {
        let base = corner_of(a).cell;
        let (x, y, w, h) = self.box_of(base, a);
        self.anchor_for(base, a, (x + dx, y + dy, w, h))
    }

    // ---- Changes ----

    /// Changes the selected objects on a slide of their own and brings them
    /// back as one undo step. While text is written, `f` changes that.
    pub fn edit_objects(
        &mut self,
        label: &str,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Stage) -> Result<(), SlideError>,
    ) {
        if self.is_typing_in_shape() {
            return self.typed(cx, f);
        }
        self.change_objects(label, cx, f);
    }

    /// The same for what is about whole objects.
    pub fn change_objects(
        &mut self,
        label: &str,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Stage) -> Result<(), SlideError>,
    ) {
        if !self.finish_edit(cx) {
            return;
        }
        match self.changed_objects(f) {
            Ok(Some((list, chosen))) => {
                self.change_drawings(label, list, cx);
                self.choose(chosen);
            }
            Ok(None) => {}
            Err(e) => self.message = Some(e),
        }
        self.done(cx);
    }

    /// The drawings after `f`, and which are selected then. `None` when
    /// nothing changed.
    fn changed_objects(
        &self,
        f: impl FnOnce(&mut Stage) -> Result<(), SlideError>,
    ) -> Result<Option<Changed>, String> {
        let chosen = self.chosen();
        let Some(painter) = self.drawings.painter.clone().filter(|_| !chosen.is_empty()) else {
            return Ok(None);
        };
        let theme = &self.book.object_theme();
        let old = self.book.drawings(self.sheet);
        let base = self.base_of(&chosen);
        let mut media = MediaMap::new();
        let mut shapes = Vec::new();
        for i in &chosen {
            let mut shape = shape_of(&old[*i], theme, &mut media);
            let t = shape.transform.unwrap_or_default();
            let (x, y, w, h) = self.box_of(base, &old[*i].anchor);
            let (x, y, width, height) = match on_side(t.rotation) {
                true => exchanged(x, y, w, h),
                false => (x, y, w, h),
            };
            shape.transform = Some(Transform {
                x,
                y,
                width,
                height,
                ..t
            });
            shapes.push(shape);
        }
        let (mut stage, ids) = stage(painter, theme, shapes, media);
        let before = staged(&stage).to_vec();
        f(&mut stage).map_err(|e| e.to_string())?;
        let after = staged(&stage);
        if before == after {
            return Ok(None);
        }
        let media = &stage.presentation().media;
        let (dx, dy) = self.span(
            CellRef { row: 0, col: 0 },
            Corner {
                cell: base,
                dx: 0,
                dy: 0,
            },
        );
        // By their old place: what became of each, and what is new.
        let mut kept: Vec<Option<SheetDrawing>> = vec![None; chosen.len()];
        let mut new = Vec::new();
        for s in after {
            let place = ids.iter().position(|id| *id == s.id);
            if let Some(k) = place.filter(|k| before[*k] == *s) {
                kept[k] = Some(old[chosen[k]].clone());
                continue;
            }
            let was = place.map(|k| &old[chosen[k]]);
            let like = was.unwrap_or(&old[*chosen.last().unwrap_or(&0)]);
            let t = s.transform.unwrap_or_default();
            let flat = (t.x, t.y, t.width, t.height);
            let same = place.is_some_and(|k| before[k].transform == s.transform);
            let anchor = match (same, on_side(t.rotation)) {
                (true, _) => like.anchor,
                (_, false) => self.anchor_for(base, &like.anchor, flat),
                (_, true) => {
                    let (x, y, w, h) = flat;
                    self.anchor_for(base, &like.anchor, exchanged(x, y, w, h))
                }
            };
            let mut s = s.clone();
            s.transform = Some(Transform {
                x: t.x + dx,
                y: t.y + dy,
                ..t
            });
            let drawing = SheetDrawing {
                name: s.name.clone(),
                description: s.description.clone(),
                anchor,
                kind: kind_of(&s, was.map(|w| &w.kind), theme, media)?,
                source: was.and_then(|w| w.source),
                hidden: false,
            };
            match place {
                Some(k) => kept[k] = Some(drawing),
                None => new.push(drawing),
            }
        }
        let last = chosen.last().copied();
        let (mut list, mut now) = (Vec::with_capacity(old.len()), Vec::new());
        for (i, d) in old.iter().enumerate() {
            match chosen.binary_search(&i) {
                Err(_) => list.push(d.clone()),
                Ok(k) => {
                    if let Some(d) = kept[k].take() {
                        now.push(list.len());
                        list.push(d);
                    }
                }
            }
            if Some(i) == last {
                for d in new.drain(..) {
                    now.push(list.len());
                    list.push(d);
                }
            }
        }
        if list.len() > MOST {
            return Err("There are too many objects on this sheet.".into());
        }
        Ok(Some((list, now)))
    }

    /// Clockwise.
    pub fn turn_objects(&mut self, degrees: i32, cx: &mut Context<Self>) {
        self.place_objects("Rotate", cx, |t| Transform {
            rotation: (t.rotation + degrees * 60_000).rem_euclid(21_600_000),
            ..t
        });
    }

    /// Mirrors them left to right, or top to bottom.
    pub fn flip_objects(&mut self, across: bool, cx: &mut Context<Self>) {
        self.place_objects("Flip", cx, |t| Transform {
            rotation: (-t.rotation).rem_euclid(21_600_000),
            flip_h: t.flip_h != across,
            flip_v: t.flip_v == across,
            ..t
        });
    }

    /// Gives each selected object another place, size or rotation. Charts
    /// stay upright.
    pub fn place_objects(
        &mut self,
        label: &str,
        cx: &mut Context<Self>,
        f: impl Fn(Transform) -> Transform,
    ) {
        self.change_objects(label, cx, |e| {
            for id in e.selected_shapes().to_vec() {
                let Some(t) = e.transform_of(id) else {
                    continue;
                };
                let mut to = f(t);
                let slide = e.current_slide();
                let shape = slide.and_then(|s| e.presentation().shape(s, id));
                if shape
                    .is_some_and(|s| matches!(s.kind, ShapeKind::Opaque(_)) && s.group.is_none())
                {
                    (to.rotation, to.flip_h, to.flip_v) = (0, false, false);
                }
                if to != t {
                    e.set_transform(id, to, label)?;
                }
            }
            Ok(())
        });
    }

    /// Moves the selected objects a little, or with Shift their right and
    /// lower sides. One after the other they are one step to undo.
    pub(crate) fn nudge(&mut self, dir: Dir, fine: bool, size: bool, cx: &mut Context<Self>) {
        let step = if fine { 9525 } else { 5 * 9525 };
        let (dx, dy) = match dir {
            Dir::Left => (-step, 0),
            Dir::Right => (step, 0),
            Dir::Up => (0, -step),
            Dir::Down => (0, step),
        };
        let before = self.book.steps();
        let joined = self.drawings.objects.nudged.filter(|n| n.1 == before);
        let label = if size { "Resize" } else { "Move" };
        self.place_objects(label, cx, |t| match size {
            true => Transform {
                width: (t.width + dx).max(9525),
                height: (t.height + dy).max(9525),
                ..t
            },
            false => Transform {
                x: t.x + dx,
                y: t.y + dy,
                ..t
            },
        });
        let first = joined.map_or(before, |n| n.0);
        if self.book.steps() > before {
            self.book.join_steps(first, label);
            self.drawings.objects.nudged = Some((first, self.book.steps()));
        }
    }

    pub fn order_objects(&mut self, how: ObjectOrder, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let chosen = self.chosen();
        let old = self.book.drawings(self.sheet);
        let order = piled(old.len(), &chosen, how);
        if !chosen.is_empty() && !order.is_sorted() {
            let label = match how {
                ObjectOrder::Forward => "Bring forward",
                ObjectOrder::ToFront => "Bring to front",
                ObjectOrder::Backward => "Send backward",
                ObjectOrder::ToBack => "Send to back",
            };
            self.pile(label, &order, cx);
            let now = order.iter().enumerate().filter(|(_, i)| chosen.contains(i));
            self.choose(now.map(|(at, _)| at).collect());
        }
        self.done(cx);
    }

    /// Puts the objects in another order: their places now, from back to
    /// front.
    pub(crate) fn pile(&mut self, label: &str, order: &[usize], cx: &mut Context<Self>) {
        let old = self.book.drawings(self.sheet);
        let list = order.iter().map(|i| old[*i].clone()).collect();
        self.change_drawings(label, list, cx);
    }

    /// Deletes the selected objects.
    pub fn delete_drawing(&mut self, cx: &mut Context<Self>) {
        self.drawings.objects.typing = None;
        let chosen = self.chosen();
        if !chosen.is_empty() {
            let all = self.book.drawings(self.sheet).iter().enumerate();
            let left = all.filter(|(i, _)| chosen.binary_search(i).is_err());
            let list = left.map(|(_, d)| d.clone()).collect();
            self.drawings.picked = None;
            self.change_drawings("Delete object", list, cx);
        }
        self.done(cx);
    }

    /// Words for people who cannot see the selected object.
    pub fn describe_object(&mut self, text: &str, cx: &mut Context<Self>) {
        self.change_each("Alt text", cx, |d| d.description = text.trim().to_owned());
    }

    pub(crate) fn change_each(
        &mut self,
        label: &str,
        cx: &mut Context<Self>,
        f: impl Fn(&mut SheetDrawing),
    ) {
        if !self.finish_edit(cx) {
            return;
        }
        let chosen = self.chosen();
        let mut list = self.book.drawings(self.sheet).to_vec();
        for i in &chosen {
            f(&mut list[*i]);
        }
        if list != self.book.drawings(self.sheet) {
            self.change_drawings(label, list, cx);
            self.choose(chosen);
        }
        self.done(cx);
    }

    // ---- New ones ----

    /// Gives the last `count` drawings names nobody else has.
    pub(crate) fn name_new(&self, list: &mut [SheetDrawing], count: usize) {
        let used = list.iter().map(|d| numbered(&d.name).1);
        let first = used.max().unwrap_or(0).min(u32::MAX - MOST as u32) + 1;
        let from = list.len().saturating_sub(count);
        let new = list[from..].iter_mut();
        let new = new.filter(|d| !d.name.starts_with(DIAGRAM_NAME));
        for (next, d) in (first..).zip(new) {
            let base = numbered(&d.name).0;
            let base = if base.is_empty() { "Object" } else { base };
            d.name = format!("{base} {next}");
        }
    }

    pub(crate) fn add_objects(
        &mut self,
        label: &str,
        new: Vec<SheetDrawing>,
        cx: &mut Context<Self>,
    ) {
        let count = new.len();
        let mut list = self.book.drawings(self.sheet).to_vec();
        if count == 0 || list.len() + count > MOST {
            return;
        }
        let from = list.len();
        list.extend(new);
        self.name_new(&mut list, count);
        self.change_drawings(label, list, cx);
        self.choose((from..from + count).collect());
    }

    /// A new shape in a box of the window.
    pub(crate) fn insert_shape(&mut self, kind: NewShape, b: Box2, cx: &mut Context<Self>) {
        let Some(painter) = self.drawings.painter.clone() else {
            return;
        };
        let theme = self.book.object_theme();
        let Some((mut shape, name)) = new_shape(kind, &theme, painter) else {
            return;
        };
        let line = kind.is_line();
        let (mut x, mut y) = (b.x.min(b.x + b.w), b.y.min(b.y + b.h));
        let (mut w, mut h) = (b.w.abs(), b.h.abs());
        if matches!(kind, NewShape::Icon(_)) {
            // An icon keeps its proportions.
            let side = w.min(h);
            (x, y) = (x + (w - side) / 2.0, y + (h - side) / 2.0);
            (w, h) = (side, side);
        }
        let zoom = self.zoom();
        shape.transform = Some(Transform {
            x: 0,
            y: 0,
            width: emu(w / zoom),
            height: emu(h / zoom),
            rotation: 0,
            flip_h: line && b.w < 0.0,
            flip_v: line && b.h < 0.0,
        });
        let area = Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
        let zero = Corner {
            cell: CellRef { row: 0, col: 0 },
            dx: 0,
            dy: 0,
        };
        let like = Anchor::Cells {
            from: zero,
            to: zero,
            sized: true,
        };
        let anchor = self.pane_at(area.origin);
        let anchor = anchor.and_then(|l| self.anchor_at(&l, &like, area));
        let kind_kept = kind_of(&shape, None, &theme, &MediaMap::new());
        let (Some(anchor), Ok(kept)) = (anchor, kind_kept) else {
            return;
        };
        let mut new = SheetDrawing::new(name, anchor, kept);
        if let NewShape::Icon(_) = kind {
            new.description.clone_from(&shape.description);
        }
        let label = match kind {
            NewShape::TextBox => "Insert text box",
            NewShape::Icon(_) => "Insert icon",
            _ => "Insert shape",
        };
        self.add_objects(label, vec![new], cx);
        if kind == NewShape::TextBox
            && let Some(i) = self.drawings.picked
        {
            self.start_typing(i, None);
        }
    }

    /// An icon in the middle of the cells that are seen.
    pub fn insert_icon(&mut self, name: &'static str, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let panes = self.layout.as_ref().and_then(|l| l.split_up().pop());
        if let Some((_, clip)) = panes {
            let side = 96.0 * self.zoom();
            let step = 20.0 * (self.book.drawings(self.sheet).len() % 8) as f32;
            let at = clip.center() + point(px(step - side / 2.0), px(step - side / 2.0));
            let b = Box2::new(f32::from(at.x), f32::from(at.y), side, side);
            self.insert_shape(NewShape::Icon(name), b, cx);
        }
        self.done(cx);
    }

    /// Pictures from files, given with their names, at the active cell. They
    /// are made smaller to be seen whole.
    pub fn insert_pictures(&mut self, files: Vec<(String, Vec<u8>)>, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let zoom = self.zoom();
        let seen = self.layout.as_ref().and_then(|l| l.split_up().pop());
        let room = seen.map_or((800.0, 600.0), |(_, clip)| {
            let side = |v| (f32::from(v) / zoom * 0.8).max(64.0);
            (side(clip.size.width), side(clip.size.height))
        });
        let base = self.sel.active;
        let mut new = Vec::new();
        let mut wrong = None;
        for (name, bytes) in files {
            let mut media = MediaMap::new();
            let (shape, (w, h)) = match new_picture(bytes, &mut media) {
                Ok(new) => new,
                Err(e) => {
                    wrong = Some(format!("{name}: {e}"));
                    continue;
                }
            };
            let (w, h) = (w.max(1) as f32, h.max(1) as f32);
            let fit = (room.0 / w).min(room.1 / h).min(1.0);
            let step = AWAY * new.len() as i64;
            let zero = Corner {
                cell: base,
                dx: 0,
                dy: 0,
            };
            let like = Anchor::Cells {
                from: zero,
                to: zero,
                sized: false,
            };
            let area = (step, step, emu(w * fit), emu(h * fit));
            let anchor = self.anchor_for(base, &like, area);
            let theme = &self.book.object_theme();
            if let Ok(kind) = kind_of(&shape, None, theme, &media) {
                let mut d = SheetDrawing::new("Picture", anchor, kind);
                d.description = name;
                new.push(d);
            }
        }
        self.add_objects("Insert picture", new, cx);
        self.message = wrong;
        self.done(cx);
    }

    // ---- The clipboard ----

    /// Copies the selected objects. False when none is selected.
    pub(crate) fn copy_objects(&mut self, cut: bool, cx: &mut Context<Self>) -> bool {
        let chosen = self.chosen();
        if chosen.is_empty() || self.edit.is_some() {
            return false;
        }
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let mark = format!("nexis-objects-{}-{number}", std::process::id());
        let all = self.book.drawings(self.sheet);
        let list: Vec<SheetDrawing> = chosen.iter().map(|i| all[*i].clone()).collect();
        // Other programs get the words in them.
        let mut words: Vec<String> = Vec::new();
        for i in &chosen {
            let text = self
                .known(*i)
                .and_then(|k| Some(k.shape.text()?.to_plain()));
            words.extend(text.filter(|t| !t.is_empty()));
        }
        if words.is_empty() {
            words = list.iter().map(|d| d.name.clone()).collect();
        }
        let item = ClipboardItem::new_string_with_metadata(words.join("\n"), mark.clone());
        crate::clipboard::write(cx, item);
        self.clip = None;
        self.drawings.objects.copied = Some(Copied {
            mark,
            sheet: self.sheet,
            list,
            // What was cut comes back where it was.
            times: i64::from(!cut),
        });
        if cut {
            self.delete_drawing(cx);
        }
        self.done(cx);
        true
    }

    /// Pastes objects or a picture, if that is what the clipboard has.
    pub(crate) fn paste_objects(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(item) = crate::clipboard::read(cx) else {
            return false;
        };
        let copied = self.drawings.objects.copied.as_mut();
        if let Some(c) = copied.filter(|c| item.metadata() == Some(&c.mark)) {
            let away = if c.sheet == self.sheet { c.times } else { 0 };
            c.times += 1;
            let list = c.list.clone();
            self.put_beside("Paste", list, AWAY * away, cx);
            return true;
        }
        let text = item.text().is_some_and(|t| !t.is_empty());
        let picture = item.entries().iter().find_map(|e| match e {
            ClipboardEntry::Image(i) if !text => Some(i.bytes.clone()),
            _ => None,
        });
        let Some(bytes) = picture else { return false };
        self.insert_pictures(vec![(String::new(), bytes)], cx);
        true
    }

    fn put_beside(
        &mut self,
        label: &str,
        list: Vec<SheetDrawing>,
        away: i64,
        cx: &mut Context<Self>,
    ) {
        if !self.finish_edit(cx) {
            return;
        }
        let new = list.into_iter().map(|d| SheetDrawing {
            anchor: self.pushed(&d.anchor, away, away),
            source: None,
            ..d
        });
        let new = new.collect();
        self.add_objects(label, new, cx);
        self.done(cx);
    }

    /// Another one beside each selected object. False when none is selected.
    pub(crate) fn duplicate_objects(&mut self, cx: &mut Context<Self>) -> bool {
        let chosen = self.chosen();
        let all = self.book.drawings(self.sheet);
        let list: Vec<SheetDrawing> = chosen.iter().map(|i| all[*i].clone()).collect();
        if list.is_empty() {
            return false;
        }
        self.put_beside("Duplicate", list, AWAY, cx);
        true
    }

    // ---- For the ribbon ----

    pub fn object_state(&self) -> Option<ObjectState> {
        let chosen = self.chosen();
        let first = *chosen.first()?;
        let all = self.book.drawings(self.sheet);
        let knows = |i: &usize| self.known_now(*i);
        let chart = |i: &usize| matches!(all[*i].kind, DrawingKind::Chart(_));
        let known = knows(&first);
        let shape = known.map(|k| &k.shape);
        let auto = shape.and_then(|s| match &s.kind {
            ShapeKind::Auto(a) => Some(a),
            _ => None,
        });
        let sort = match (&all[first].kind, shape, known) {
            (DrawingKind::Chart(_), ..) => ObjectSort::Chart,
            (_, Some(s), _) if s.group.is_some() => ObjectSort::Group,
            (_, Some(s), _) if matches!(s.kind, ShapeKind::Picture(_)) => ObjectSort::Picture,
            (_, _, Some(k)) if k.is_line() => ObjectSort::Line,
            _ if auto.is_some_and(|a| a.text_box) => ObjectSort::TextBox,
            (DrawingKind::Picture(_), ..) => ObjectSort::Picture,
            _ => ObjectSort::Shape,
        };
        let solid = |f: &Fill| match f {
            Fill::Solid(c) => Some(c.clone()),
            _ => None,
        };
        let style = shape.and_then(|s| s.style.as_ref());
        let outline = shape.and_then(|s| s.outline.as_ref());
        let of_style = |on: Option<u32>, color: Option<&Option<Color>>| {
            color
                .filter(|_| on.is_some_and(|n| n > 0))
                .cloned()
                .flatten()
        };
        let fill = match shape.and_then(|s| s.fill.as_ref()) {
            Some(f) => solid(f),
            None => of_style(style.map(|s| s.fill_ref), style.map(|s| &s.fill_color)),
        };
        let line = match outline.and_then(|o| o.fill.as_ref()) {
            Some(f) => solid(f),
            None => of_style(style.map(|s| s.line_ref), style.map(|s| &s.line_color)),
        };
        let arrow = |e: ed_shapes::LineEnd| e.kind != ed_shapes::EndKind::None;
        let typing = self.drawings.objects.typing.as_ref();
        let text = match typing {
            Some(t) => t.stage.text_state(),
            None => known
                .and_then(|k| k.text.get().cloned())
                .unwrap_or_default(),
        };
        let (_, _, w, h) = self.box_of(self.base_of(&[first]), &all[first].anchor);
        let turn = shape.and_then(|s| s.transform).unwrap_or_default();
        let grouped = |i: &usize| knows(i).is_some_and(|k| k.shape.group.is_some());
        Some(ObjectState {
            sort,
            count: chosen.len(),
            can_group: chosen.len() > 1 && !chosen.iter().any(chart),
            can_ungroup: chosen.iter().any(grouped),
            typing: typing.is_some(),
            takes_text: chosen
                .iter()
                .any(|i| knows(i).is_some_and(|k| k.takes_text())),
            fill,
            outline: line,
            weight: outline.and_then(|o| o.width),
            dash: outline.and_then(|o| o.dash.clone()),
            arrows: (sort == ObjectSort::Line).then(|| {
                let ends = outline.map(|o| o.ends).unwrap_or_default();
                [arrow(ends.start), arrow(ends.end)]
            }),
            size: match on_side(turn.rotation) {
                true => (h, w),
                false => (w, h),
            },
            rotation: turn.rotation,
            text,
            anchor: shape
                .and_then(|s| s.text()?.props.anchor)
                .unwrap_or(TextAnchor::Top),
            description: all[first].description.clone(),
            link: shape.and_then(link_of).map(str::to_owned),
        })
    }

    /// The names of the objects of this sheet from back to front, and
    /// whether they show.
    pub fn object_names(&self) -> Vec<(Arc<str>, bool)> {
        let all = self.book.drawings(self.sheet).iter();
        all.map(|d| (d.name.as_str().into(), !d.hidden)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pile_changes_as_in_excel() {
        use ObjectOrder as O;
        assert_eq!(piled(5, &[1, 3], O::ToFront), [0, 2, 4, 1, 3]);
        assert_eq!(piled(5, &[1, 3], O::ToBack), [1, 3, 0, 2, 4]);
        assert_eq!(piled(5, &[1, 3], O::Forward), [0, 2, 1, 4, 3]);
        assert_eq!(piled(5, &[1, 3], O::Backward), [1, 0, 3, 2, 4]);
        // Two together go over the next one together.
        assert_eq!(piled(4, &[0, 1], O::Forward), [2, 0, 1, 3]);
        assert_eq!(piled(3, &[2], O::Forward), [0, 1, 2]);
        assert_eq!(moved_to(4, 0, 2), [1, 2, 0, 3]);
        assert_eq!(moved_to(4, 3, 1), [0, 3, 1, 2]);
    }

    #[test]
    fn names_end_with_a_number() {
        assert_eq!(numbered("Rectangle 12"), ("Rectangle", 12));
        assert_eq!(numbered("आयत"), ("आयत", 0));
        assert_eq!(numbered("99999999999999"), ("", 0));
    }
}
