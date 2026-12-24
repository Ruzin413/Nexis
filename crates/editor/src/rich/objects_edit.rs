//! Editing pictures, charts, shapes and text boxes: selecting them, moving,
//! resizing, turning and cropping with the mouse, changing how they lie on
//! the page, inserting them, and the text in them.
//!
//! An object is selected when the selection is exactly its character, so
//! copying, deleting and undo work as for text. While one is dragged the
//! document stays as it is and [`Trial`] says how the object is shown; the
//! text flows around it as it goes. Letting go makes one undo step.

use std::sync::Arc;

use ed_model::doc::{
    Block, BoxId, Container, FromX, FromY, Image, Inline, Media, Place, Placement, Pos, RichText,
    Shape, Wrap,
};
use ed_model::doc_ops::DocOp;
use ed_model::slides::{Crop as SlideCrop, Transform};
use ed_render::{Item, Point, Rect};
use ed_text::Shaper;

use super::core::Core;
use super::edit::Plan;
use super::objects::{MARK, Trial, box_area, extent};
use super::objects_paint::{Depth, drawn_box, text_offset};
use super::pages::{Anchor, Editing, Flow, Place as EditPlace};
use super::paint::{CURSOR, Layers};
use super::runs::emu;
use super::{DocEditor, Selection};
use crate::frame::{self, Handle};
use crate::picture::{natural_size, picture_type};

/// How near to an object a click still takes it.
const REACH: f32 = 4.0;

/// What kind of object one is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectSort {
    Picture,
    Chart,
    Shape,
    TextBox,
    Line,
    Group,
    /// A file or a line for a signature.
    Special,
}

/// A selected object where it is in view.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectState {
    pub at: Pos,
    pub sort: ObjectSort,
    /// Unturned, from the page's left and the viewport's top.
    pub frame: Rect,
    pub degrees: f32,
    pub flip: [bool; 2],
    /// `None` in the line.
    pub placement: Option<Placement>,
}

/// What the mouse does to an object, from where it took hold of it, in
/// pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drag {
    Move {
        dx: f32,
        dy: f32,
    },
    Resize {
        handle: Handle,
        dx: f32,
        dy: f32,
        keep_ratio: bool,
    },
    /// The rotation grip points here, from the page's left and the
    /// viewport's top.
    Rotate {
        to: Point,
        snap: bool,
    },
    Crop {
        handle: Handle,
        dx: f32,
        dy: f32,
    },
}

/// An object taken hold of.
#[derive(Clone, Debug)]
pub(crate) struct Grab {
    pub object: Inline,
    at: Pos,
    /// Its page, and its place from the page's top left corner.
    pub page: usize,
    pub from: Transform,
}

fn px(e: i64) -> f32 {
    emu(e)
}

pub(crate) fn units(px: f32) -> i64 {
    frame::emu(px)
}

/// Whether a shape is only a line between two points.
pub(crate) fn is_line(s: &Shape) -> bool {
    s.form == "line" || s.form.contains("onnector")
}

pub(crate) fn sort_of(object: &Inline, chart: bool) -> Option<ObjectSort> {
    match object {
        Inline::Image(_) if chart => Some(ObjectSort::Chart),
        Inline::Image(i) if i.stands.is_some() => Some(ObjectSort::Special),
        Inline::Image(_) => Some(ObjectSort::Picture),
        Inline::Shape(s) if s.group.is_some() => Some(ObjectSort::Group),
        Inline::Shape(s) if is_line(s) => Some(ObjectSort::Line),
        Inline::Shape(s) if s.text.is_some() => Some(ObjectSort::TextBox),
        Inline::Shape(_) => Some(ObjectSort::Shape),
        _ => None,
    }
}

pub(crate) fn set_extent(object: &mut Inline, t: &Transform) {
    let flip = [t.flip_h, t.flip_v];
    match object {
        Inline::Image(i) if i.stands.is_some() => (i.width, i.height) = (t.width, t.height),
        Inline::Image(i) => {
            (i.width, i.height, i.rotation, i.flip) = (t.width, t.height, t.rotation, flip);
        }
        Inline::Shape(s) => {
            // A box that is made higher by hand stays so.
            s.grow &= s.height == t.height;
            (s.width, s.height, s.rotation, s.flip) = (t.width, t.height, t.rotation, flip);
        }
        _ => {}
    }
}

/// Gives a picture or shape another place.
pub(crate) fn set_placement(object: &mut Inline, p: Option<Placement>) {
    match object {
        Inline::Image(i) if i.stands.is_some() => {}
        Inline::Image(i) => i.placement = p,
        Inline::Shape(s) => s.placement = p,
        _ => {}
    }
}

