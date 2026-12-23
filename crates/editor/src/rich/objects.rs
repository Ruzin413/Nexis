//! Pictures, charts, shapes and text boxes: how large they are and, for
//! those that are not in the line, where they are on the page.
//!
//! An object that floats is anchored to a place in a paragraph, where it
//! takes no room. [`Floats`] knows where every one that was laid out is.
//! Each item remembers the objects its text goes around, so one that comes,
//! goes or moves lays out again only the text that is beside it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use ed_model::doc::{
    BlockId, BoxId, Container, FromX, FromY, Inline, OBJECT, Place, Placement, Pos, Shape, Wrap,
    WrapSide,
};
use ed_render::shape::turned_bounds;
use ed_render::{Affine, PathCmd, Point, Rect};
use ed_text::{ObjectBox, Shaper};

use super::core::{Core, Geom};
use super::notes::NoteLines;
use super::objects_form::{shape_outlines, text_area};
use super::objects_wrap::{Sides, Zone, outline};
use super::pages::{Anchor, Flow, Sheet};
use super::para::{Pages, ParaLayout};
use super::runs::emu;

/// Rounds in which text and the objects beside it are placed again until
/// neither moves.
const ROUNDS: usize = 8;
/// How far above its text an object is looked for where there are no pages.
const LEAST_REACH: f64 = 2_000.0;
/// Straight pieces a curve of an outline is cut into.
const FLAT: usize = 8;
/// The size of the square an outline in a file is given in.
const OUTLINE_UNITS: f32 = 21_600.0;

/// An object where it is on the page.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Float {
    pub at: Pos,
    pub page: usize,
    /// Unturned: x from the page's left, top absolute, width and height.
    pub x: f32,
    pub y: f64,
    pub w: f32,
    pub h: f32,
    pub wrap: Wrap,
    pub order: u32,
    /// The room it takes from text, with x from the page's left.
    zone: Option<Zone>,
    /// It moves with its paragraph.
    follows: bool,
}

/// The objects anchored in one item.
#[derive(Debug, Default)]
struct Home {
    /// The item's top they were placed for.
    top: f64,
    floats: Vec<Float>,
}

/// Where the objects of a flow are.
#[derive(Default)]
pub(crate) struct Floats {
    /// Items with an object that floats.
    anchors: HashSet<BlockId>,
    homes: HashMap<BlockId, Home>,
    pages: BTreeMap<usize, Vec<BlockId>>,
    /// Paragraphs that go to the page after this one with their object: it
    /// would push them there.
    bumped: HashMap<BlockId, usize>,
    /// Items whose objects reach up into text that pushes the item, and the
    /// object with it, further down each time it makes room. That text does
    /// not go around them.
    restless: HashSet<BlockId>,
    /// Where the objects of items that reach up into the text above are: as
    /// Word does it, they are placed as if that text did not make room, and
    /// stay there when it does and pushes their paragraph down.
    held: HashMap<BlockId, Vec<Float>>,
    /// An object that takes no room, while a place for it is looked for.
    pub aside: Option<Pos>,
    /// Text before the item placed last has to go around other objects.
    changed: bool,
    pulling: bool,
    /// The page a header or footer is on, for the places on it.
    pub paper: Option<(usize, Sheet)>,
}

impl Float {
    /// The large first letter that paragraph `id` is; `y` is from the top of
    /// its item. No object is at its place in the text.
    pub fn cap(
        id: BlockId,
        page: usize,
        (x, y, w, h): (f32, f64, f32, f32),
        zone: Option<Zone>,
    ) -> Self {
        Float {
            at: Pos::new(id, usize::MAX),
            page,
            x,
            y,
            w,
            h,
            wrap: Wrap::Square,
            order: 0,
            zone,
            follows: true,
        }
    }
}

impl Floats {
    /// Whether an object or a cap is anchored in item `id`.
    pub fn has_anchor(&self, id: BlockId) -> bool {
        self.anchors.contains(&id)
    }

    /// The cap that item `id` is, where it was laid out.
    pub fn cap(&self, id: BlockId) -> Option<&Float> {
        let first = self.homes.get(&id)?.floats.first()?;
        (first.at.offset == usize::MAX).then_some(first)
    }

    pub fn is_empty(&self) -> bool {
        self.anchors.is_empty() && self.homes.is_empty()
    }

    fn remove(&mut self, id: BlockId) -> Vec<Float> {
        let Some(home) = self.homes.remove(&id) else {
            return Vec::new();
        };
        for f in &home.floats {
            if let Some(on) = self.pages.get_mut(&f.page) {
                on.retain(|b| *b != id);
            }
        }
        home.floats
    }

