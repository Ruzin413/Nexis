//! Objects over the cells on the screen: how they look, which are selected,
//! and what the mouse does to them.

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use ed_editor::frame::{self, Handle};
use ed_model::doc::Theme;
use ed_model::sheet::{Anchor, DrawingKind, SheetDrawing};
use ed_model::slides::{Geometry, Shape, ShapeKind, Transform};
use ed_render::{Affine, DisplayList, Point as At, Rect as Box2};
use ed_slides::{NewShape, SlideScene};
use gpui::{
    Bounds, Context, CursorStyle, Modifiers, MouseDownEvent, PathBuilder, Pixels, Point, point, px,
    size,
};

use crate::chart_view::{Edge, SharedPainter, dragged};
use crate::objects::{MediaMap, emu, exchanged, ink, kind_of, media_of, on_side, shape_of, stage};
use crate::objects_type::Typing;
use crate::paint::{Draw, Layout, color};
use crate::proof_objects::ReadObjects;
use crate::view::{Drag, SheetView, theme};

/// Half the side of a handle.
const HANDLE: f32 = 4.0;
/// How far from a line or a handle the mouse still takes hold of it.
const REACH: f32 = 4.0;
/// How near an object goes to the edge of another one, or of a cell.
const SNAP: f32 = 5.0;
const GUIDE: u32 = 0xe8_4c_3d;
const FORM_HANDLE: u32 = 0xff_c0_00;
/// No middle to snap to: a sheet has none.
const NOWHERE: (f32, f32) = (-4e7, -4e7);

/// What the mouse holds of an object.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Grip {
    Move,
    /// A side, a corner, the end of a line, or the handle that turns it.
    Handle(Handle),
    /// One of the yellow handles.
    Form(usize),
}

/// An object as it was read, until its content changes.
pub(crate) struct Known {
    kind: DrawingKind,
    pub shape: Shape,
    pub media: Rc<MediaMap>,
    /// How its text looks, once it was selected.
    pub text: OnceCell<ed_slides::TextState>,
    pub letters: OnceCell<crate::LetterState>,
}

impl Known {
    pub fn new(d: &SheetDrawing, theme: &Theme) -> Self {
        let mut media = MediaMap::new();
        let shape = shape_of(d, theme, &mut media);
        Known {
            kind: d.kind.clone(),
            media: Rc::new(media_of(&shape, &media)),
            shape,
            text: OnceCell::new(),
            letters: OnceCell::new(),
        }
    }

    pub fn is_line(&self) -> bool {
        match &self.shape.kind {
            ShapeKind::Auto(a) => {
                a.geometry == Geometry::Line || ed_slides::form::is_line(a.geometry.preset_name())
            }
            _ => false,
        }
    }

    /// Whether one can write in it.
    pub fn takes_text(&self) -> bool {
        matches!(self.shape.kind, ShapeKind::Auto(_)) && !self.is_line()
    }

    pub fn is_picture(&self) -> bool {
        matches!(self.shape.kind, ShapeKind::Picture(_))
    }
}