impl<S: Shaper> Core<S> {
    /// The object the selection covers, and nothing else.
    pub(crate) fn chosen_object(&self) -> Option<Pos> {
        let (a, b) = (self.sel.anchor, self.sel.head);
        let start = if a.offset < b.offset { a } else { b };
        let one = a.block == b.block && a.offset.abs_diff(b.offset) == MARK;
        let object = self.object(start).filter(|_| one)?;
        extent(object).map(|_| start)
    }

    /// Where an object of the flow in the fields is: unturned, x from the
    /// page's left, top absolute, width and height.
    pub(crate) fn object_frame(&mut self, at: Pos) -> Option<(f32, f64, f32, f32)> {
        let object = self.object(at)?.clone();
        let (ox, oy) = self.origin(at.block);
        if object.placement().is_some() {
            let f = self.float_at(at)?;
            return Some((f.x, f.y, f.w, f.h));
        }
        let text = self.para_text(at.block).to_string();
        let l = self.layouts.get(&at.block)?;
        let line = &l.lines[l.line_index(at.offset, false)];
        let run = l.shaped.runs.iter().find(|r| r.text.start == at.offset)?;
        let k = l.line_index(at.offset, false);
        let (x0, x1) = (
            l.line_x(&text, k, at.offset),
            l.line_x(&text, k, at.offset + MARK),
        );
        let top = oy + f64::from(line.top + line.baseline - run.ascent);
        let room = Rect::new(ox + x0, 0.0, x1 - x0, run.ascent + run.descent);
        let f = super::objects::frame_in(&object, room);
        Some((f.x, top + f64::from(f.y), f.w, f.h))
    }

    /// Scrolls to the selected object. Returns false when none is selected.
    pub(crate) fn reveal_object(&mut self) -> bool {
        let Some(at) = self.chosen_object() else {
            return false;
        };
        let Some((_, top, _, h)) = self.object_frame(at) else {
            return false;
        };
        let (view, tall) = (self.view_top(), f64::from(self.view_height));
        let bottom = top + f64::from(h);
        if bottom < view + 8.0 || top > view + tall - 8.0 {
            self.scroll_by(top - view - (tall - f64::from(h)).max(0.0) / 2.0);
            self.settle();
        }
        true
    }

    /// Whether some of the selected object is in view.
    pub(crate) fn sees_object(&mut self) -> bool {
        let frame = self.chosen_object().and_then(|at| self.object_frame(at));
        let (view, tall) = (self.view_top(), f64::from(self.view_height));
        frame.is_some_and(|(_, top, _, h)| top < view + tall && top + f64::from(h) > view)
    }

    /// Scrolls until all of the selected object is in view, or its top if it
    /// is too high.
    pub(crate) fn show_object(&mut self) {
        let frame = self.chosen_object().and_then(|at| self.object_frame(at));
        let Some((_, top, _, h)) = frame else {
            return;
        };
        let (view, tall) = (self.view_top(), f64::from(self.view_height) - 16.0);
        let (from, to) = (top - 8.0, top - 8.0 + f64::from(h));
        let down = if from < view || f64::from(h) > tall {
            from - view
        } else {
            (to - view - tall).max(0.0)
        };
        if down != 0.0 {
            self.scroll_by(down);
            self.settle();
        }
    }

    /// The colour of plain text in a box, for one of its paragraphs.
    pub(crate) fn box_ink_of(&self, id: ed_model::doc::BlockId) -> Option<u32> {
        let ink = self.objects.ink?;
        matches!(self.doc.story(id), Some(Container::Box(_))).then_some(ink)
    }

    /// Where the text of box `id` goes: left, absolute top and width.
    fn box_place(&mut self, id: BoxId) -> Option<(f32, f64, f32, Shape)> {
        let at = self.box_anchor(id)?;
        let object = self.object(at).cloned()?;
        let (x, y, w, h) = self.in_body(|c| c.object_frame(at))?;
        let (.., degrees, flip) = extent(&object)?;
        let (s, frame, (_, flip)) =
            drawn_box(&object, Rect::new(x, 0.0, w, h), (degrees, flip), id)?;
        let area = box_area(s, frame, flip);
        let tall = match self.story == Container::Box(id) {
            true => self.heights.total() as f32,
            false => 0.0,
        };
        let top = area.y + text_offset(s.text_place, area.h, tall);
        Some((area.x, y + f64::from(top), area.w, s.clone()))
    }