    pub fn set(&mut self, id: BlockId, top: f64, floats: Vec<Float>) {
        let old = self.remove(id);
        let rooms =
            |v: &[Float]| -> Vec<Zone> { v.iter().filter_map(|f| f.zone.clone()).collect() };
        let (old, new) = (rooms(&old), rooms(&floats));
        let above = |z: &Zone| z.top < top - 0.01;
        self.changed |= !same_zones(&old, &new) && old.iter().chain(&new).any(above);
        if floats.is_empty() {
            return;
        }
        for f in &floats {
            let on = self.pages.entry(f.page).or_default();
            if !on.contains(&id) {
                on.push(id);
            }
        }
        self.homes.insert(id, Home { top, floats });
    }

    /// The item is not there any more.
    pub fn forget(&mut self, id: BlockId) {
        if !self.is_empty() {
            self.anchors.remove(&id);
            self.remove(id);
        }
    }

    /// The document is another one now, though maybe only a little.
    pub fn after_op(&mut self) {
        self.bumped.clear();
        self.restless.clear();
        self.held.clear();
    }
}

/// Sums of heights are not exact.
fn same_zones(a: &[Zone], b: &[Zone]) -> bool {
    let near = |a: &Zone, b: &Zone| {
        (a.top - b.top).abs() < 0.01
            && (a.bottom - b.bottom).abs() < 0.01
            && (a.left - b.left).abs() < 0.01
            && (a.right - b.right).abs() < 0.01
            && a.sides == b.sides
            && a.outline.as_ref().map(|o| o.len()) == b.outline.as_ref().map(|o| o.len())
    };
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| near(a, b))
}

/// An object shown other than the document has it, while it is dragged.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Trial {
    pub at: Pos,
    pub object: Inline,
    /// The page it is on, wherever its anchor is.
    pub page: Option<usize>,
    /// Where an object in the line is shown: x from the page's left, top
    /// absolute, width and height. The text does not follow it yet.
    pub frame: Option<(f32, f64, f32, f32)>,
}

/// What of the objects belongs to the whole document.
#[derive(Default)]
pub(crate) struct Objects {
    pub trial: Option<Trial>,
    pub grab: Option<super::objects_edit::Grab>,
    pub others: Option<super::objects_many::Others>,
    /// Where in the text the object being dragged would go.
    pub drop: Option<Pos>,
    /// The text of boxes laid out, with the colour of its plain text; not
    /// the one being edited.
    pub boxes: HashMap<BoxId, (Option<u32>, Flow)>,
    /// The colour of plain text in the box being laid out.
    pub ink: Option<u32>,
    /// Where the shapes with text were seen last.
    pub shapes: BTreeMap<BoxId, Pos>,
    pub charts: ed_chart::Cache,
    /// The chart that a row of changes made, which it may write over.
    pub own_chart: Option<(u64, String)>,
    /// The objects in view, the lowest first.
    pub seen: Vec<super::objects_paint::Seen>,
    /// The boxes with text in them, turned as their text is.
    pub seen_boxes: Vec<(BoxId, super::objects_paint::Seen)>,
}

/// Width and height of a picture or shape in pixels, turned clockwise by
/// degrees, and mirrored.
pub(crate) fn extent(object: &Inline) -> Option<(f32, f32, f32, [bool; 2])> {
    let (w, h, turn, flip) = match object {
        Inline::Image(i) => (i.width, i.height, i.rotation, i.flip),
        Inline::Shape(s) => (s.width, s.height, s.rotation, s.flip),
        Inline::Control(_) | Inline::Watermark(_) | Inline::Opaque(_) => return None,
    };
    // Up to 5 metres: sizes come from files.
    let size = |e: i64| emu(e).clamp(0.0, 20_000.0);
    Some((size(w), size(h), turn as f32 / 60_000.0, flip))
}

/// The room an object in the line takes, scaled down to `max_width`.
pub(crate) fn object_box(object: &Inline, max_width: f32) -> ObjectBox {
    let (w, h, turn, _) = extent(object).unwrap_or_default();
    let b = turned_bounds(Rect::new(0.0, 0.0, w, h), turn);
    let s = match b.w > max_width && max_width > 0.0 {
        true => max_width / b.w,
        false => 1.0,
    };
    ObjectBox {
        width: (b.w * s).max(1.0),
        ascent: (b.h * s).max(1.0),
        descent: 0.0,
    }
}

/// The unturned frame of an object in the line that has `room`.
pub(crate) fn frame_in(object: &Inline, room: Rect) -> Rect {
    let (w, h, turn, _) = extent(object).unwrap_or_default();
    let b = turned_bounds(Rect::new(0.0, 0.0, w, h), turn);
    let s = if b.w > 0.0 { room.w / b.w } else { 1.0 };
    let (w, h) = (w * s, h * s);
    let (cx, cy) = (room.x + room.w / 2.0, room.y + room.h / 2.0);
    Rect::new(cx - w / 2.0, cy - h / 2.0, w, h)
}