/// Whether two are the same without comparing what they hold.
pub(crate) fn same(a: &DrawingKind, b: &DrawingKind) -> bool {
    match (a, b) {
        (DrawingKind::Shape(a), DrawingKind::Shape(b)) => Arc::ptr_eq(&a.xml, &b.xml),
        (DrawingKind::Picture(a), DrawingKind::Picture(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

/// An object laid out.
pub(crate) struct Laid {
    known: Rc<Known>,
    turn: (i32, bool, bool),
    /// At 100%.
    size: (f32, f32),
    zoom: f32,
    pub list: Rc<DisplayList>,
    pub scene: Rc<SlideScene>,
    /// The places of the yellow handles, at 100% from the corner.
    pub form: Vec<At>,
}

/// What the view keeps for objects besides [`crate::chart_view::Drawings`].
#[derive(Default)]
pub(crate) struct Objects {
    /// Others that are selected too, and the one they were selected with.
    also: (usize, Vec<usize>),
    known: HashMap<(usize, usize), Rc<Known>>,
    laid: HashMap<(usize, usize), Rc<Laid>>,
    pub typing: Option<Typing>,
    /// What the next drag over the cells draws.
    pub pen: Option<NewShape>,
    /// The shape under the pen, or with the yellow handle where it is now.
    pub trial: Option<Rc<Known>>,
    pub keys: Modifiers,
    /// The object was the only one selected when it was pressed.
    pub again: bool,
    guides: Vec<(Point<Pixels>, Point<Pixels>)>,
    pub copied: Option<crate::objects_edit::Copied>,
    /// Steps to undo before and after the last small move.
    pub nudged: Option<(usize, usize)>,
    /// The same for what was typed last in the list of a diagram.
    pub listed: Option<(usize, usize)>,
    /// What the spelling was asked for.
    pub read: RefCell<ReadObjects>,
    pub pane: crate::objects_pane::Pane,
}

impl Objects {
    /// Forgets how the objects look.
    pub fn forget(&mut self) {
        self.known.clear();
        self.laid.clear();
        self.read.get_mut().clear();
    }
}

/// An object on the screen: its box before it is turned, off screen parts
/// included, and the part of the grid that shows it.
#[derive(Clone, Debug)]
pub(crate) struct Placed {
    pub index: usize,
    pub area: Bounds<Pixels>,
    /// In 60,000ths of a degree, clockwise.
    pub rotation: i32,
    pub flip_h: bool,
    pub flip_v: bool,
    pub line: bool,
    /// A chart: it stays upright.
    pub upright: bool,
    pub clip: Bounds<Pixels>,
    pub pane: usize,
}

pub(crate) fn exchange(b: Bounds<Pixels>) -> Bounds<Pixels> {
    let half = (b.size.width - b.size.height) / 2.0;
    Bounds::new(
        b.origin + point(half, -half),
        size(b.size.height, b.size.width),
    )
}

fn at(p: Point<Pixels>) -> At {
    At::new(f32::from(p.x), f32::from(p.y))
}

fn back(p: At) -> Point<Pixels> {
    point(px(p.x), px(p.y))
}

fn box2(b: Bounds<Pixels>) -> Box2 {
    let (o, s) = (at(b.origin), b.size);
    Box2::new(o.x, o.y, f32::from(s.width), f32::from(s.height))
}

impl Placed {
    fn degrees(&self) -> f32 {
        self.rotation as f32 / 60_000.0
    }

    /// In pixels of the screen, as the frame functions want it.
    pub fn transform(&self) -> Transform {
        let b = box2(self.area);
        Transform {
            x: emu(b.x),
            y: emu(b.y),
            width: emu(b.w),
            height: emu(b.h),
            rotation: self.rotation,
            flip_h: self.flip_h,
            flip_v: self.flip_v,
        }
    }

    fn with(&self, t: Transform) -> Placed {
        let px = |v: i64| px(ed_slides::px(v));
        Placed {
            area: Bounds::new(point(px(t.x), px(t.y)), size(px(t.width), px(t.height))),
            rotation: t.rotation,
            flip_h: t.flip_h,
            flip_v: t.flip_v,
            ..self.clone()
        }
    }

    /// The upright box around it as it is turned.
    pub fn bounds(&self) -> Bounds<Pixels> {
        let b = self.with(self.transform().bounds()).area;
        // A line has no width of its own.
        match self.line {
            true => b.dilate(px(REACH)),
            false => b,
        }
    }

    /// The box its anchor has.
    pub fn anchored(&self) -> Bounds<Pixels> {
        match on_side(self.rotation) {
            true => exchange(self.area),
            false => self.area,
        }
    }

    pub fn handles(&self) -> Vec<(Handle, Point<Pixels>)> {
        let all = frame::handles(
            box2(self.area),
            self.degrees(),
            self.flip_h,
            self.flip_v,
            self.line,
        );
        let all = all.into_iter().map(|(h, p)| (h, back(p)));
        all.filter(|(h, _)| !self.upright || *h != Handle::Rotate)
            .collect()
    }

    /// The pixel at 100% from the corner of the box before it was turned,
    /// for a point of the window.
    pub fn local(&self, pos: Point<Pixels>, zoom: f32) -> At {
        let p = pos - self.area.origin;
        At::new(f32::from(p.x) / zoom, f32::from(p.y) / zoom)
    }

    fn turning(&self) -> Affine {
        let b = box2(self.area);
        let middle = At::new(b.x + b.w / 2.0, b.y + b.h / 2.0);
        Affine::rotation(middle, self.degrees(), self.flip_h, self.flip_v)
    }

    /// This after the mouse took `grip` from `from` as far as `by`.
    /// `lead` is the object that was taken hold of.
    fn moved(
        &self,
        grip: Grip,
        from: Point<Pixels>,
        by: Point<Pixels>,
        lead: &Placed,
        ratio: bool,
        shift: bool,
    ) -> Placed {
        let (dx, dy) = (f32::from(by.x), f32::from(by.y));
        let t = self.transform();
        match grip {
            Grip::Form(_) => self.clone(),
            Grip::Move => Placed {
                area: Bounds::new(self.area.origin + by, self.area.size),
                ..self.clone()
            },
            Grip::Handle(Handle::Rotate) if self.upright => self.clone(),
            Grip::Handle(Handle::Rotate) => {
                let lead = lead.transform();
                let to = frame::rotation_towards(lead, at(from + by), shift);
                let turn = i64::from(t.rotation) + i64::from(to) - i64::from(lead.rotation);
                let rotation = turn.rem_euclid(21_600_000) as i32;
                Placed {
                    rotation,
                    ..self.clone()
                }
            }
            Grip::Handle(h) if self.upright => Placed {
                area: dragged(self.area, Edge::of(h), by),
                ..self.clone()
            },
            Grip::Handle(h) => self.with(frame::resize(t, h, dx, dy, ratio)),
        }
    }
}

impl SheetView {
    // ---- What is selected ----

    /// The selected objects, from back to front.
    pub(crate) fn chosen(&self) -> Vec<usize> {
        let count = self.book.drawings(self.sheet).len();
        let Some(picked) = self.drawings.picked.filter(|i| *i < count) else {
            return Vec::new();
        };
        let mut all = vec![picked];
        let also = &self.drawings.objects.also;
        if also.0 == picked {
            all.extend(also.1.iter().filter(|i| **i < count));
        }
        all.sort_unstable();
        all.dedup();
        all
    }

    pub(crate) fn is_chosen(&self, index: usize) -> bool {
        let Some(picked) = self.drawings.picked else {
            return false;
        };
        let also = &self.drawings.objects.also;
        picked == index || also.0 == picked && also.1.contains(&index)
    }

    pub(crate) fn choose(&mut self, all: Vec<usize>) {
        self.drawings.picked = all.last().copied();
        if let Some(picked) = self.drawings.picked {
            self.drawings.objects.also = (picked, all);
        }
    }

    /// Adds an object to the selection, or takes it out.
    pub(crate) fn choose_too(&mut self, index: usize) {
        let mut all = self.chosen();
        match all.iter().position(|i| *i == index) {
            Some(i) => drop(all.remove(i)),
            None => all.push(index),
        }
        self.choose(all);
    }

    /// The object before or after the selected one.
    pub(crate) fn choose_next(&mut self, before: bool) {
        let list = self.book.drawings(self.sheet);
        let shown = |i: &usize| !list[*i].hidden && list[*i].kind != DrawingKind::Other;
        let shown: Vec<usize> = (0..list.len()).filter(shown).collect();
        let Some(picked) = self.drawings.picked else {
            return;
        };
        let here = shown.iter().position(|i| *i == picked).unwrap_or(0);
        let step = if before { shown.len() - 1 } else { 1 };
        if let Some(next) = shown.get((here + step) % shown.len().max(1)) {
            self.choose(vec![*next]);
        }
    }

    // ---- What they look like ----

    /// The object as a shape; `None` for a chart.
    pub(crate) fn known(&mut self, index: usize) -> Option<Rc<Known>> {
        let d = self.book.drawings(self.sheet).get(index)?;
        if matches!(d.kind, DrawingKind::Chart(_) | DrawingKind::Other) {
            return None;
        }
        let key = (self.sheet, index);
        if let Some(k) = self.drawings.objects.known.get(&key)
            && same(&k.kind, &d.kind)
        {
            return Some(k.clone());
        }
        let known = Rc::new(Known::new(d, &self.book.object_theme()));
        self.drawings.objects.known.insert(key, known.clone());
        Some(known)
    }

    /// The object as it was read last, if it did not change since.
    pub(crate) fn known_now(&self, index: usize) -> Option<&Rc<Known>> {
        let d = self.book.drawings(self.sheet).get(index)?;
        let known = self.drawings.objects.known.get(&(self.sheet, index))?;
        same(&known.kind, &d.kind).then_some(known)
    }

    /// Finds out what the ribbon wants to know about the selected objects.
    pub(crate) fn know_chosen(&mut self) {
        let chosen = self.chosen();
        for (n, i) in chosen.iter().enumerate() {
            let Some(known) = self.known(*i).filter(|_| n == 0) else {
                continue;
            };
            let painter = self.drawings.painter.clone();
            if let Some(painter) = painter.filter(|_| known.text.get().is_none()) {
                let theme = &self.book.object_theme();
                let shapes = vec![known.shape.clone()];
                let (stage, _) = stage(painter, theme, shapes, MediaMap::new());
                let _ = known.text.set(stage.text_state());
                let _ = known.letters.set(crate::LetterState::of(&stage));
            }
        }
    }

    /// How an object that is known is turned and mirrored.
    pub(crate) fn turned(&mut self, index: usize) -> (i32, bool, bool, bool) {
        let known = self.known(index);
        known.map_or((0, false, false, false), |k| {
            let t = k.shape.transform.unwrap_or_default();
            (t.rotation, t.flip_h, t.flip_v, k.is_line())
        })
    }

    /// Lays out an object, `size` large at 100%, unless it was already.
    pub(crate) fn lay(&mut self, p: &Placed, painter: &SharedPainter) -> Option<Rc<Laid>> {
        let zoom = self.zoom();
        let round = |v: Pixels| (f32::from(v) / zoom * 100.0).round() / 100.0;
        let size = (round(p.area.size.width), round(p.area.size.height));
        let turn = (p.rotation, p.flip_h, p.flip_v);
        let trial = self.drawings.objects.trial.clone();
        let known = match trial.filter(|_| self.drawings.picked == Some(p.index)) {
            Some(trial) => trial,
            None => self.known(p.index)?,
        };
        let key = (self.sheet, p.index);
        if let Some(l) = self.drawings.objects.laid.get(&key)
            && Rc::ptr_eq(&l.known, &known)
            && (l.size, l.turn, l.zoom) == (size, turn, zoom)
        {
            return Some(l.clone());
        }
        let laid = Rc::new(self.lay_out(known, turn, size, painter)?);
        self.drawings.objects.laid.insert(key, laid.clone());
        Some(laid)
    }

    pub(crate) fn lay_out(
        &self,
        known: Rc<Known>,
        turn: (i32, bool, bool),
        size: (f32, f32),
        painter: &SharedPainter,
    ) -> Option<Laid> {
        let mut shape = known.shape.clone();
        shape.transform = Some(Transform {
            x: 0,
            y: 0,
            width: emu(size.0),
            height: emu(size.1),
            rotation: turn.0,
            flip_h: turn.1,
            flip_v: turn.2,
        });
        let theme = &self.book.object_theme();
        let (mut stage, ids) = stage(painter.clone(), theme, vec![shape], (*known.media).clone());
        let scene = stage.scene(0)?;
        let form = ids.first().map_or(Vec::new(), |id| stage.form_handles(*id));
        let zoom = self.zoom();
        let items = ink(&scene, zoom);
        Some(Laid {
            known,
            turn,
            size,
            zoom,
            list: Rc::new(DisplayList { items }),
            scene,
            form,
        })
    }

    /// Whether it is drawn as a shape: a picture is one when it is turned.
    pub(crate) fn is_object(&self, index: usize, p: &Placed) -> bool {
        let d = self.book.drawings(self.sheet).get(index);
        d.is_some_and(|d| match d.kind {
            DrawingKind::Shape(_) => true,
            DrawingKind::Picture(_) => (p.rotation, p.flip_h, p.flip_v) != (0, false, false),
            _ => false,
        })
    }

    /// Draws a shape, or a picture that is turned.
    pub(crate) fn draw_object(&mut self, p: &Placed, d: &mut Vec<Draw>) {
        let Some(painter) = self.drawings.painter.clone() else {
            return;
        };
        if let Some((list, media)) = self.typed_face(p.index) {
            return d.push(Draw::Shape(list, painter, media, p.area.origin, p.clip));
        }
        if let Some(l) = self.lay(p, &painter) {
            let media = l.known.media.clone();
            d.push(Draw::Shape(
                l.list.clone(),
                painter,
                media,
                p.area.origin,
                p.clip,
            ));
        }
    }

    /// The frames and handles of what is selected.
    pub(crate) fn draw_handles(&self, placed: &[Placed], d: &mut Vec<Draw>) {
        let line = color(theme::EXCEL);
        for p in placed.iter().filter(|p| self.is_chosen(p.index)) {
            let p = self.shown(p);
            let b = box2(p.area);
            let turn = p.turning();
            let corners = [
                (b.x, b.y),
                (b.x + b.w, b.y),
                (b.x + b.w, b.y + b.h),
                (b.x, b.y + b.h),
            ]
            .map(|(x, y)| back(turn.apply(At::new(x, y))));
            let handles = p.handles();
            let mut path = PathBuilder::stroke(px(1.));
            if !p.line {
                path.move_to(corners[0]);
                corners[1..].iter().for_each(|c| path.line_to(*c));
                path.close();
            }
            let of = |which| handles.iter().find(|h| h.0 == which).map(|h| h.1);
            if let (Some(top), Some(turn)) = (of(Handle::N), of(Handle::Rotate)) {
                // From the handle that turns it to the nearer side.
                let bottom = of(Handle::S).unwrap_or(top);
                let far = |q: Point<Pixels>| (q - turn).magnitude();
                path.move_to(turn);
                path.line_to(if far(top) <= far(bottom) { top } else { bottom });
            }
            if let Ok(path) = path.build() {
                d.push(Draw::Path(path, line, p.clip));
            }
            for (_, at) in &handles {
                d.push(Draw::Quad(knob(*at, color(theme::SURFACE)), p.clip));
            }
            for at in self.form_places(&p) {
                d.push(Draw::Quad(knob(at, color(FORM_HANDLE)), p.clip));
            }
        }
        for (a, b) in &self.drawings.objects.guides {
            let mut path = PathBuilder::stroke(px(1.));
            path.move_to(*a);
            path.line_to(*b);
            if let (Ok(path), Some(p)) = (path.build(), placed.first()) {
                d.push(Draw::Path(path, color(GUIDE), p.clip));
            }
        }
    }

    /// The yellow handles of the only object selected.
    fn form_places(&self, p: &Placed) -> Vec<Point<Pixels>> {
        let only = self.chosen() == [p.index];
        if !only || self.drawings.objects.typing.is_some() {
            return Vec::new();
        }
        let zoom = self.zoom();
        let laid = self.drawings.objects.laid.get(&(self.sheet, p.index));
        let places = laid.map_or(&[][..], |l| &l.form);
        let place = |f: &At| p.area.origin + point(px(f.x * zoom), px(f.y * zoom));
        places.iter().map(place).collect()
    }

    // ---- The mouse ----

    /// Where an object shows while it is dragged.
    pub(crate) fn shown(&self, p: &Placed) -> Placed {
        let Drag::Object { grip, from, by } = self.drag else {
            return p.clone();
        };
        if by == Point::default() || !self.is_chosen(p.index) {
            return p.clone();
        }
        let same = |q: &&Placed| Some(q.index) == self.drawings.picked && q.pane == p.pane;
        let lead = self.drawings.placed.iter().find(same).unwrap_or(p);
        let shift = self.drawings.objects.keys.shift;
        p.moved(grip, from, by, lead, self.keeps_ratio(p.index), shift)
    }

    /// Corners keep the proportions of a picture, and of all others with
    /// Shift.
    fn keeps_ratio(&self, index: usize) -> bool {
        let known = self.drawings.objects.known.get(&(self.sheet, index));
        let shift = self.drawings.objects.keys.shift;
        known.is_some_and(|k| k.is_picture()) != shift
    }

    /// What shows a hand or arrows under the mouse.
    pub(crate) fn drawing_grips(&self) -> Vec<(CursorStyle, Bounds<Pixels>)> {
        if self.drawings.objects.pen.is_some() {
            let grid = self.layout.as_ref().map(|l| l.bounds);
            return grid
                .map(|b| (CursorStyle::Crosshair, b))
                .into_iter()
                .collect();
        }
        let mut out = Vec::new();
        for p in &self.drawings.placed {
            let style = match self.is_typing_in(p.index) {
                true => CursorStyle::IBeam,
                false => CursorStyle::PointingHand,
            };
            out.push((style, p.bounds().intersect(&p.clip)));
        }
        for p in &self.drawings.placed {
            if !self.is_chosen(p.index) {
                continue;
            }
            for (h, at) in p.handles() {
                out.push((cursor(h, p), square(at).intersect(&p.clip)));
            }
            for at in self.form_places(p) {
                out.push((CursorStyle::PointingHand, square(at).intersect(&p.clip)));
            }
        }
        out
    }

    /// The object at `pos` and what the mouse would hold of it.
    pub(crate) fn drawing_at(&self, pos: Point<Pixels>) -> Option<(usize, Grip)> {
        let on = |p: &&Placed| p.clip.contains(&pos);
        let near = |at: Point<Pixels>| square(at).dilate(px(2.)).contains(&pos);
        let chosen = self.chosen();
        for p in self.drawings.placed.iter().filter(on) {
            if chosen.binary_search(&p.index).is_err() {
                continue;
            }
            if let Some(i) = self.form_places(p).into_iter().position(near) {
                return Some((p.index, Grip::Form(i)));
            }
            if let Some((h, _)) = p.handles().into_iter().find(|(_, at)| near(*at)) {
                return Some((p.index, Grip::Handle(h)));
            }
        }
        let mut hit = self.drawings.placed.iter().rev().filter(on);
        hit.find(|p| self.is_on(p, pos))
            .map(|p| (p.index, Grip::Move))
    }

    /// Whether `pos` is on what the object draws: beside a line, or between
    /// the shapes of a group, are the cells.
    fn is_on(&self, p: &Placed, pos: Point<Pixels>) -> bool {
        if !p.bounds().contains(&pos) {
            return false;
        }
        let laid = self.drawings.objects.laid.get(&(self.sheet, p.index));
        match laid.filter(|_| !p.upright) {
            None => p.area.contains(&pos),
            Some(l) => {
                let zoom = self.zoom();
                let tol = if p.line { REACH / zoom } else { 0.0 };
                l.scene.shape_at(p.local(pos, zoom), tol).is_some()
            }
        }
    }

    /// A press on an object.
    pub(crate) fn press_object(
        &mut self,
        index: usize,
        grip: Grip,
        e: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        if self.is_typing_in(index) && grip == Grip::Move {
            return self.press_text(e, cx);
        }
        if !self.finish_edit(cx) {
            return;
        }
        let more = e.modifiers.shift || e.modifiers.control;
        let before = self.chosen();
        self.drawings.objects.again = before == [index];
        self.drawings.objects.keys = e.modifiers;
        if grip == Grip::Move {
            match (more, before.binary_search(&index).is_ok()) {
                // With Ctrl a selected one is copied when it is dragged.
                (true, true) if e.modifiers.control => {}
                (true, _) => {
                    self.choose_too(index);
                    return self.done(cx);
                }
                (false, true) => self.choose_as_lead(index, before),
                (false, false) => self.choose(vec![index]),
            }
            if e.click_count >= 2 {
                return self.open_object(index, e.position, cx);
            }
        } else {
            self.choose_as_lead(index, before);
        }
        self.drag = Drag::Object {
            grip,
            from: e.position,
            by: Point::default(),
        };
        self.done(cx);
    }

    fn choose_as_lead(&mut self, index: usize, all: Vec<usize>) {
        self.drawings.picked = Some(index);
        self.drawings.objects.also = (index, all);
    }

    /// A double click: the text of a shape, or the dialog of a chart.
    fn open_object(&mut self, index: usize, pos: Point<Pixels>, cx: &mut Context<Self>) {
        match self.known(index) {
            None => self.open_chart(cx),
            Some(_) => {
                self.start_typing(index, Some(pos));
                self.done(cx);
            }
        }
    }

    pub(crate) fn drag_object(
        &mut self,
        grip: Grip,
        from: Point<Pixels>,
        before: Point<Pixels>,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let by = pos - from;
        let far = |d: Pixels| d.abs() >= px(3.);
        // A click with a trembling hand moves nothing.
        if before == Point::default() && !far(by.x) && !far(by.y) {
            return;
        }
        let (by, guides) = self.adjusted(grip, by);
        self.drawings.objects.guides = guides;
        self.drag = Drag::Object { grip, from, by };
        if let Grip::Form(i) = grip {
            self.try_form(i, from + by);
        }
        cx.notify();
    }

    /// `by` along one line with Shift, onto the lines of the cells with Alt,
    /// and else onto the edges and middles of other objects, with the lines
    /// that show it.
    #[allow(clippy::type_complexity)]
    fn adjusted(
        &self,
        grip: Grip,
        by: Point<Pixels>,
    ) -> (Point<Pixels>, Vec<(Point<Pixels>, Point<Pixels>)>) {
        let keys = self.drawings.objects.keys;
        let picked = self.drawings.picked;
        let lead = self
            .drawings
            .placed
            .iter()
            .find(|p| Some(p.index) == picked);
        let Some(lead) = lead else {
            return (by, Vec::new());
        };
        let b = box2(lead.bounds());
        let (dx, dy) = (f32::from(by.x), f32::from(by.y));
        if grip == Grip::Move && keys.shift {
            let by = match dx.abs() >= dy.abs() {
                true => point(by.x, px(0.)),
                false => point(px(0.), by.y),
            };
            return (by, Vec::new());
        }
        if keys.alt {
            // Which of its edges go to a line between cells.
            let (x, y) = match grip {
                Grip::Move => (Some(b.x), Some(b.y)),
                Grip::Handle(h) if h != Handle::Rotate && lead.rotation == 0 => {
                    let e = Edge::of(h);
                    let edge = |at: i8, from: f32, len: f32| match at {
                        -1 => Some(from),
                        1 => Some(from + len),
                        _ => None,
                    };
                    (edge(e.x, b.x, b.w), edge(e.y, b.y, b.h))
                }
                _ => (None, None),
            };
            let Some(l) = &self.layout else {
                return (by, Vec::new());
            };
            let (left, top) = (f32::from(l.bounds.origin.x), f32::from(l.bounds.origin.y));
            let to = |edge: Option<f32>, d: f32, from: f32, lines: &[(u32, f32, f32)]| {
                let Some(edge) = edge else { return d };
                let want = edge + d - from;
                let ends = lines.iter().flat_map(|l| [l.1, l.1 + l.2]);
                let near = ends.min_by(|a, b| (a - want).abs().total_cmp(&(b - want).abs()));
                near.map_or(d, |n| n + from - edge)
            };
            let by = point(px(to(x, dx, left, &l.cols)), px(to(y, dy, top, &l.rows)));
            return (by, Vec::new());
        }
        if grip != Grip::Move {
            return (by, Vec::new());
        }
        let others = self.drawings.placed.iter();
        let others = others.filter(|p| p.pane == lead.pane && !self.is_chosen(p.index));
        let others: Vec<Box2> = others.map(|p| box2(p.bounds())).collect();
        let (x, y, lines) = frame::snap(b, dx, dy, &others, NOWHERE, SNAP);
        let Some(l) = &self.layout else {
            return (by, Vec::new());
        };
        // The lines go over all of the grid.
        let g = l.bounds;
        let lines = lines.into_iter().map(|(a, z)| match a.x == z.x {
            true => (point(px(a.x), g.top()), point(px(a.x), g.bottom())),
            false => (point(g.left(), px(a.y)), point(g.right(), px(a.y))),
        });
        (point(px(x), px(y)), lines.collect())
    }

    /// Shows the shape with a yellow handle at `to`.
    fn try_form(&mut self, handle: usize, to: Point<Pixels>) {
        let index = self.drawings.picked;
        let placed = self.drawings.placed.iter().find(|p| Some(p.index) == index);
        let (Some(p), Some(painter)) = (placed.cloned(), self.drawings.painter.clone()) else {
            return;
        };
        let Some(known) = self.known(p.index) else {
            return;
        };
        let zoom = self.zoom();
        let mut shape = known.shape.clone();
        let size = p.area.size / zoom;
        shape.transform = Some(Transform {
            x: 0,
            y: 0,
            width: emu(f32::from(size.width)),
            height: emu(f32::from(size.height)),
            ..p.transform()
        });
        let theme = &self.book.object_theme();
        let (mut stage, ids) = stage(painter, theme, vec![shape], (*known.media).clone());
        let moved = ids
            .first()
            .map(|id| stage.drag_form(*id, handle, p.local(to, zoom)));
        if let (Some(Ok(())), [now]) = (moved, crate::objects::staged(&stage)) {
            self.drawings.objects.trial = Some(Rc::new(Known {
                kind: known.kind.clone(),
                shape: Shape {
                    transform: known.shape.transform,
                    ..now.clone()
                },
                media: known.media.clone(),
                text: OnceCell::new(),
                letters: OnceCell::new(),
            }));
        }
    }

    /// The mouse lets go of what it dragged.
    pub(crate) fn drop_object(
        &mut self,
        grip: Grip,
        from: Point<Pixels>,
        by: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.drawings.objects.guides.clear();
        if by == Point::default() {
            return self.click_object(grip, from, cx);
        }
        let label = match grip {
            Grip::Move => "Move",
            Grip::Handle(Handle::Rotate) => "Rotate",
            Grip::Handle(_) => "Resize",
            Grip::Form(_) => return self.keep_form(cx),
        };
        let chosen = self.chosen();
        // As it was shown last; the drag is still on while that is asked.
        self.drag = Drag::Object { grip, from, by };
        let mut places = Vec::new();
        for i in &chosen {
            let placed = self.drawings.placed.iter().find(|p| p.index == *i);
            places.push(placed.map(|p| self.shown(p)));
        }
        self.drag = Drag::None;
        let copy = grip == Grip::Move && self.drawings.objects.keys.control;
        let mut list = self.book.drawings(self.sheet).to_vec();
        let zoom = self.zoom();
        let panes = self.layout.as_ref().map_or(Vec::new(), |l| l.split_up());
        for (i, p) in chosen.iter().zip(places) {
            let old = &list[*i];
            let new = match p {
                Some(p) => {
                    let Some((pane, _)) = panes.get(p.pane) else {
                        continue;
                    };
                    let Some(anchor) = self.anchor_at(pane, &old.anchor, p.anchored()) else {
                        continue;
                    };
                    let resized = grip != Grip::Move;
                    self.with_place(old, anchor, resized.then(|| p.transform()), zoom)
                }
                // Selected, but not on the screen.
                None if grip == Grip::Move => {
                    let (dx, dy) = (f32::from(by.x) / zoom, f32::from(by.y) / zoom);
                    let anchor = self.pushed(&old.anchor, emu(dx), emu(dy));
                    self.with_place(old, anchor, None, zoom)
                }
                None => continue,
            };
            match copy {
                true => list.push(SheetDrawing {
                    source: None,
                    ..new
                }),
                false => list[*i] = new,
            }
        }
        if copy {
            self.name_new(&mut list, chosen.len());
            let from = list.len() - chosen.len();
            self.change_drawings("Copy", list, cx);
            self.choose((from..from + chosen.len()).collect());
        } else {
            self.change_drawings(label, list, cx);
        }
        self.done(cx);
    }

    /// `d` at another place; `turned` is its new box on the screen when it
    /// was not only moved.
    pub(crate) fn with_place(
        &self,
        d: &SheetDrawing,
        anchor: Anchor,
        turned: Option<Transform>,
        zoom: f32,
    ) -> SheetDrawing {
        let mut new = SheetDrawing {
            anchor,
            ..d.clone()
        };
        let Some(t) = turned else { return new };
        if !matches!(d.kind, DrawingKind::Shape(_) | DrawingKind::Picture(_)) {
            return new;
        }
        let at100 = |v: i64| (v as f64 / f64::from(zoom)).round() as i64;
        let theme = &self.book.object_theme();
        let mut media = MediaMap::new();
        let mut shape = shape_of(d, theme, &mut media);
        let (x, y) = self.absolute(&anchor);
        let (width, height) = (at100(t.width), at100(t.height));
        let (x, y) = match on_side(t.rotation) {
            // The corner of the anchor's box, whose sides are exchanged.
            true => {
                let (x, y, ..) = exchanged(x, y, height, width);
                (x, y)
            }
            false => (x, y),
        };
        shape.transform = Some(Transform {
            x,
            y,
            width,
            height,
            ..t
        });
        if let Ok(kind) = kind_of(&shape, Some(&d.kind), theme, &media) {
            new.kind = kind;
        }
        new
    }

    /// Keeps the shape as the yellow handle made it.
    fn keep_form(&mut self, cx: &mut Context<Self>) {
        let trial = self.drawings.objects.trial.take();
        if let (Some(trial), Some(index)) = (trial, self.drawings.picked) {
            let theme = self.book.object_theme();
            let mut list = self.book.drawings(self.sheet).to_vec();
            let kept = kind_of(&trial.shape, Some(&trial.kind), &theme, &trial.media);
            if let (Ok(kind), Some(d)) = (kept, list.get_mut(index)) {
                d.kind = kind;
                self.change_drawings("Change shape", list, cx);
            }
        }
        self.done(cx);
    }

    /// A click without a drag: on one of several it selects that one, on the
    /// only one it goes into its text.
    fn click_object(&mut self, grip: Grip, at: Point<Pixels>, cx: &mut Context<Self>) {
        let (Grip::Move, Some(index)) = (grip, self.drawings.picked) else {
            return self.done(cx);
        };
        if self.drawings.objects.keys.control {
            self.choose_too(index);
        } else if !self.drawings.objects.again {
            self.choose(vec![index]);
        } else if self.known(index).is_some_and(|k| k.takes_text()) {
            self.start_typing(index, Some(at));
        }
        self.done(cx);
    }

    // ---- Drawing a new one ----

    /// The next drag over the cells draws this.
    pub fn draw_next(&mut self, kind: NewShape, cx: &mut Context<Self>) {
        if self.finish_edit(cx) {
            self.drawings.picked = None;
            self.drawings.objects.pen = Some(kind);
        }
        self.done(cx);
    }

    /// The box from `from` to `to`; with Shift as high as wide.
    fn pen_box(&self, kind: NewShape, from: Point<Pixels>, to: Point<Pixels>) -> Box2 {
        let (mut w, mut h) = (f32::from(to.x - from.x), f32::from(to.y - from.y));
        if self.drawings.objects.keys.shift {
            let most = w.abs().max(h.abs());
            if !kind.is_line() || w.abs().min(h.abs()) > most * 0.41 {
                (w, h) = (most.copysign(w), most.copysign(h));
            } else if w.abs() > h.abs() {
                h = 0.0;
            } else {
                w = 0.0;
            }
        }
        Box2::new(f32::from(from.x), f32::from(from.y), w, h)
    }

    pub(crate) fn draw_pen(&self, l: &Layout, d: &mut Vec<Draw>) {
        let (Drag::Pen { from, to }, Some(kind)) = (self.drag, self.drawings.objects.pen) else {
            return;
        };
        let b = self.pen_box(kind, from, to);
        let mut path = PathBuilder::stroke(px(1.));
        let (a, z) = (At::new(b.x, b.y), At::new(b.x + b.w, b.y + b.h));
        path.move_to(back(a));
        if !kind.is_line() {
            path.line_to(back(At::new(z.x, a.y)));
            path.line_to(back(z));
            path.line_to(back(At::new(a.x, z.y)));
        }
        match kind.is_line() {
            true => path.line_to(back(z)),
            false => path.close(),
        }
        if let Ok(path) = path.build() {
            d.push(Draw::Path(path, color(theme::EXCEL), l.bounds));
        }
    }

    /// The pen is lifted: a click gives the usual size.
    pub(crate) fn lift_pen(
        &mut self,
        from: Point<Pixels>,
        to: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(kind) = self.drawings.objects.pen.take() else {
            return;
        };
        let mut b = self.pen_box(kind, from, to);
        let zoom = self.zoom();
        if b.w.abs() < 4.0 && b.h.abs() < 4.0 {
            (b.w, b.h) = match kind {
                NewShape::TextBox => (192.0 * zoom, 64.0 * zoom),
                k if k.is_line() => (96.0 * zoom, 0.0),
                _ => (96.0 * zoom, 96.0 * zoom),
            };
        }
        self.insert_shape(kind, b, cx);
        self.done(cx);
    }

    /// The pane of the cells at `pos`, for placing something there.
    pub(crate) fn pane_at(&self, pos: Point<Pixels>) -> Option<Layout> {
        let mut panes = self.layout.as_ref()?.split_up();
        let on = panes.iter().position(|(_, clip)| clip.contains(&pos));
        match on {
            Some(i) => Some(panes.swap_remove(i).0),
            None => panes.pop().map(|p| p.0),
        }
    }

    /// Lets go of what a drag showed.
    pub(crate) fn forget_trial(&mut self) {
        self.drawings.objects.trial = None;
        self.drawings.objects.guides.clear();
    }

    pub(crate) fn set_keys(&mut self, keys: Modifiers) {
        self.drawings.objects.keys = keys;
    }
}

fn square(at: Point<Pixels>) -> Bounds<Pixels> {
    let half = px(HANDLE);
    Bounds::new(at - point(half, half), size(half * 2.0, half * 2.0))
}

fn knob(at: Point<Pixels>, inside: gpui::Hsla) -> gpui::PaintQuad {
    gpui::quad(
        square(at),
        px(HANDLE),
        inside,
        px(1.),
        color(theme::EXCEL),
        gpui::BorderStyle::Solid,
    )
}

/// The arrows for a handle, along the way it goes on a turned object.
fn cursor(h: Handle, p: &Placed) -> CursorStyle {
    let around = match h {
        Handle::Rotate => return CursorStyle::OpenHand,
        Handle::Start | Handle::End => return CursorStyle::Crosshair,
        Handle::N | Handle::S => 0,
        Handle::NE | Handle::SW => 1,
        Handle::E | Handle::W => 2,
        Handle::SE | Handle::NW => 3,
    };
    let mirrored = p.flip_h != p.flip_v && around % 2 == 1;
    let around = if mirrored { 4 - around } else { around };
    let eighths = (p.degrees() / 45.0).round() as i32;
    match (around + eighths).rem_euclid(4) {
        0 => CursorStyle::ResizeUpDown,
        1 => CursorStyle::ResizeUpRightDownLeft,
        2 => CursorStyle::ResizeLeftRight,
        _ => CursorStyle::ResizeUpLeftDownRight,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(rotation: i32) -> Placed {
        let area = Bounds::new(point(px(100.), px(100.)), size(px(200.), px(60.)));
        Placed {
            index: 0,
            area,
            rotation,
            flip_h: false,
            flip_v: false,
            line: false,
            upright: false,
            clip: area,
            pane: 0,
        }
    }

    #[test]
    fn a_quarter_turn_keeps_the_middle() {
        let p = placed(0);
        // Straight right of the middle is 90 degrees.
        let from = point(px(200.), px(78.));
        let to = point(px(400.), px(130.));
        let grip = Grip::Handle(Handle::Rotate);
        let q = p.moved(grip, from, to - from, &p, false, false);
        assert_eq!(q.rotation, 5_400_000);
        assert_eq!(q.area, p.area);
        let b = q.bounds();
        assert_eq!(b.center(), p.area.center());
        assert_eq!(b.size, size(px(60.), px(200.)));
        assert_eq!(q.anchored(), b);
    }

    #[test]
    fn several_turn_by_the_same_angle() {
        let (lead, other) = (placed(0), placed(600_000));
        let from = point(px(200.), px(78.));
        let to = point(px(400.), px(130.));
        let grip = Grip::Handle(Handle::Rotate);
        let q = other.moved(grip, from, to - from, &lead, false, false);
        assert_eq!(q.rotation, 6_000_000);
    }

    #[test]
    fn a_chart_is_not_mirrored() {
        let chart = Placed {
            upright: true,
            ..placed(0)
        };
        let by = point(px(400.), px(0.));
        let q = chart.moved(
            Grip::Handle(Handle::W),
            Point::default(),
            by,
            &chart,
            false,
            false,
        );
        assert!(!q.flip_h);
        assert_eq!(q.area.right(), chart.area.right());
        let shape = placed(0);
        let q = shape.moved(
            Grip::Handle(Handle::W),
            Point::default(),
            by,
            &shape,
            false,
            false,
        );
        assert!(q.flip_h);
        assert!(chart.handles().iter().all(|h| h.0 != Handle::Rotate));
    }

    #[test]
    fn arrows_turn_with_the_object() {
        assert_eq!(cursor(Handle::N, &placed(0)), CursorStyle::ResizeUpDown);
        assert_eq!(
            cursor(Handle::N, &placed(5_400_000)),
            CursorStyle::ResizeLeftRight
        );
        assert_eq!(
            cursor(Handle::NE, &placed(2_700_000)),
            CursorStyle::ResizeLeftRight
        );
    }
}