    /// Edits the text of a shape in the body.
    pub(crate) fn enter_box(&mut self, id: BoxId) -> bool {
        self.sync();
        self.leave_header();
        self.settle();
        let Some(at) = self.box_anchor(id) else {
            return false;
        };
        if self.doc.story(at.block) != Some(Container::Body) {
            return false;
        }
        let Some((x, top, width, shape)) = self.box_place(id) else {
            return false;
        };
        let page = self.page_of(top);
        self.objects.boxes.remove(&id);
        self.objects.ink = self.box_ink(&shape);
        let mut flow = Flow::new(Container::Box(id), x, width);
        flow.anchor = Anchor::Top(top);
        flow.shown = Some((self.page_number(page), self.pages_total()));
        self.numbers_as = self.page_numbers_as(page);
        self.swap_flow(&mut flow);
        self.lay_out_story();
        if self.items.is_empty() {
            self.swap_flow(&mut flow);
            return false;
        }
        let place = EditPlace::Box(id);
        self.start_editing(flow, Editing { place, page });
        true
    }

    /// Puts the box being edited where its shape is now.
    pub(crate) fn place_box(&mut self, id: BoxId) {
        let Some((x, top, width, shape)) = self.box_place(id) else {
            return;
        };
        let ink = self.box_ink(&shape);
        if ink != self.objects.ink {
            self.objects.ink = ink;
            self.layouts.clear();
            self.items.iter_mut().for_each(|i| i.placed = None);
        }
        self.anchor = Anchor::Top(top);
        let sheet = &mut self.parts[0].sheet;
        let narrower = sheet.column != width;
        (sheet.left, sheet.column) = (x, width);
        if narrower {
            self.sheets_rev += 1;
        }
        let page = self.page_of(top);
        self.editing = Some(Editing {
            place: EditPlace::Box(id),
            page,
        });
    }

    /// A point of the view as the text of the box being edited has it, or
    /// `None` when it is outside of it.
    fn point_in_box(&self, p: Point) -> Option<Point> {
        let b = self.edited_box()?;
        b.holds(p, REACH).then(|| b.upright(p))
    }

    /// The object at a point of the view that a click takes: the uppermost,
    /// and one behind the text only where there is no text.
    pub(crate) fn object_under(&mut self, p: Point) -> Option<Pos> {
        let found = self.objects.seen.iter().rev();
        let mut found = found.filter(|s| s.live && s.holds(p, REACH));
        let first = found.next()?.clone();
        if first.depth == Depth::Behind && self.text_under(p) {
            return None;
        }
        Some(first.at)
    }

    /// Whether there are letters at a point of the view.
    fn text_under(&mut self, p: Point) -> bool {
        let y = self.view_top() + f64::from(p.y);
        let (at, up) = self.hit(p.x, y);
        let (_, top, h) = self.caret(at, up);
        let (ox, _) = self.origin(at.block);
        let text = self.para_text(at.block).to_string();
        let Some(l) = self.layouts.get(&at.block) else {
            return false;
        };
        let k = l.line_index(at.offset, up);
        let line = &l.lines[k];
        let end = line.start + text[line.start..line.end].trim_end().len();
        let (x0, x1) = (ox + line.left, ox + l.line_x(&text, k, end));
        top <= y && y < top + f64::from(h) && x0 <= p.x && p.x <= x1
    }

    /// The box whose text is at a point of the view: a click there goes on
    /// in the text, one on its border takes the shape.
    pub(crate) fn box_under(&mut self, p: Point) -> Option<BoxId> {
        let at = self.object_under(p)?;
        let boxes = self.objects.seen_boxes.iter().rev();
        let mut boxes = boxes.filter(|(_, s)| s.at == at);
        let hit = boxes.find(|(_, seen)| {
            let f = seen.frame;
            let edge = REACH.min(f.w / 4.0).min(f.h / 4.0);
            let inside = Rect::new(f.x + edge, f.y + edge, f.w - 2.0 * edge, f.h - 2.0 * edge);
            inside.contains(seen.upright(p))
        });
        hit.map(|b| b.0)
    }