/// An outline as straight pieces.
pub(crate) fn flatten(path: &[PathCmd]) -> Vec<Point> {
    let mix = |a: Point, b: Point, t: f32| Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
    let mut out: Vec<Point> = Vec::new();
    let steps = || (1..=FLAT).map(|i| i as f32 / FLAT as f32);
    for c in path {
        let from = out.last().copied().unwrap_or_default();
        match *c {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => out.push(p),
            PathCmd::QuadTo(a, p) => {
                out.extend(steps().map(|t| mix(mix(from, a, t), mix(a, p, t), t)));
            }
            PathCmd::CubicTo(a, b, p) => out.extend(steps().map(|t| {
                let (q, r, s) = (mix(from, a, t), mix(a, b, t), mix(b, p, t));
                mix(mix(q, r, t), mix(r, s, t), t)
            })),
            PathCmd::Close => {}
        }
    }
    out
}

/// The outline text follows as a file has it, in the unit square.
fn file_outline(origin: &str) -> Vec<Point> {
    let Some(from) = origin.find("wrapPolygon") else {
        return Vec::new();
    };
    let rest = &origin[from..];
    let rest = &rest[..rest.find("</wp:wrapPolygon").unwrap_or(0)];
    let number = |tag: &str, name: &str| -> Option<f32> {
        let at = tag.find(&format!(" {name}=\""))? + name.len() + 3;
        let value = &tag[at..];
        value[..value.find('"')?]
            .parse::<i32>()
            .ok()
            .map(|v| v as f32 / OUTLINE_UNITS)
            .filter(|v| v.abs() <= 20.0)
    };
    rest.split('<')
        .filter(|t| t.starts_with("wp:start") || t.starts_with("wp:lineTo"))
        .filter_map(|t| Some(Point::new(number(t, "x")?, number(t, "y")?)))
        .take(4_000)
        .collect()
}