    /// The paragraph an object at absolute `y` on `page` belongs to, as Word
    /// chooses it: the last that starts above it. Returns the place for its
    /// anchor and the top places in it are measured from.
    fn anchor_for(&mut self, page: usize, y: f64) -> Option<(Pos, Option<f64>)> {
        let body = self.story == Container::Body;
        let top = match body {
            true => self.page_sheet(page).pages.text_top(page),
            false => f64::NEG_INFINITY,
        };
        let from = match body {
            true => self
                .heights
                .find((self.page_top(page) - self.base()).max(0.0)),
            false => 0,
        };
        let mut found = None;
        let mut first = None;
        for i in from.saturating_sub(1)..self.items.len() {
            self.ensure_item(i);
            let start = self.item_top(i);
            let id = self.items[i].id;
            if body && self.page_of(start + 0.01) > page {
                break;
            }
            let Some(l) = self
                .layouts
                .get(&id)
                .filter(|_| self.doc.paragraph(id).is_some())
            else {
                continue;
            };
            // The first line that is on this page.
            let on = l
                .lines
                .iter()
                .find(|l| !body || self.page_of(start + f64::from(l.top) + 0.01) == page);
            let Some(line) = on else {
                continue;
            };
            let at = Pos::new(id, line.start);
            let start = start.max(top);
            first = first.or(Some((at, None)));
            if start <= y + 0.01 {
                found = Some((at, Some(start)));
            }
        }
        found.or(first)
    }

    /// The anchor and placement of an object at a place on `page`, from the
    /// page's top left corner, that lies there as `like` says. An object
    /// that is there already, at `own`, does not count for the places.
    fn settle_at(
        &mut self,
        own: Option<Pos>,
        page: usize,
        x: f32,
        y: f32,
        like: &Placement,
    ) -> Option<(Pos, Placement)> {
        let sheet = self.page_sheet(page);
        let abs = self.page_top(page) + f64::from(y);
        let item = own.and_then(|at| self.item_of(at.block));
        self.floats.aside = own;
        if let Some(i) = item {
            self.items[i].placed = None;
            self.ensure_item(i);
        }
        let anchor = self.anchor_for(page, abs);
        self.floats.aside = None;
        if let Some(i) = item {
            self.items[i].placed = None;
        }
        let (at, top) = anchor?;
        let fixed = !matches!(like.from_y, FromY::Paragraph | FromY::Line);
        let (from_y, down) = match top.filter(|_| !fixed) {
            Some(top) => (FromY::Paragraph, (abs - top) as f32),
            None => (FromY::Page, y),
        };
        let across = sheet.x + x - sheet.left;
        Some((
            at,
            Placement {
                from_x: FromX::Column,
                x: Place::At(units(across)),
                from_y,
                y: Place::At(units(down)),
                ..*like
            },
        ))
    }

    /// Operations that take the object at `at` to another place in the text
    /// as `object`, and where it is then.
    fn carry(&self, at: Pos, to: Pos, object: Inline) -> Option<(Vec<DocOp>, Pos)> {
        if at.block == to.block && (at.offset..=at.offset + MARK).contains(&to.offset) {
            return Some((self.doc.replace_object(at, object).ok()?, at));
        }
        let format = self.doc.paragraph(at.block)?.text.format_at(at.offset);
        let mut text = RichText::default();
        text.push_object(object, format.cloned().unwrap_or_default());
        let mut to = to;
        if to.block == at.block && to.offset > at.offset {
            to.offset -= MARK;
        }
        let ops = vec![
            DocOp::DeleteText { at, len: MARK },
            DocOp::InsertText { at: to, text },
        ];
        Some((ops, to))
    }

    pub(crate) fn paint_drop(&mut self, view_top: f64, out: &mut Layers) {
        if let Some(p) = self.objects.drop {
            let (x, y, h) = self.caret(p, false);
            out.front.push(Item::Rect {
                rect: Rect::new(x - 1.0, (y - view_top) as f32, 2.0, h),
                color: CURSOR,
            });
        }
    }
}

pub(crate) fn covering(at: Pos) -> Selection {
    Selection {
        anchor: at,
        head: Pos::new(at.block, at.offset + MARK),
    }
}

impl<S: Shaper> DocEditor<S> {
    /// The object a click at a point of the view takes hold of. Inside a
    /// text box a click goes to the text instead.
    pub fn object_under(&mut self, p: Point) -> Option<Pos> {
        let found = self.seen(|e| {
            if e.core.point_in_box(p).is_some() || e.core.box_under(p).is_some() {
                return None;
            }
            e.core.object_under(p)
        })?;
        self.object_behind(found)
    }

    /// Selects the object at a place in the text.
    pub fn select_object(&mut self, at: Pos) {
        let story = self.core.doc.story(at.block);
        if story.is_some_and(|s| s != self.core.story) {
            self.close_header();
        }
        self.core.sel = covering(at);
        self.after_move();
    }

    /// The selected object, if the selection is one.
    pub fn selected_object(&self) -> Option<&Inline> {
        self.core.object(self.core.chosen_object()?)
    }

    pub fn object_sort(&self) -> Option<ObjectSort> {
        let object = self.selected_object()?;
        let media = match object {
            Inline::Image(i) => self.core.doc.media.get(&i.media),
            _ => None,
        };
        sort_of(object, media.is_some_and(Media::is_chart))
    }

    /// The selected object as it was drawn last; `None` out of view.
    pub fn object_state(&self) -> Option<ObjectState> {
        let at = self.core.chosen_object()?;
        let shown = self.place_shown(at);
        let seen = self.face().objects.seen.iter().find(|s| s.at == shown)?;
        Some(ObjectState {
            at,
            sort: self.object_sort()?,
            frame: seen.frame,
            degrees: seen.degrees,
            flip: seen.flip,
            placement: self.selected_object()?.placement(),
        })
    }

    /// Takes hold of the selected object, for dragging it.
    pub fn grab_object(&mut self) -> bool {
        self.core.settle();
        self.core.objects.grab = self.grabbed();
        self.core.objects.grab.is_some()
    }

    fn grabbed(&mut self) -> Option<Grab> {
        let at = self.core.chosen_object()?;
        let object = self.core.object(at)?.clone();
        let (x, y, w, h) = self.core.object_frame(at)?;
        let float = self.core.float_at(at).map(|f| f.page);
        let page = float.unwrap_or_else(|| self.core.page_of(y));
        let (_, _, _, flip) = extent(&object)?;
        let left = self.core.page_sheet(page).x;
        let rotation = match &object {
            Inline::Image(i) => i.rotation,
            Inline::Shape(s) => s.rotation,
            _ => 0,
        };
        let from = Transform {
            x: units(x - left),
            y: units((y - self.core.page_top(page)) as f32),
            width: units(w),
            height: units(h),
            rotation,
            flip_h: flip[0],
            flip_v: flip[1],
        };
        Some(Grab {
            object,
            at,
            page,
            from,
        })
    }

    /// Shows the object taken hold of as dragged so far.
    pub fn drag_object(&mut self, drag: Drag) {
        let Some(grab) = self.core.objects.grab.clone() else {
            return;
        };
        let mut object = grab.object.clone();
        let mut page = grab.page;
        let mut to = grab.from;
        self.core.objects.drop = None;
        match drag {
            Drag::Move { dx, dy } if object.placement().is_none() => {
                // In the line it goes to a place in the text.
                let y = self.core.page_top(page) + f64::from(px(to.y) + dy);
                let x = self.core.page_sheet(page).x + px(to.x) + dx;
                let middle = (px(to.width) / 2.0, px(to.height) / 2.0);
                let (p, _) = self.core.hit(x + middle.0, y + f64::from(middle.1));
                self.core.objects.drop = Some(p);
                return;
            }
            Drag::Move { dx, dy } => {
                to.x += units(dx);
                to.y += units(dy);
                if self.core.story == Container::Body {
                    // Over the edge of a page it goes to the next one.
                    let top = self.core.page_top(page) + f64::from(px(to.y));
                    let middle = top + f64::from(px(to.height)) / 2.0;
                    let on = self.core.page_of(middle).min(self.core.pages_total() - 1);
                    to.y = units((top - self.core.page_top(on)) as f32);
                    page = on;
                }
            }
            Drag::Resize {
                handle,
                dx,
                dy,
                keep_ratio,
            } => to = frame::resize(to, handle, dx, dy, keep_ratio),
            Drag::Rotate { to: p, snap } => {
                let sheet = self.core.page_sheet(page);
                let top = (self.core.page_top(page) - self.core.view_top()) as f32;
                let p = Point::new(p.x - sheet.x, p.y - top);
                to.rotation = frame::rotation_towards(to, p, snap);
            }
            Drag::Crop { handle, dx, dy } => {
                let Inline::Image(i) = &mut object else {
                    return;
                };
                let crop = SlideCrop {
                    left: i.crop.left,
                    top: i.crop.top,
                    right: i.crop.right,
                    bottom: i.crop.bottom,
                };
                let (t, c) = frame::crop_to(to, crop, handle, dx, dy);
                to = t;
                i.crop.left = c.left;
                i.crop.top = c.top;
                i.crop.right = c.right;
                i.crop.bottom = c.bottom;
            }
        }
        set_extent(&mut object, &to);
        let mut frame = None;
        match object.placement() {
            Some(p) => set_placement(
                &mut object,
                Some(Placement {
                    from_x: FromX::Page,
                    x: Place::At(to.x),
                    from_y: FromY::Page,
                    y: Place::At(to.y),
                    ..p
                }),
            ),
            None => {
                let (w, h) = (px(to.width), px(to.height));
                let x = self.core.page_sheet(page).x + px(to.x);
                let y = self.core.page_top(page) + f64::from(px(to.y));
                frame = Some((x, y, w, h));
            }
        }
        self.core.objects.trial = Some(Trial {
            at: grab.at,
            object,
            page: Some(page),
            frame,
        });
        self.unplace(grab.at);
    }