/// The outline text follows, from the page's left and the object's top.
fn wrap_outline(object: &Inline, frame: Rect) -> Option<Vec<Point>> {
    let (_, _, degrees, flip) = extent(object)?;
    let origin = match object {
        Inline::Image(i) => i.origin.as_deref(),
        Inline::Shape(s) => s.origin.as_deref(),
        _ => None,
    };
    let mut points: Vec<Point> = file_outline(origin.unwrap_or_default());
    for p in &mut points {
        *p = Point::new(frame.x + p.x * frame.w, frame.y + p.y * frame.h);
    }
    if points.len() < 3 {
        let Inline::Shape(s) = object else {
            return None;
        };
        if s.group.is_some() {
            return None;
        }
        let parts = shape_outlines(s, frame);
        points = parts.iter().flat_map(|p| flatten(&p.cmds)).collect();
    }
    let center = Point::new(frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
    let turn = Affine::rotation(center, degrees, flip[0], flip[1]);
    points.iter_mut().for_each(|p| *p = turn.apply(*p));
    (points.len() >= 3).then_some(points)
}

/// What places are measured from: a start and a length.
type Span = (f64, f64);

/// Where the anchor of an object is.
struct Spot {
    page: usize,
    sheet: Sheet,
    /// Column, and the anchor's x, from the page's left.
    column: Span,
    character: f64,
    /// Absolute tops of the paragraph on this page and of the line.
    para: f64,
    line: f64,
}

fn along(place: Place, (start, length): Span, size: f64, even: bool) -> f64 {
    let end = length - size;
    let way = match place {
        Place::At(e) => f64::from(emu(e)),
        Place::Start => 0.0,
        Place::Center => end / 2.0,
        Place::End => end,
        Place::Inside => [0.0, end][usize::from(even)],
        Place::Outside => [end, 0.0][usize::from(even)],
    };
    // Word counts in twentieths of a point and cuts the rest off; a word
    // more or less may fit beside the object.
    start + (way * 15.0 + 1e-3).floor() / 15.0
}

impl Spot {
    fn across(&self, from: FromX) -> Span {
        let s = &self.sheet;
        let (x, w, left) = (f64::from(s.x), f64::from(s.width), f64::from(s.left));
        let right = left + f64::from(s.column);
        let even = s.pages.number(self.page).is_multiple_of(2);
        let (before, after) = ((x, left - x), (right, x + w - right));
        match from {
            FromX::Page => (x, w),
            FromX::Margin => (left, right - left),
            FromX::Column => self.column,
            FromX::Character => (self.character, 0.0),
            FromX::LeftMargin => before,
            FromX::RightMargin => after,
            FromX::InsideMargin => [before, after][usize::from(even)],
            FromX::OutsideMargin => [after, before][usize::from(even)],
        }
    }

    fn down(&self, from: FromY) -> Span {
        let pages = &self.sheet.pages;
        let top = pages.page_top(self.page);
        let (text, bottom) = (pages.text_top(self.page), pages.page_bottom(self.page));
        match from {
            FromY::Page => (top, pages.height),
            FromY::Margin => (text, bottom - text),
            FromY::Paragraph => (self.para, 0.0),
            FromY::Line => (self.line, 0.0),
            FromY::TopMargin | FromY::InsideMargin => (top, text - top),
            FromY::BottomMargin | FromY::OutsideMargin => (bottom, top + pages.height - bottom),
        }
    }

    /// Puts an object in its place. Also says whether it had to go above
    /// the paragraph it belongs to for want of room below.
    fn place(&self, at: Pos, object: &Inline, p: &Placement, (w, h): (f32, f32)) -> (Float, bool) {
        let even = self.sheet.pages.number(self.page).is_multiple_of(2);
        let (wide, tall) = (f64::from(w), f64::from(h));
        let mut x = along(p.x, self.across(p.from_x), wide, even);
        let turn = extent(object).map_or(0.0, |e| e.2);
        let follows = matches!(p.from_y, FromY::Paragraph | FromY::Line);
        let paged = self.sheet.pages.height.is_finite();
        // Without pages a place on the page is none.
        let mut y = match follows || paged {
            true => along(p.y, self.down(p.from_y), tall, even),
            false => self.para,
        };
        let mut lifted = false;
        let wraps = !matches!(p.wrap, Wrap::Front | Wrap::Behind);
        if wraps {
            // Objects that text goes around stay on the paper, and those
            // that move with the text between the margins.
            let b = turned_bounds(Rect::new(0.0, 0.0, w, h), turn);
            let (dx, dy) = (f64::from(b.x), f64::from(b.y));
            let (bw, bh) = (f64::from(b.w), f64::from(b.h));
            let s = &self.sheet;
            let (left, width) = (f64::from(s.x), f64::from(s.width));
            x = (x + dx).min(left + width - bw).max(left) - dx;
            let (top, height) = self.down(if follows { FromY::Margin } else { FromY::Page });
            let wanted = y;
            if paged {
                y = (y + dy).min(top + height - bh).max(top) - dy;
            }
            lifted = follows && y < wanted - 0.01 && y + dy < self.para - 0.01;
        }
        let frame = Rect::new(x as f32, 0.0, w, h);
        let zone = wraps.then(|| {
            let b = turned_bounds(frame, turn);
            let [left, above, right, below] = p.distance.map(|d| emu(d).clamp(0.0, 2_000.0));
            let shape = match p.wrap {
                Wrap::Tight | Wrap::Through => wrap_outline(object, frame),
                _ => None,
            };
            Zone {
                left: b.x - left,
                right: b.x + b.w + right,
                top: y + f64::from(b.y - above),
                bottom: y + f64::from(b.y + b.h + below),
                sides: match (p.wrap, p.side) {
                    (Wrap::TopAndBottom, _) => Sides::None,
                    (_, WrapSide::Both) => Sides::Both,
                    (_, WrapSide::Left) => Sides::Left,
                    (_, WrapSide::Right) => Sides::Right,
                    (_, WrapSide::Largest) => Sides::Largest,
                },
                outline: shape.map(|points| outline(points, y)),
                distance: [left, above, right, below],
            }
        });
        let float = Float {
            at,
            page: self.page,
            x: x as f32,
            y,
            w,
            h,
            wrap: p.wrap,
            order: p.order,
            zone,
            follows,
        };
        (float, lifted)
    }
}

impl Zone {
    /// Moved to the right and down.
    fn moved(&self, dx: f32, dy: f64) -> Zone {
        let shift = |o: &Arc<[(f32, f64)]>| o.iter().map(|p| (p.0 + dx, p.1 + dy)).collect();
        Zone {
            left: self.left + dx,
            right: self.right + dx,
            top: self.top + dy,
            bottom: self.bottom + dy,
            outline: self.outline.as_ref().map(shift),
            ..self.clone()
        }
    }
}

impl<S: Shaper> Core<S> {
    /// The object at a place as it is shown.
    pub(crate) fn object(&self, at: Pos) -> Option<&Inline> {
        match &self.objects.trial {
            Some(t) if t.at == at => Some(&t.object),
            _ => self.doc.object_at(at),
        }
    }

    /// The places of the objects of a paragraph that float.
    fn floating_in(&self, id: BlockId) -> Vec<Pos> {
        let Some(p) = self
            .doc
            .paragraph(id)
            .filter(|p| !p.text.objects.is_empty())
        else {
            return Vec::new();
        };
        let all = p.text.objects_at().map(|(at, _)| Pos::new(id, at));
        all.filter(|at| self.object(*at).and_then(Inline::placement).is_some())
            .collect()
    }

    /// Notes whether item `id` has objects that float, as it is measured.
    pub(crate) fn note_floats(&mut self, id: BlockId) {
        let floats = |b: &BlockId| {
            let p = self.doc.paragraph(*b);
            p.is_some_and(|p| {
                p.format.drop_cap.is_some()
                    || p.text.objects.iter().any(|o| o.placement().is_some())
            })
        };
        if self.item_paras(id).iter().any(floats) {
            self.floats.anchors.insert(id);
        } else if !self.floats.anchors.is_empty() {
            self.floats.anchors.remove(&id);
        }
    }

    /// Whether item `i` has to do with objects at all.
    pub(crate) fn beside_objects(&self, i: usize) -> bool {
        !self.floats.is_empty() || !self.items[i].around.is_empty()
    }

    /// Whether the objects beside item `i`, whose top is `y`, are where they
    /// were when it was placed.
    pub(crate) fn same_objects(&self, i: usize, y: f64) -> bool {
        !self.beside_objects(i) || same_zones(&self.items[i].around, &self.zones_for(i, y))
    }

    /// The room that objects of other items take beside and below absolute
    /// `y` on the pages item `i` may be on.
    fn zones_for(&self, i: usize, y: f64) -> Vec<Zone> {
        let mut out = Vec::new();
        if self.floats.homes.is_empty() {
            return out;
        }
        let id = self.items[i].id;
        let pages = self.sheet(i).pages;
        let on = match self.floats.paper {
            Some((page, _)) => page..=page,
            None => pages.page_of(y)..=pages.page_of(y + self.heights.get(i)) + 1,
        };
        let on = self.floats.pages.range(on);
        for anchor in on.flat_map(|(_, ids)| ids).filter(|b| **b != id) {
            let (Some(home), Some(j)) = (self.floats.homes.get(anchor), self.item_of(*anchor))
            else {
                continue;
            };
            let top = self.item_top(j);
            for f in &home.floats {
                let Some(zone) = &f.zone else {
                    continue;
                };
                let by = if f.follows { top - home.top } else { 0.0 };
                // One of a later item that moves with it is below this one,
                // unless it reaches up.
                let below = zone.top >= home.top - 0.01;
                if j > i && f.follows && (below || self.floats.restless.contains(anchor)) {
                    continue;
                }
                if zone.bottom + by > y && !out.contains(zone) {
                    out.push(if by == 0.0 {
                        zone.clone()
                    } else {
                        zone.moved(0.0, by)
                    });
                }
            }
        }
        out.sort_by(|a, b| a.top.total_cmp(&b.top).then(a.left.total_cmp(&b.left)));
        out
    }

    /// Lays the lines of paragraph item `i` around the objects beside it and
    /// its own, whose places it finds. Returns the height.
    pub(crate) fn flow_beside(
        &mut self,
        i: usize,
        y: f64,
        pages: &Pages,
        feet: Vec<(usize, NoteLines)>,
    ) -> Option<f32> {
        if let Some(height) = self.flow_cap(i, y, pages, &feet) {
            return Some(height);
        }
        let id = self.items[i].id;
        let sheet = Sheet {
            pages: *pages,
            ..self.sheet(i)
        };
        let others = self.zones_for(i, y);
        self.items[i].around.clone_from(&others);
        let mut zones: Vec<Zone> = others.iter().map(|z| z.moved(-sheet.left, 0.0)).collect();
        // A column narrower than the widest one.
        zones.extend(self.lane_zones(i, y));
        let shared = zones.len();
        let text = self.para_text(id).to_string();
        let mut l = self.layouts.remove(&id)?;
        l.feet = feet;
        let mut height = l.flow_around(&text, y, pages, None, &zones);
        let tried = self
            .objects
            .trial
            .as_ref()
            .is_some_and(|t| t.at.block == id);
        let own = match tried || self.floats.anchors.contains(&id) {
            true => self.floating_in(id),
            false => Vec::new(),
        };
        let mut found = Vec::new();
        if tried {
            self.floats.held.remove(&id);
        }
        if !own.is_empty() && self.paper_of(y, &sheet).is_some() {
            let mut from = None;
            loop {
                let first = first_page(&l, y, pages);
                let at_top = l
                    .lines
                    .first()
                    .is_some_and(|l| y + f64::from(l.top) <= pages.text_top(first) + 0.01);
                let (floats, lifted) = match self.floats.held.get(&id) {
                    Some(held) => (held.clone(), held.iter().any(|f| f.page > first)),
                    None => self.place_floats(&own, &l, &text, y, from, &sheet),
                };
                let next = |zones: &mut Vec<Zone>| {
                    zones.truncate(shared);
                    Some(pages.text_top(first + 1))
                };
                let may_go = from.is_none() && !at_top && pages.height.is_finite();
                if may_go && (lifted || self.floats.bumped.get(&id) == Some(&first)) {
                    from = next(&mut zones);
                    l.flow_around(&text, y, pages, from, &zones);
                    continue;
                }
                let own = floats.iter().filter_map(|f| f.zone.as_ref());
                zones.extend(own.map(|z| z.moved(-sheet.left, 0.0)));
                height = l.flow_around(&text, y, pages, from, &zones);
                if may_go && first_page(&l, y, pages) > first && self.trial_page(&floats).is_none()
                {
                    from = next(&mut zones);
                    l.flow_around(&text, y, pages, from, &zones);
                    continue;
                }
                found = floats;
                break;
            }
        }
        self.items[i].foot = l.foot;
        self.layouts.insert(id, l);
        self.floats.set(id, y, found);
        Some(height)
    }

    /// The page the object being dragged is kept on, if it is among these.
    fn trial_page(&self, floats: &[Float]) -> Option<usize> {
        let t = self.objects.trial.as_ref()?;
        floats.iter().find(|f| f.at == t.at)?;
        t.page
    }

    /// The paper around absolute `y` in this flow.
    fn paper_of(&self, y: f64, sheet: &Sheet) -> Option<(usize, Sheet)> {
        match self.story {
            Container::Body => Some((sheet.pages.page_of(y), *sheet)),
            _ => self.floats.paper,
        }
    }

    /// Places the objects at `own` of a paragraph whose lines are laid out
    /// from `y` on, and says whether one has to go above it.
    fn place_floats(
        &mut self,
        own: &[Pos],
        l: &ParaLayout,
        text: &str,
        y: f64,
        from: Option<f64>,
        sheet: &Sheet,
    ) -> (Vec<Float>, bool) {
        let mut out = Vec::new();
        let mut above = false;
        for at in own {
            let k = l.line_index(at.offset, false);
            let line = y + f64::from(l.lines[k].top);
            let Some((page, sheet)) = self.paper_of(line, sheet) else {
                continue;
            };
            let kept = self.objects.trial.as_ref().filter(|t| t.at == *at);
            let page = kept.and_then(|t| t.page).unwrap_or(page);
            let spot = Spot {
                page,
                column: (f64::from(sheet.left), f64::from(sheet.column)),
                character: f64::from(sheet.left + l.line_x(text, k, at.offset)),
                para: from.unwrap_or(y).max(match self.story {
                    Container::Body => sheet.pages.text_top(page),
                    _ => f64::NEG_INFINITY,
                }),
                line,
                sheet: self.sheet_beside(page, sheet),
            };
            let Some(object) = self.object(*at).cloned() else {
                continue;
            };
            let Some(p) = object.placement() else {
                continue;
            };
            let size = self.object_size(&object);
            let (mut float, lifted) = spot.place(*at, &object, &p, size);
            // As in Word, text does not go around what is hidden.
            if self.floats.aside == Some(*at) || object.is_hidden() {
                float.zone = None;
            } else {
                above |= lifted;
            }
            out.push(float);
        }
        (out, above)
    }

    /// The size of an object; a box that grows is as high as its text.
    pub(crate) fn object_size(&mut self, object: &Inline) -> (f32, f32) {
        let (w, h, ..) = extent(object).unwrap_or_default();
        match object {
            Inline::Shape(s) if s.grow => match s.text {
                Some(id) => {
                    let area = box_area(s, Rect::new(0.0, 0.0, w, h), s.flip);
                    let tall = self.box_height(id, s, area.w);
                    (w, (h - area.h + tall).max(1.0))
                }
                None => (w, h),
            },
            _ => (w, h),
        }
    }

    /// Finds the places of the objects anchored in cells of table item `i`,
    /// from the cell they are in. Text does not go around them yet.
    fn place_in_cells(&mut self, i: usize, y: f64, pages: &Pages) {
        let id = self.items[i].id;
        let sheet = Sheet {
            pages: *pages,
            ..self.sheet(i)
        };
        let mut out = Vec::new();
        if self.floats.anchors.contains(&id) {
            for b in self.table_paras(id) {
                let own = self.floating_in(b);
                let Some(Geom::Table(g)) = &self.items[i].geom else {
                    break;
                };
                if own.is_empty() {
                    continue;
                }
                let (x, top) = g.place(b);
                let top = y + f64::from(top);
                let Some(l) = self.layouts.remove(&b) else {
                    continue;
                };
                let text = self.para_text(b).to_string();
                let cell = Sheet {
                    left: sheet.left + x,
                    column: l.wrap_width,
                    ..sheet
                };
                let (mut floats, _) = self.place_floats(&own, &l, &text, top, None, &cell);
                floats.iter_mut().for_each(|f| f.zone = None);
                out.extend(floats);
                self.layouts.insert(b, l);
            }
        }
        self.floats.set(id, y, out);
    }

    /// Places table item `i` below the objects that are in its way.
    pub(crate) fn flow_table_beside(&mut self, i: usize, y: f64, pages: Pages) -> f32 {
        let zones = self.zones_for(i, y);
        self.items[i].around.clone_from(&zones);
        let sheet = self.sheet(i);
        let rows = match &self.items[i].geom {
            Some(Geom::Table(g)) => g.rows.iter().map(|r| f64::from(r.height)).sum(),
            _ => 0.0,
        };
        let mut top = y;
        for _ in 0..=zones.len() {
            let in_way = zones.iter().filter(|z| {
                z.top < top + rows
                    && z.bottom > top
                    && z.left < sheet.left + sheet.column
                    && z.right > sheet.left
            });
            let below = in_way.map(|z| z.bottom).fold(top, f64::max);
            if below <= top {
                break;
            }
            top = below;
        }
        let height = self.flow_table(i, top, pages);
        let by = (top - y) as f32;
        if by > 0.0
            && let Some(Geom::Table(g)) = &mut self.items[i].geom
        {
            g.rows.iter_mut().for_each(|r| r.top += by);
        }
        self.items[i].flowed_at = Some((y, pages));
        self.place_in_cells(i, y, &pages);
        height + by
    }

    /// Lays out again the text before item `i` on its page after an object
    /// of the item came, went or moved there, until both have their place.
    pub(crate) fn settle_objects(&mut self, i: usize) {
        if self.floats.pulling || !std::mem::take(&mut self.floats.changed) {
            return;
        }
        self.floats.pulling = true;
        let id = self.items[i].id;
        let page_now = |c: &Self| {
            let (y, pages) = (c.item_top(i), c.sheet(i).pages);
            let layout = c.layouts.get(&id);
            layout.map_or(pages.page_of(y), |l| first_page(l, y, &pages))
        };
        let page = page_now(self);
        let home = self.floats.homes.get(&id);
        let on = home.into_iter().flat_map(|h| &h.floats).map(|f| f.page);
        let start = on.fold(page, usize::min);
        loop {
            self.floats.held.remove(&id);
            let reaches = self.floats.homes.get(&id).is_some_and(|h| {
                let up = |f: &Float| f.zone.as_ref().is_some_and(|z| z.top < h.top - 0.01);
                h.floats.iter().any(|f| f.follows && up(f))
            });
            if reaches {
                self.floats.restless.insert(id);
                self.items[i].placed = None;
                self.settle_floating_page(start, i);
                self.floats.restless.remove(&id);
                if let Some(home) = self.floats.homes.get(&id) {
                    self.floats.held.insert(id, home.floats.clone());
                }
                self.items[i].placed = None;
            }
            if !self.settle_floating_page(start, i) {
                self.floats.held.remove(&id);
                self.floats.restless.insert(id);
                self.items[i].placed = None;
                self.settle_floating_page(start, i);
            }
            if page_now(self) <= page || self.floats.bumped.contains_key(&id) {
                break;
            }
            // It pushed itself off the page: both go to the next one.
            self.floats.bumped.insert(id, page);
            self.items[i].placed = None;
            self.ensure_item(i);
        }
        self.floats.pulling = false;
    }

    /// Lays out the items from the top of page `start` to item `i` until
    /// nothing moves any more; `false` if that does not come.
    fn settle_floating_page(&mut self, start: usize, i: usize) -> bool {
        for _ in 0..ROUNDS {
            self.floats.changed = false;
            let first = match self.story {
                Container::Body if !self.sheet(i).pages.height.is_finite() => {
                    (self.heights.prefix(i) - LEAST_REACH).max(0.0)
                }
                Container::Body => (self.strip_top(start) - self.base()).max(0.0),
                _ => 0.0,
            };
            for k in self.heights.find(first)..=i {
                self.ensure_item(k);
            }
            if !std::mem::take(&mut self.floats.changed) {
                return true;
            }
        }
        false
    }

    /// Lays out the pages in view from their top to their bottom: objects
    /// anchored anywhere on them may be beside the text in view.
    pub(crate) fn settle_floats(&mut self) {
        if self.floats.is_empty() && self.objects.trial.is_none() {
            return;
        }
        let anchor = self.objects.trial.as_ref().map(|t| t.at.block);
        if let Some(i) = anchor.and_then(|b| self.item_of(b)) {
            self.ensure_item(i);
        }
        if self.columned {
            return;
        }
        for _ in 0..2 {
            let view = self.view_top();
            let height = f64::from(self.view_height);
            let last = self.page_of(view + height);
            let (first, end) = match self.page_sheet(last).pages.height {
                h if h.is_finite() => {
                    let first = self.page_top(self.page_of(view));
                    (first, self.page_top(last) + h)
                }
                // Without pages: what may reach into the view.
                _ => (view - height.max(LEAST_REACH), view + height),
            };
            let mut i = self
                .heights
                .find((first - self.base()).max(0.0))
                .saturating_sub(1);
            while i < self.items.len() && self.item_top(i) < end {
                self.ensure_item(i);
                i += 1;
            }
        }
    }

    /// The objects on `page` that float, the lowest first.
    pub(crate) fn floats_on(&self, page: usize) -> Vec<Float> {
        let ids = self.floats.pages.get(&page).into_iter().flatten();
        let mut out: Vec<Float> = ids
            .filter_map(|id| {
                let home = self.floats.homes.get(id)?;
                let by = self.item_top(self.item_of(*id)?) - home.top;
                Some((home, by))
            })
            .flat_map(|(home, by)| {
                let here = home.floats.iter().filter(|f| f.page == page);
                let here = here.filter(|f| f.at.offset != usize::MAX);
                here.map(move |f| Float {
                    y: if f.follows { f.y + by } else { f.y },
                    ..f.clone()
                })
            })
            .collect();
        out.sort_by_key(|f| f.order);
        out
    }

    /// Where the object at `at` is, if it floats and was laid out.
    pub(crate) fn float_at(&self, at: Pos) -> Option<&Float> {
        let item = self.items.get(self.item_of(at.block)?)?.id;
        let home = self.floats.homes.get(&item)?;
        home.floats.iter().find(|f| f.at == at)
    }

    // ---- Text in shapes ----

    /// Runs `f` with the text of a box in the fields, laid out `width` wide
    /// from absolute `top` on.
    pub(crate) fn in_box<R>(
        &mut self,
        id: BoxId,
        (x, top, width): (f32, f64, f32),
        shape: &Shape,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let ink = self.box_ink(shape);
        let known = self.objects.boxes.remove(&id).filter(|b| b.0 == ink);
        let new = || Flow::new(Container::Box(id), x, width);
        let mut flow = known.map_or_else(new, |b| b.1);
        let sheet = &mut flow.parts[0].sheet;
        if sheet.column != width {
            flow.items.iter_mut().for_each(|i| i.placed = None);
        }
        (sheet.left, sheet.column) = (x, width);
        flow.anchor = Anchor::Top(top);
        self.swap_flow(&mut flow);
        let outer = std::mem::replace(&mut self.objects.ink, ink);
        if self.items.is_empty() {
            self.shown = Some((1, 1));
            self.lay_out_story();
        } else {
            (0..self.items.len()).for_each(|i| self.ensure_item(i));
        }
        let r = f(self);
        self.objects.ink = outer;
        self.swap_flow(&mut flow);
        self.objects.boxes.insert(id, (ink, flow));
        r
    }

    /// The colour of text without one of its own: white on dark shapes.
    pub(crate) fn box_ink(&self, s: &Shape) -> Option<u32> {
        use ed_model::doc::ShapeFill;
        if let Some(c) = &s.text_color {
            return Some(self.doc.color_rgb(c));
        }
        let ShapeFill::Solid(c) = &s.fill else {
            return None;
        };
        let c = self.doc.color_rgb(c);
        let [r, g, b] = [c >> 16, c >> 8, c].map(|v| (v & 255) as f32);
        (r * 0.3 + g * 0.59 + b * 0.11 < 64.0).then_some(0xFF_FFFF)
    }

    /// The height of the text of a box in a column.
    fn box_height(&mut self, id: BoxId, shape: &Shape, width: f32) -> f32 {
        if self.story == Container::Box(id) {
            return self.heights.total() as f32;
        }
        self.in_box(id, (0.0, 0.0, width), shape, |c| c.heights.total() as f32)
    }

    /// The text of box `id` changed: what is around it may have to move.
    pub(crate) fn box_changed(&mut self, id: BoxId) {
        self.objects.boxes.remove(&id);
        let Some(at) = self.box_anchor(id) else {
            return;
        };
        let touch = |c: &mut Self| {
            if let Some(i) = c.item_of(at.block) {
                c.items[i].placed = None;
            }
        };
        touch(self);
        if self.body.is_some() {
            self.in_body(touch);
        }
    }

    /// The place of the shape that has the text of box `id`.
    pub(crate) fn box_anchor(&mut self, id: BoxId) -> Option<Pos> {
        let is = |c: &Self, at: Pos| matches!(c.doc.object_at(at), Some(Inline::Shape(s)) if s.with_text(id).is_some());
        if let Some(at) = self.objects.shapes.get(&id).copied()
            && is(self, at)
        {
            return Some(at);
        }
        self.objects.shapes = self.doc.box_shapes();
        self.objects.shapes.get(&id).copied()
    }
}

/// The page the first line of a paragraph at `y` is on.
fn first_page(l: &ParaLayout, y: f64, pages: &Pages) -> usize {
    let top = l.lines.first().map_or(0.0, |l| f64::from(l.top));
    pages.page_of(y + top + 1e-3)
}

/// Where text goes in a shape: inside its outline and the room it leaves.
pub(crate) fn box_area(s: &Shape, frame: Rect, flip: [bool; 2]) -> Rect {
    let area = text_area(s, frame, flip);
    let [left, top, right, bottom] = s.insets.map(|e| emu(e).clamp(0.0, 2_000.0));
    Rect::new(
        area.x + left,
        area.y + top,
        (area.w - left - right).max(4.0),
        (area.h - top - bottom).max(0.0),
    )
}

/// The character of an object, for selecting it.
pub(crate) const MARK: usize = OBJECT.len_utf8();