    /// The item with an object has to look for its place again.
    fn unplace(&mut self, at: Pos) {
        if let Some(i) = self.core.item_of(at.block) {
            self.core.items[i].placed = None;
        }
    }

    /// Lets go of the object without changing anything.
    pub fn cancel_drag(&mut self) {
        self.core.objects.drop = None;
        if let Some(grab) = self.core.objects.grab.take() {
            self.core.objects.trial = None;
            self.unplace(grab.at);
            self.core.settle();
        }
    }

    /// Lets go of the object where it is now, as one undo step.
    pub fn drop_object(&mut self, label: &str) -> bool {
        if let Some(done) = self.drop_many(label) {
            return done;
        }
        let plan = self.dropped();
        self.cancel_drag();
        let Some((ops, at)) = plan.filter(|p| !p.0.is_empty()) else {
            return false;
        };
        self.change(label, ops, at)
    }

    pub(super) fn change(&mut self, label: &str, ops: Vec<DocOp>, at: Pos) -> bool {
        self.history.end_merge();
        let done = self.run(label, None, Plan::new(ops, covering(at))).is_ok();
        self.history.end_merge();
        done
    }

    fn dropped(&mut self) -> Option<(Vec<DocOp>, Pos)> {
        let grab = self.core.objects.grab.clone()?;
        if let Some(to) = self.core.objects.drop {
            return self.core.carry(grab.at, to, grab.object);
        }
        self.core.settle();
        let trial = self.core.objects.trial.clone()?;
        let mut object = trial.object;
        if object.placement().is_none() {
            let ops = self.core.doc.replace_object(grab.at, object).ok()?;
            return Some((ops, grab.at));
        }
        // Where it is after all: text wraps only around what is on paper.
        let (x, y, ..) = self.core.object_frame(grab.at)?;
        let page = trial.page?;
        let like = grab.object.placement()?;
        let left = self.core.page_sheet(page).x;
        let down = (y - self.core.page_top(page)) as f32;
        let own = Some(grab.at);
        let (to, placement) = self.core.settle_at(own, page, x - left, down, &like)?;
        set_placement(&mut object, Some(placement));
        // It keeps its anchor while that is in the same paragraph.
        let to = match to.block == grab.at.block && page == grab.page {
            true => grab.at,
            false => to,
        };
        self.core.carry(grab.at, to, object)
    }

    /// Changes the selected object as one undo step.
    pub fn change_object(&mut self, label: &str, f: impl FnOnce(&mut Inline)) -> bool {
        let Some(at) = self.core.chosen_object() else {
            return false;
        };
        let Some(mut object) = self.core.doc.object_at(at).cloned() else {
            return false;
        };
        f(&mut object);
        match self.core.doc.replace_object(at, object) {
            Ok(ops) if !ops.is_empty() => self.change(label, ops, at),
            _ => false,
        }
    }

    /// How text goes around the selected object; `None` puts it in the line.
    /// An object that leaves the line stays where it is.
    pub fn set_wrap(&mut self, wrap: Option<Wrap>) -> bool {
        self.core.settle();
        let Some(at) = self.core.chosen_object() else {
            return false;
        };
        let Some(mut object) = self.core.doc.object_at(at).cloned() else {
            return false;
        };
        let Some(wrap) = wrap else {
            return self.change_object("Wrap text", |o| set_placement(o, None));
        };
        if let Some(p) = object.placement() {
            return self.change_object("Wrap text", |o| {
                set_placement(o, Some(Placement { wrap, ..p }));
            });
        }
        let Some((x, y, ..)) = self.core.object_frame(at) else {
            return false;
        };
        let page = self.core.page_of(y);
        let left = self.core.page_sheet(page).x;
        let down = (y - self.core.page_top(page)) as f32;
        let like = Placement {
            wrap,
            order: self.core.next_order(),
            ..Placement::default()
        };
        let Some((_, placement)) = self.core.settle_at(None, page, x - left, down, &like) else {
            return false;
        };
        set_placement(&mut object, Some(placement));
        match self.core.doc.replace_object(at, object) {
            Ok(ops) => self.change("Wrap text", ops, at),
            Err(_) => false,
        }
    }

    // ---- Inserting ----

    /// Puts pictures into the line at the caret, or over the selection, as
    /// one undo step. Files that are not pictures are left out; returns how
    /// many went in.
    pub fn insert_pictures(&mut self, files: Vec<(Vec<u8>, String)>) -> usize {
        let mut objects = Vec::new();
        let mut ops = Vec::new();
        for (bytes, name) in files {
            let Some((kind, ending)) = picture_type(&bytes) else {
                continue;
            };
            let (w, h) = natural_size(&bytes).unwrap_or((300, 200));
            let room = self.core.sheet(0).column;
            let s = (room / w.max(1) as f32).min(1.0);
            let key = self.core.doc.new_media_key(ending, objects.len());
            ops.push(DocOp::SetMedia {
                key: key.clone(),
                media: Some(Media {
                    content_type: kind.into(),
                    bytes: Arc::from(bytes),
                }),
            });
            objects.push(Inline::Image(Image {
                media: key,
                width: units(w as f32 * s).max(1),
                height: units(h as f32 * s).max(1),
                description: name,
                ..Image::default()
            }));
        }
        self.insert_objects("Insert picture", objects, ops)
    }

    /// Puts objects into the line at the caret, or over the selection, as
    /// one undo step after `ops`; returns how many. A single one is
    /// selected.
    pub fn insert_objects(
        &mut self,
        label: &str,
        objects: Vec<Inline>,
        mut ops: Vec<DocOp>,
    ) -> usize {
        let count = objects.len();
        if count == 0 {
            return 0;
        }
        let (a, b) = self.core.ordered();
        let mut text = RichText::default();
        let format = self.core.typing_format(a);
        objects
            .into_iter()
            .for_each(|o| text.push_object(o, format.clone()));
        let len = text.len();
        let mut plan = self.core.plan_put(a, b, text);
        ops.append(&mut plan.ops);
        plan.ops = ops;
        if count == 1 {
            let end = plan.after.head;
            plan.after.anchor = Pos::new(end.block, end.offset - len);
        }
        self.history.end_merge();
        let done = self.run(label, None, plan).is_ok();
        self.history.end_merge();
        if done {
            self.core.show_object();
        }
        if done { count } else { 0 }
    }

    /// Puts a shape on the page where `frame`, a place in the view, says, or
    /// near the caret. With `text` it is a text box whose text is edited
    /// next.
    pub fn insert_shape(&mut self, shape: Shape, frame: Option<Rect>, text: Option<&str>) -> bool {
        self.put_shape("Insert shape", None, shape, frame, text, &|_| {})
    }

    /// The same, joined with the step before it that has the key `merge`;
    /// `dress` formats the paragraphs of the text.
    pub(super) fn put_shape(
        &mut self,
        label: &str,
        merge: Option<u64>,
        mut shape: Shape,
        frame: Option<Rect>,
        text: Option<&str>,
        dress: &dyn Fn(&mut ed_model::doc::Paragraph),
    ) -> bool {
        self.core.settle();
        if matches!(self.core.story, Container::Box(_) | Container::Note(_)) {
            self.close_header();
        }
        let frame = match frame {
            Some(f) => {
                (shape.width, shape.height) = (units(f.w), units(f.h));
                f
            }
            None => {
                let c = self.caret_box();
                let left = self.core.page_sheet(0).left;
                let w = px(shape.width);
                let room = self.core.sheet(0).column;
                Rect::new(left + (room - w).max(0.0) / 2.0, c.y, w, px(shape.height))
            }
        };
        let y = self.core.view_top() + f64::from(frame.y);
        let page = match self.core.editing {
            Some(e) => e.page,
            None => self.core.page_of(y).min(self.core.pages_total() - 1),
        };
        let left = self.core.page_sheet(page).x;
        let down = (y - self.core.page_top(page)) as f32;
        let like = Placement {
            order: self.core.next_order(),
            ..shape.placement.unwrap_or_default()
        };
        let spot = self.core.settle_at(None, page, frame.x - left, down, &like);
        let Some((at, placement)) = spot else {
            return false;
        };
        shape.placement = Some(placement);
        let Ok((id, mut ops)) = self.core.doc.insert_shape(at, shape, text) else {
            return false;
        };
        for op in &mut ops {
            if let DocOp::InsertBlocks { blocks, .. } = op {
                for (_, b) in &mut blocks.blocks {
                    if let ed_model::doc::Block::Paragraph(p) = b {
                        dress(p);
                    }
                }
            }
        }
        if merge.is_none() {
            self.history.end_merge();
        }
        let done = self.run(label, merge, Plan::new(ops, covering(at)));
        self.history.end_merge();
        if done.is_err() {
            return false;
        }
        if let Some(id) = id {
            self.edit_box(id);
        }
        true
    }

    // ---- Text in shapes ----

    /// The box whose text is being edited.
    pub fn box_open(&self) -> Option<BoxId> {
        match self.core.editing?.place {
            EditPlace::Box(id) => Some(id),
            _ => None,
        }
    }

    /// The shape whose text is being edited.
    pub fn open_shape(&self) -> Option<&Inline> {
        let id = self.box_open()?;
        let at = self.core.objects.shapes.get(&id)?;
        let shape = self.core.doc.object_at(*at);
        shape.filter(|o| matches!(o, Inline::Shape(s) if s.with_text(id).is_some()))
    }

    /// Does `f` with the shape selected whose text is being edited, and goes
    /// on in its text.
    pub fn on_open_shape<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let Some(id) = self.box_open() else {
            return f(self);
        };
        let sel = self.core.sel;
        self.leave_box();
        let r = f(self);
        if self.edit_box(id) {
            self.select(sel);
        }
        r
    }

    /// Edits the text of a box, from its end.
    pub fn edit_box(&mut self, id: BoxId) -> bool {
        self.close_header();
        if !self.core.enter_box(id) {
            return false;
        }
        self.history.end_merge();
        if let Some(last) = self.core.last_para() {
            let p = Pos::new(last, self.core.para_text(last).len());
            self.core.sel = Selection { anchor: p, head: p };
        }
        self.core.reveal();
        true
    }

    /// Edits the text of the selected shape, which gets a place for it if it
    /// has none.
    pub fn edit_shape_text(&mut self) -> bool {
        let Some(at) = self.core.chosen_object() else {
            return false;
        };
        let Some(Inline::Shape(s)) = self.core.doc.object_at(at).cloned() else {
            return false;
        };
        if let Some(id) = s.text {
            return self.edit_box(id);
        }
        if s.group.is_some() {
            // The first text in it; the others take a click.
            return s.boxes().first().is_some_and(|id| self.edit_box(*id));
        }
        let id = self.core.doc.new_box_id();
        let block = self.core.doc.new_block_id();
        let para = ed_model::doc::Paragraph {
            format: ed_model::doc::ParaFormat {
                align: Some(ed_model::doc::Align::Center),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut ops = vec![DocOp::insert_paragraph(
            Container::Box(id),
            None,
            block,
            para,
        )];
        let shape = Shape {
            text: Some(id),
            text_place: Place::Center,
            ..s
        };
        let Ok(put) = self.core.doc.replace_object(at, Inline::Shape(shape)) else {
            return false;
        };
        ops.extend(put);
        self.change("Add text", ops, at) && self.edit_box(id)
    }

    /// Goes from the text of a box to its shape, which is selected then.
    pub fn leave_box(&mut self) -> bool {
        let Some(id) = self.box_open() else {
            return false;
        };
        let at = self.core.box_anchor(id);
        self.close_header();
        if let Some(at) = at {
            self.select_object(at);
        }
        true
    }

    /// Where a click at a point of the view goes in the text: into the box
    /// it is on, or out of the one being edited.
    pub(crate) fn point_in_text(&mut self, p: Point, extend: bool) -> Point {
        if self.box_open().is_some() {
            if let Some(q) = self.core.point_in_box(p) {
                return q;
            }
            if extend {
                return p;
            }
        }
        if extend {
            return p;
        }
        if let Some(id) = self.core.box_under(p) {
            self.close_header();
            if self.core.enter_box(id) {
                self.history.end_merge();
                self.core.display_list();
                return self.core.point_in_box(p).unwrap_or(p);
            }
        } else if self.box_open().is_some() {
            self.close_header();
        }
        p
    }
}

impl<S: Shaper> Core<S> {
    /// The order of an object that is to lie on all others.
    pub(crate) fn next_order(&self) -> u32 {
        let floats = self
            .doc
            .stories()
            .into_iter()
            .flat_map(|s| self.doc.blocks_within(s));
        let orders = floats.filter_map(|b| match self.doc.block(b) {
            Some(Block::Paragraph(p)) => p
                .text
                .objects
                .iter()
                .filter_map(Inline::placement)
                .map(|p| p.order)
                .max(),
            _ => None,
        });
        let top = orders.max().unwrap_or(251_658_240);
        top.saturating_add(1024)
    }
}
