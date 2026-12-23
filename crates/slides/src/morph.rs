//! Morph: what two slides have in common moves, grows, turns and changes its
//! color on the way from one to the other; the rest fades.
//!
//! [`Morph::new`] finds the pairs and prepares them once. [`Morph::at`] then
//! says what shows at a moment: still pictures and where they are, and simple
//! outlines. Nothing is laid out there.
//!
//! The rules and times are those of PowerPoint, measured in videos of it:
//! names and ids do not count, but for names with `!!`; of several shapes of
//! the same kind with the same text the one with the same fill is taken, then
//! the nearest one.

use std::collections::HashMap;
use std::f32::consts::PI;

use ed_model::slides::{Geometry, Presentation, Shadow, Shape, ShapeId, ShapeKind, SlideId};
use ed_render::{Affine, Color, Item, PathCmd, Point, Rect, Scale};
use ed_shapes::LineEnd;
use ed_text::Shaper;

use crate::SlideEditor;
use crate::fills;
use crate::form;
use crate::scene::{BoxKind, Raw, Renderer, ShapeBox, SlideScene};
use crate::transitions::Key;

mod blend;
mod path;
mod words;

#[cfg(test)]
mod tests;

pub use blend::bounds;
use blend::{Ink, blended, color, faded, ink, inks_fit, lerp, near_items, point, rect};
use path::{matched, reframed};
use words::{Spot, Unit, outlined, same_ink, same_letters, units};

/// With more shapes or words on a slide it fades as a whole.
const MOST_SHAPES: usize = 400;
const MOST_WORDS: usize = 4000;

/// How far the way is done at every twentieth of the time.
const WAY: [f32; 21] = [
    0.0, 0.021, 0.078, 0.156, 0.246, 0.341, 0.434, 0.523, 0.605, 0.679, 0.744, 0.8, 0.849, 0.889,
    0.921, 0.948, 0.968, 0.981, 0.991, 0.998, 1.0,
];

/// The part of the way done at `k` of the time.
pub fn way(k: f32) -> f32 {
    let last = WAY.len() - 1;
    let k = if k.is_finite() { k } else { 1.0 };
    let t = k.clamp(0.0, 1.0) * last as f32;
    let i = (t as usize).min(last - 1);
    let t = t - i as f32;
    // At both ends it stands still.
    let (a, b) = (WAY[i], WAY[i + 1]);
    let before = if i == 0 { b } else { WAY[i - 1] };
    let after = if i + 2 > last { a } else { WAY[i + 2] };
    let (from, to) = ((b - before) / 2.0, (after - a) / 2.0);
    let (t2, t3) = (t * t, t * t * t);
    let v = a * (2.0 * t3 - 3.0 * t2 + 1.0)
        + from * (t3 - 2.0 * t2 + t)
        + b * (3.0 * t2 - 2.0 * t3)
        + to * (t3 - t2);
    v.clamp(0.0, 1.0)
}

/// How much is left of what has no partner on the new slide.
pub fn leaving(p: f32) -> f32 {
    (1.0 - 3.0 * p).clamp(0.0, 1.0)
}

/// How much is there of what has none on the old slide.
pub fn coming(p: f32) -> f32 {
    (3.0 * p - 2.0).clamp(0.0, 1.0)
}

/// What moves on its own: whole texts, words or letters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Object,
    Word,
    Character,
}

impl By {
    /// Of the transition with this key, if it is Morph.
    pub fn of(key: &str) -> Option<By> {
        let key = Key::new(key);
        (key.name == "morph").then(|| match key.get("option") {
            Some("byWord") => By::Word,
            Some("byChar") => By::Character,
            _ => By::Object,
        })
    }
}

/// Which shapes of a slide show, and how far from their places they are.
pub type There<'a> = dyn Fn(ShapeId) -> Option<(f32, f32)> + 'a;

/// All of them, in their places.
pub fn all_there(_: ShapeId) -> Option<(f32, f32)> {
    Some((0.0, 0.0))
}

/// Something drawn once, then only moved. Its text is outlines.
#[derive(Clone, Debug)]
pub struct Still {
    pub items: Vec<Item>,
    /// Around everything in it, slide pixels.
    pub bounds: Rect,
}

#[derive(Clone, Debug)]
pub enum What {
    /// The still picture with this number, `by` times as wide and high and
    /// then moved.
    Still {
        still: usize,
        by: (f32, f32),
        to: Point,
    },
    /// Two of them as one, `k` of the way from the first to the second. The
    /// box `from` of each fills `to`.
    Mix {
        of: [usize; 2],
        from: [Rect; 2],
        to: Rect,
        k: f32,
    },
    Items(Vec<Item>),
}

/// A part of the slide at a moment, over those before it.
#[derive(Clone, Debug)]
pub struct Seen {
    pub alpha: f32,
    pub what: What,
}

/// A shape's box and how it is turned.
#[derive(Clone, Copy, Debug)]
struct Place {
    frame: Rect,
    degrees: f32,
    flip_h: bool,
    flip_v: bool,
}

#[derive(Clone, Debug)]
struct Line {
    color: Color,
    width: f32,
    dash: Option<String>,
    ends: [LineEnd; 2],
}

impl Line {
    fn same_kind(&self, other: &Line) -> bool {
        self.dash == other.dash && self.ends == other.ends
    }
}

/// A part of a form on both slides.
struct Part {
    /// The same steps on both.
    cmds: [Vec<PathCmd>; 2],
    inks: Vec<[Ink; 2]>,
    lines: [Option<Line>; 2],
    /// Its fill on each slide as a picture, if stretching them is enough:
    /// gradients take their time to draw.
    flat: Option<[usize; 2]>,
}

/// A shadow, and its color.
type Shade = (Shadow, u32, bool);

enum Look {
    Form(Vec<Part>, [Option<Shade>; 2]),
    /// Items that are alike but for places, sizes and colors.
    Items([Vec<Item>; 2]),
}

struct Body {
    places: [Place; 2],
    /// The shadow on each slide; one of them is enough if both are alike.
    shadows: [Option<usize>; 2],
    one_shadow: bool,
    look: Look,
}

enum Act {
    Gone(usize),
    Come(usize),
    /// Looks the same on both slides, this far apart.
    Moved(usize, f32, f32),
    Body(Box<Body>),
    Mix([usize; 2], [Rect; 2]),
    Word(Word),
}

#[derive(Clone, Copy, PartialEq)]
enum Change {
    /// It only moves and grows: this one of both is enough.
    One(usize),
    /// The same letters in other colors.
    Color,
    /// Letters of another font.
    Cross,
    /// Only on this slide, but its shape goes on.
    Only(usize),
}

struct Word {
    of: [Option<usize>; 2],
    spots: [Spot; 2],
    change: Change,
}

/// Two slides and all that is needed to go from one to the other.
pub struct Morph {
    pub width: f32,
    pub height: f32,
    stills: Vec<Still>,
    ground: Vec<usize>,
    acts: Vec<Act>,
    /// The acts from back to front, as on the old slide and on the new one.
    order: [Vec<usize>; 2],
}

/// A shape of one slide.
struct Thing {
    /// Its name, if that decides: it begins with `!!`.
    name: Option<String>,
    /// Only shapes of the same kind are pairs.
    kind: String,
    text: String,
    fill: u64,
    place: Place,
    bounds: Rect,
    raw: Option<Raw>,
    items: Vec<Item>,
    units: Vec<Unit>,
}

impl Thing {
    fn middle(&self) -> Point {
        let f = self.place.frame;
        Point::new(f.x + f.w / 2.0, f.y + f.h / 2.0)
    }

    /// Without its text, on the slide.
    fn plain(&self) -> Vec<Item> {
        let Some(raw) = &self.raw else {
            return self.items.clone();
        };
        let mut all = raw.shadow.clone();
        all.extend(turned(raw.body.clone(), &self.place));
        all
    }
}

/// `items` of a shape as it is turned and mirrored.
fn turned(items: Vec<Item>, p: &Place) -> Vec<Item> {
    let upright = !p.flip_h && !p.flip_v && p.degrees.rem_euclid(360.0) == 0.0;
    if items.is_empty() || upright {
        return items;
    }
    vec![Item::Rotated {
        center: Point::new(p.frame.x + p.frame.w / 2.0, p.frame.y + p.frame.h / 2.0),
        degrees: p.degrees,
        flip_h: p.flip_h,
        flip_v: p.flip_v,
        items,
    }]
}

/// The way from one angle to another that is shorter; a half turn goes to
/// the left.
fn turn(from: f32, to: f32) -> f32 {
    let by = (to - from).rem_euclid(360.0);
    if by >= 180.0 { by - 360.0 } else { by }
}

fn kind_of(shape: &Shape, b: &ShapeBox, raw: Option<&Raw>) -> String {
    match &shape.kind {
        _ if b.kind == BoxKind::Group => "group".to_string(),
        ShapeKind::Auto(a) => {
            let mut kind = match (&a.geometry, &shape.form.custom) {
                (Geometry::Custom, Some(c)) => c.raw.to_string(),
                (g, _) => g.preset_name().to_string(),
            };
            // Lines have to look the same.
            if let Some(raw) = raw.filter(|_| b.kind == BoxKind::Line) {
                let line = raw.parts.first().and_then(|p| p.line);
                kind += &format!(" {line:?} {:?} {:?}", raw.dash, raw.ends);
            }
            kind
        }
        ShapeKind::Picture(p) => format!("picture {}", p.media),
        ShapeKind::Table(t) => format!("table {} {}", t.rows.len(), t.columns.len()),
        ShapeKind::Opaque(o) => format!("other {}", o.kind),
    }
}

/// The shapes of a slide, back to front, and what is behind them all.
fn things<S: Shaper>(
    renderer: &mut Renderer<S>,
    pres: &Presentation,
    slide: SlideId,
    there: &There,
    by: By,
) -> Option<(SlideScene, Vec<Thing>)> {
    let (scene, raws) = renderer.taken_apart(pres, slide)?;
    let mut raws: HashMap<ShapeId, Raw> = raws.into_iter().map(|r| (r.id, r)).collect();
    let shapes = &pres.slide(slide)?.shapes;
    let shapes: HashMap<ShapeId, &Shape> = shapes.iter().map(|s| (s.id, s)).collect();
    let mut all = Vec::new();
    for (id, range) in &scene.parts {
        let (Some(shape), Some(b)) = (shapes.get(id), scene.shape(*id)) else {
            continue;
        };
        let items = scene.items.get(range.clone()).unwrap_or_default();
        let Some((dx, dy)) = there(*id).filter(|_| !items.is_empty()) else {
            continue;
        };
        if all.len() >= MOST_SHAPES {
            return None;
        }
        let raw = raws.remove(id);
        let mut text = String::new();
        let mut note = |b: &ShapeBox| {
            for p in b.text.iter().chain(&b.cells).flat_map(|t| &t.paras) {
                text.push_str(&p.text);
                text.push('\n');
            }
        };
        note(b);
        if b.kind == BoxKind::Group {
            scene
                .inner
                .iter()
                .filter(|i| i.group == Some(*id))
                .for_each(note);
        }
        let mut own = Vec::new();
        let shaper = renderer.shaper();
        let fancy = raw.as_ref().map_or(&[][..], |r| &r.fancy);
        if fancy.is_empty() {
            let f = b.frame;
            let middle = Point::new(f.x + f.w / 2.0, f.y + f.h / 2.0);
            for t in b.text.iter().chain(&b.cells) {
                units(shaper, t, by, (middle, b.text_degrees()), &mut own);
            }
        } else {
            own.push(Unit::whole(&text, b, outlined(shaper, fancy)));
        }
        let mut thing = Thing {
            name: shape.name.starts_with("!!").then(|| shape.name.clone()),
            kind: kind_of(shape, b, raw.as_ref()),
            text,
            fill: raw.as_ref().map_or(0, |r| r.fill),
            place: Place {
                frame: b.frame,
                degrees: b.degrees,
                flip_h: b.flip_h,
                flip_v: b.flip_v,
            },
            bounds: b.bounds(),
            raw,
            items: items.to_vec(),
            units: own,
        };
        if (dx, dy) != (0.0, 0.0) {
            thing.shift(dx, dy);
        }
        all.push(thing);
    }
    let words: usize = all.iter().map(|t| t.units.len()).sum();
    (words <= MOST_WORDS).then_some((scene, all))
}

impl Thing {
    fn shift(&mut self, dx: f32, dy: f32) {
        let to = Scale { s: 1.0, dx, dy };
        self.place.frame = to.rect(self.place.frame);
        self.bounds = to.rect(self.bounds);
        self.items = to.items(&self.items);
        if let Some(raw) = &mut self.raw {
            raw.shadow = to.items(&raw.shadow);
            raw.body = to.items(&raw.body);
            for p in &mut raw.parts {
                p.cmds.iter_mut().for_each(|c| *c = c.map(|p| to.point(p)));
            }
        }
        self.units.iter_mut().for_each(|u| u.shift(&to));
    }
}

/// For every shape of the old slide its partner on the new one.
fn pairs(old: &[Thing], new: &[Thing]) -> Vec<Option<usize>> {
    let mut taken = vec![false; new.len()];
    let mut out = vec![None; old.len()];
    for (i, a) in old.iter().enumerate().filter(|a| a.1.name.is_some()) {
        let found = (0..new.len()).find(|j| !taken[*j] && new[*j].name == a.name);
        if let Some(j) = found {
            taken[j] = true;
            out[i] = found;
        }
    }
    for same_fill in [true, false] {
        for (i, a) in old.iter().enumerate() {
            if out[i].is_some() || a.name.is_some() {
                continue;
            }
            let fits = |j: &usize| {
                let b = &new[*j];
                !taken[*j]
                    && b.name.is_none()
                    && a.kind == b.kind
                    && a.text == b.text
                    && (!same_fill || a.fill == b.fill)
            };
            let from = a.middle();
            let far = |j: &usize| {
                let to = new[*j].middle();
                (to.x - from.x).hypot(to.y - from.y)
            };
            let found = (0..new.len())
                .filter(fits)
                .min_by(|a, b| far(a).total_cmp(&far(b)));
            if let Some(j) = found {
                taken[j] = true;
                out[i] = found;
            }
        }
    }
    out
}

/// Where the words of the old slide go on the new one: their places in the
/// lists, the same text in the same order.
fn same_words(
    old: &[(usize, usize)],
    new: &[(usize, usize)],
    a: &[Thing],
    b: &[Thing],
) -> Vec<((usize, usize), (usize, usize))> {
    let mut places: HashMap<&str, std::collections::VecDeque<(usize, usize)>> = HashMap::new();
    for at in new {
        let text = b[at.0].units[at.1].text.as_str();
        places.entry(text).or_default().push_back(*at);
    }
    let one = |at: &(usize, usize)| {
        let text = a[at.0].units[at.1].text.as_str();
        Some((*at, places.get_mut(text)?.pop_front()?))
    };
    old.iter().filter_map(one).collect()
}

/// Puts together a [`Morph`].
struct Maker<'a, S: Shaper> {
    shaper: &'a S,
    stills: Vec<Still>,
    acts: Vec<Act>,
    /// The acts of each shape of the two slides.
    of: [Vec<Vec<usize>>; 2],
}

impl<S: Shaper> Maker<'_, S> {
    /// Keeps something to be drawn once; `None` if there is nothing to see.
    fn still(&mut self, items: &[Item]) -> Option<usize> {
        self.still_of(outlined(self.shaper, items))
    }

    fn still_of(&mut self, items: Vec<Item>) -> Option<usize> {
        let bounds = blend::bounds(&items)?;
        self.stills.push(Still { items, bounds });
        Some(self.stills.len() - 1)
    }

    fn act(&mut self, act: Act, old: Option<usize>, new: Option<usize>) {
        for (side, at) in [old, new].into_iter().enumerate() {
            if let Some(at) = at {
                self.of[side][at].push(self.acts.len());
            }
        }
        self.acts.push(act);
    }

    /// A shape alone on its slide: all of it, or without its text.
    fn alone(&mut self, side: usize, at: usize, items: &[Item]) {
        let Some(still) = self.still(items) else {
            return;
        };
        match side {
            0 => self.act(Act::Gone(still), Some(at), None),
            _ => self.act(Act::Come(still), None, Some(at)),
        }
    }

    /// Two shapes that are pairs. Says whether their words are still to do.
    fn pair(&mut self, i: usize, j: usize, a: &Thing, b: &Thing) -> bool {
        let (p, q) = (a.place.frame, b.place.frame);
        let (dx, dy) = (q.x - p.x, q.y - p.y);
        let words = |t: &Thing| t.units.len();
        if words(a) == words(b) && near_items(&a.items, &b.items, dx, dy) {
            if let Some(still) = self.still(&a.items) {
                self.act(Act::Moved(still, dx, dy), Some(i), Some(j));
            }
            return false;
        }
        // Charts and the like fade in place.
        let other = a.kind.starts_with("other ") || b.kind.starts_with("other ");
        if let (Some(old), Some(new), false) = (&a.raw, &b.raw, other)
            && let Some(look) = look_of((a, old), (b, new))
        {
            let look = self.flattened(look, a, b);
            let mut places = [a.place, b.place];
            places[1].degrees = a.place.degrees + turn(a.place.degrees, b.place.degrees);
            let one_shadow = old.shadow.len() == new.shadow.len() && {
                // The same shadow, whatever the size of the shape.
                let ink = |i: &Item| match i {
                    Item::Path { color, .. } => Some(color.0),
                    Item::Rotated { items, .. } => match items.first() {
                        Some(Item::Path { color, .. }) => Some(color.0),
                        _ => None,
                    },
                    _ => None,
                };
                let mut both = old.shadow.iter().zip(&new.shadow);
                both.all(|(x, y)| ink(x).is_some() && ink(x) == ink(y))
            };
            // The shadow of a form changes with it.
            let own = |raw: &Raw| match (&look, &raw.shade) {
                (Look::Form(..), Some(_)) => Vec::new(),
                _ => raw.shadow.clone(),
            };
            let shadows = [own(old), own(new)].map(|s| self.still(&s));
            let body = Body {
                places,
                shadows,
                one_shadow,
                look,
            };
            self.act(Act::Body(Box::new(body)), Some(i), Some(j));
            return true;
        }
        match (self.still(&a.items), self.still(&b.items)) {
            (Some(x), Some(y)) => {
                self.act(Act::Mix([x, y], [a.bounds, b.bounds]), Some(i), Some(j))
            }
            (Some(x), None) => self.act(Act::Gone(x), Some(i), None),
            (None, Some(y)) => self.act(Act::Come(y), None, Some(j)),
            (None, None) => {}
        }
        false
    }

    /// Makes pictures of the gradients that are only stretched.
    fn flattened(&mut self, look: Look, a: &Thing, b: &Thing) -> Look {
        let (p, q) = (&a.place, &b.place);
        let upright = |p: &Place| p.degrees.rem_euclid(360.0) == 0.0;
        let same_way = (p.flip_h, p.flip_v) == (q.flip_h, q.flip_v);
        let (mut parts, shades) = match look {
            Look::Form(parts, shades) => (parts, shades),
            other => return other,
        };
        if upright(p) && upright(q) && same_way {
            for part in &mut parts {
                let gradient = |i: &[Ink; 2]| i.iter().any(|i| matches!(i, Ink::Gradient(_)));
                let whole = |i: &[Ink; 2]| i.iter().all(Ink::is_opaque);
                let own = reframed(&part.cmds[0], p.frame, q.frame);
                if !part.inks.iter().any(gradient)
                    || !part.inks.iter().all(whole)
                    || !blend::near_steps(&own, &part.cmds[1], 0.3)
                {
                    continue;
                }
                let mut one = |side: usize, place: &Place| {
                    let cmds = &part.cmds[side];
                    let fill =
                        |[a, b]: &[Ink; 2]| blend::filled(a, b, side as f32, cmds, &|p: Point| p);
                    self.still(&turned(part.inks.iter().filter_map(fill).collect(), place))
                };
                part.flat = one(0, p).zip(one(1, q)).map(|(a, b)| [a, b]);
            }
        }
        Look::Form(parts, shades)
    }

    fn word(&mut self, (i, a): (usize, &Unit), (j, b): (usize, &Unit)) {
        let of = [
            self.still_of(a.items.clone()),
            self.still_of(b.items.clone()),
        ];
        let mut spots = [a.spot, b.spot];
        spots[1].degrees = a.spot.degrees + turn(a.spot.degrees, b.spot.degrees);
        let change = match (same_letters(a, b), same_ink(a, b)) {
            (true, true) => Change::One(usize::from(b.spot.size > a.spot.size)),
            (true, false) => Change::Color,
            _ => Change::Cross,
        };
        self.act(Act::Word(Word { of, spots, change }), Some(i), Some(j));
    }

    /// A word that stays on its shape, which goes on as another one.
    fn carried(&mut self, side: usize, at: (usize, usize), unit: &Unit, by: (f32, f32)) {
        let still = self.still_of(unit.items.clone());
        let mut of = [None, None];
        of[side] = still;
        let away = |mut spot: Spot| {
            spot.at = Point::new(spot.at.x + by.0, spot.at.y + by.1);
            spot.center = Point::new(spot.center.x + by.0, spot.center.y + by.1);
            spot
        };
        let spots = match side {
            0 => [unit.spot, away(unit.spot)],
            _ => [away(unit.spot), unit.spot],
        };
        let change = Change::Only(side);
        self.act(
            Act::Word(Word { of, spots, change }),
            Some(at.0),
            Some(at.1),
        );
    }
}

/// How the bodies of two shapes become each other, if not by fading.
fn look_of((a, old): (&Thing, &Raw), (b, new): (&Thing, &Raw)) -> Option<Look> {
    if !old.parts.is_empty() && !new.parts.is_empty() {
        let parts = old.parts.len().max(new.parts.len());
        let parts: Option<Vec<Part>> = (0..parts).map(|n| part_of((a, old), (b, new), n)).collect();
        if let Some(parts) = parts {
            let shades = [old.shade.clone(), new.shade.clone()];
            return Some(Look::Form(parts, shades));
        }
    }
    let alike = old.body.len() == new.body.len() && {
        let mut both = old.body.iter().zip(&new.body);
        both.all(|(a, b)| blended(a, b, 0.5).is_some())
    };
    alike.then(|| Look::Items([old.body.clone(), new.body.clone()]))
}

fn part_of((a, old): (&Thing, &Raw), (b, new): (&Thing, &Raw), n: usize) -> Option<Part> {
    let (x, y) = (old.parts.get(n), new.parts.get(n));
    let (p, q) = (a.place.frame, b.place.frame);
    let cmds = match (x, y) {
        (Some(x), Some(y)) => matched(&x.cmds, &y.cmds),
        (Some(x), None) => [x.cmds.clone(), reframed(&x.cmds, p, q)],
        (None, Some(y)) => [reframed(&y.cmds, q, p), y.cmds.clone()],
        (None, None) => return None,
    };
    let fill = |raw: &Raw, n: usize| -> Option<Vec<Ink>> {
        let range = raw.parts.get(n).map_or(0..0, |p| p.fill.clone());
        raw.body.get(range)?.iter().map(ink).collect()
    };
    let (f, g) = (fill(old, n)?, fill(new, n)?);
    let mut inks = Vec::new();
    for n in 0..f.len().max(g.len()) {
        let both = match (f.get(n), g.get(n)) {
            (Some(f), Some(g)) => [f.clone(), g.clone()],
            (Some(f), None) => [f.clone(), f.clear()],
            (None, Some(g)) => [g.clear(), g.clone()],
            (None, None) => continue,
        };
        if !inks_fit(&both[0], &both[1]) {
            return None;
        }
        inks.push(both);
    }
    let line = |raw: &Raw| {
        let (color, width) = raw.parts.get(n)?.line?;
        Some(Line {
            color,
            width,
            dash: raw.dash.clone(),
            ends: [raw.ends.start, raw.ends.end],
        })
    };
    Some(Part {
        cmds,
        inks,
        lines: [line(old), line(new)],
        flat: None,
    })
}

impl Morph {
    /// The way from one slide to another. `None` when there is too much on
    /// them: then they fade.
    pub fn new<S: Shaper>(
        renderer: &mut Renderer<S>,
        pres: &Presentation,
        (old, old_there): (SlideId, &There),
        (new, new_there): (SlideId, &There),
        by: By,
    ) -> Option<Morph> {
        let (before, a) = things(renderer, pres, old, old_there, by)?;
        let (after, b) = things(renderer, pres, new, new_there, by)?;
        let mut make = Maker {
            shaper: renderer.shaper(),
            stills: Vec::new(),
            acts: Vec::new(),
            of: [vec![Vec::new(); a.len()], vec![Vec::new(); b.len()]],
        };
        let behind = |s: &SlideScene| {
            let first = s.parts.first().map_or(s.items.len(), |p| p.1.start);
            s.items[..first].to_vec()
        };
        let (under, over) = (behind(&before), behind(&after));
        let mut ground: Vec<usize> = make.still(&under).into_iter().collect();
        if !near_items(&under, &over, 0.0, 0.0) {
            ground.extend(make.still(&over));
        }
        let pairs = pairs(&a, &b);
        // The words that are free to go anywhere.
        let mut free: [Vec<(usize, usize)>; 2] = Default::default();
        let all_of = |at: usize, t: &Thing| -> Vec<(usize, usize)> {
            (0..t.units.len()).map(|n| (at, n)).collect()
        };
        for (i, j) in pairs.iter().enumerate() {
            let Some(j) = *j else { continue };
            if !make.pair(i, j, &a[i], &b[j]) {
                continue;
            }
            let (own, others) = (all_of(i, &a[i]), all_of(j, &b[j]));
            let found = same_words(&own, &others, &a, &b);
            let whole = found.len() == own.len() && found.len() == others.len();
            if by == By::Object && !whole {
                let (f, g) = (a[i].middle(), b[j].middle());
                let (dx, dy) = (g.x - f.x, g.y - f.y);
                for u in &a[i].units {
                    make.carried(0, (i, j), u, (dx, dy));
                }
                for u in &b[j].units {
                    make.carried(1, (i, j), u, (-dx, -dy));
                }
                continue;
            }
            for (x, y) in &found {
                make.word((i, &a[i].units[x.1]), (j, &b[j].units[y.1]));
            }
            if !whole {
                let left = |all: Vec<(usize, usize)>, used: Vec<(usize, usize)>| {
                    let used: std::collections::HashSet<_> = used.into_iter().collect();
                    all.into_iter().filter(move |w| !used.contains(w))
                };
                free[0].extend(left(own, found.iter().map(|f| f.0).collect()));
                free[1].extend(left(others, found.iter().map(|f| f.1).collect()));
            }
        }
        let mut lone: [Vec<usize>; 2] = Default::default();
        lone[0].extend((0..a.len()).filter(|i| pairs[*i].is_none()));
        let mut has = vec![false; b.len()];
        pairs.iter().flatten().for_each(|j| has[*j] = true);
        lone[1].extend((0..b.len()).filter(|j| !has[*j]));
        for (side, all) in [&a, &b].into_iter().enumerate() {
            for at in &lone[side] {
                let t = &all[*at];
                if by == By::Object || t.units.is_empty() {
                    make.alone(side, *at, &t.items);
                } else {
                    make.alone(side, *at, &t.plain());
                    free[side].extend(all_of(*at, t));
                }
            }
            free[side].sort_unstable();
        }
        let found = same_words(&free[0], &free[1], &a, &b);
        for (x, y) in &found {
            make.word((x.0, &a[x.0].units[x.1]), (y.0, &b[y.0].units[y.1]));
        }
        for (side, all) in [&a, &b].into_iter().enumerate() {
            let used = found.iter().map(|f| if side == 0 { f.0 } else { f.1 });
            let used: std::collections::HashSet<_> = used.collect();
            for w in free[side].iter().filter(|w| !used.contains(w)) {
                let u = &all[w.0].units[w.1];
                make.alone(side, w.0, &u.on_slide());
            }
        }
        let Maker {
            stills, acts, of, ..
        } = make;
        let order = of.map(|shapes| shapes.into_iter().flatten().collect());
        Some(Morph {
            width: after.width,
            height: after.height,
            stills,
            ground,
            acts,
            order,
        })
    }

    pub fn stills(&self) -> &[Still] {
        &self.stills
    }

    /// The pairs of still pictures that are shown as one, each with its box.
    pub fn mixed(&self) -> impl Iterator<Item = ([usize; 2], [Rect; 2])> + '_ {
        self.acts.iter().filter_map(|a| match a {
            Act::Mix(of, from) => Some((*of, *from)),
            _ => None,
        })
    }

    /// What shows at `k` of the time, back to front.
    pub fn at(&self, k: f32) -> Vec<Seen> {
        let p = way(k);
        let mut out: Vec<Seen> = Vec::new();
        for (n, still) in self.ground.iter().enumerate() {
            put(&mut out, if n == 0 { 1.0 } else { p }, placed(*still));
        }
        // What is above what changes half way.
        for act in &self.order[usize::from(p >= 0.5)] {
            match &self.acts[*act] {
                Act::Gone(still) => put(&mut out, leaving(p), placed(*still)),
                Act::Come(still) => put(&mut out, coming(p), placed(*still)),
                Act::Moved(still, dx, dy) => {
                    let what = What::Still {
                        still: *still,
                        by: (1.0, 1.0),
                        to: Point::new(dx * p, dy * p),
                    };
                    put(&mut out, 1.0, what);
                }
                Act::Mix(of, from) => {
                    let what = What::Mix {
                        of: *of,
                        from: *from,
                        to: rect(from[0], from[1], p),
                        k: p,
                    };
                    put(&mut out, 1.0, what);
                }
                Act::Body(body) => self.body(body, p, &mut out),
                Act::Word(word) => self.word(word, p, &mut out),
            }
        }
        out
    }

    /// The still picture as `map` puts it.
    fn by_map(&self, still: usize, map: &Affine) -> What {
        let [a, b, c, d, x, y] = map.0;
        if b == 0.0 && c == 0.0 && a > 0.0 && d > 0.0 {
            return What::Still {
                still,
                by: (a, d),
                to: Point::new(x, y),
            };
        }
        let items = &self.stills[still].items;
        What::Items(items.iter().map(|i| blend::mapped(i, map)).collect())
    }

    fn word(&self, w: &Word, p: f32, out: &mut Vec<Seen>) {
        let [a, b] = &w.spots;
        let size = lerp(a.size, b.size, p);
        let at = point(a.at, b.at, p);
        let center = point(a.center, b.center, p);
        let degrees = lerp(a.degrees, b.degrees, p);
        let mut show = |side: usize, alpha: f32| {
            let Some(still) = w.of[side].filter(|_| alpha > 0.0) else {
                return;
            };
            let own = &w.spots[side];
            let s = size / own.size.max(1e-3);
            let map = Affine([s, 0.0, 0.0, s, at.x - own.at.x * s, at.y - own.at.y * s]);
            let map = match degrees.rem_euclid(360.0) == 0.0 {
                true => map,
                false => Affine::rotation(center, degrees, false, false).then(&map),
            };
            put(out, alpha, self.by_map(still, &map));
        };
        match w.change {
            Change::One(side) => show(side, 1.0),
            // One over the other gives the color between both.
            Change::Color if p < 0.5 => {
                show(0, 1.0);
                show(1, p);
            }
            Change::Color => {
                show(1, 1.0);
                show(0, 1.0 - p);
            }
            Change::Cross => {
                show(0, (2.0 - 2.0 * p).min(1.0));
                show(1, (2.0 * p).min(1.0));
            }
            Change::Only(0) => show(0, 1.0 - p),
            Change::Only(_) => show(1, p),
        }
    }

    fn body(&self, body: &Body, p: f32, out: &mut Vec<Seen>) {
        let [a, b] = &body.places;
        let frame = rect(a.frame, b.frame, p);
        let degrees = lerp(a.degrees, b.degrees, p);
        for (side, own) in body.places.iter().enumerate() {
            let (still, alpha) = match (body.one_shadow, side) {
                (true, 0) => (body.shadows[0], 1.0),
                (true, _) => (None, 0.0),
                (false, 0) => (body.shadows[0], 1.0 - p),
                (false, _) => (body.shadows[1], p),
            };
            let Some(still) = still else { continue };
            let map = onto(own.frame, frame, degrees - own.degrees);
            put(out, alpha, self.by_map(still, &map));
        }
        let sides = if p < 0.5 { a } else { b };
        let place = Place {
            frame,
            degrees,
            ..*sides
        };
        let items = match &body.look {
            Look::Items([x, y]) => {
                let both = x.iter().zip(y);
                turned(both.filter_map(|(x, y)| blended(x, y, p)).collect(), &place)
            }
            Look::Form(parts, shades) => {
                let mut items = Vec::new();
                let to = self.space(body, frame, degrees, p);
                match shades {
                    [Some(a), Some(b)] => {
                        cast(&shade(a, b, p), 1.0, parts, frame, p, &to, &mut items);
                    }
                    [a, b] => {
                        for (s, k) in [(a, 1.0 - p), (b, p)] {
                            if let Some(s) = s {
                                cast(s, k, parts, frame, p, &to, &mut items);
                            }
                        }
                    }
                }
                for part in parts {
                    if let Some([x, y]) = part.flat {
                        put(out, 1.0, What::Items(std::mem::take(&mut items)));
                        // One over the other gives what is between them.
                        for (still, own, k) in [(x, a, 1.0), (y, b, p)] {
                            put(out, k, self.by_map(still, &onto(own.frame, frame, 0.0)));
                        }
                    }
                    part.paint(p, &to, &mut items);
                }
                items
            }
        };
        put(out, 1.0, What::Items(items));
    }

    /// Where the points of a shape are. One that is mirrored on one of the
    /// slides turns over in space, seen with an angle of 60 degrees.
    fn space(&self, body: &Body, frame: Rect, degrees: f32, p: f32) -> impl Fn(Point) -> Point {
        let [a, b] = body.places;
        let sign = |flipped: bool| if flipped { -1.0 } else { 1.0 };
        let (fx, fy) = (sign(a.flip_h), sign(a.flip_v));
        let over = |x: bool, y: bool| {
            let angle: f32 = if x == y { 0.0 } else { PI * p };
            angle.sin_cos()
        };
        let (h, v) = (over(a.flip_h, b.flip_h), over(a.flip_v, b.flip_v));
        let (sin, cos) = degrees.to_radians().sin_cos();
        let eye = Point::new(self.width / 2.0, self.height / 2.0);
        let away = (self.width * 3f32.sqrt() / 2.0).max(1.0);
        let c = Point::new(frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
        move |q| {
            let (x, y) = ((q.x - c.x) * fx, (q.y - c.y) * fy);
            let z = -x * h.0 - y * v.0;
            let (x, y) = (x * h.1, y * v.1);
            let at = Point::new(c.x + x * cos - y * sin, c.y + x * sin + y * cos);
            if z == 0.0 {
                return at;
            }
            let s = 1.0 / (1.0 + z / away).max(0.1);
            Point::new(eye.x + (at.x - eye.x) * s, eye.y + (at.y - eye.y) * s)
        }
    }
}

impl Part {
    /// Its outline, not turned yet.
    fn cmds(&self, p: f32) -> impl Iterator<Item = PathCmd> + '_ {
        let both = self.cmds[0].iter().zip(&self.cmds[1]);
        both.map(move |(a, b)| path::between(a, b, p))
    }

    fn paint(&self, p: f32, to: &impl Fn(Point) -> Point, out: &mut Vec<Item>) {
        let cmds: Vec<PathCmd> = self.cmds(p).map(|c| c.map(to)).collect();
        for [a, b] in self.inks.iter().filter(|_| self.flat.is_none()) {
            out.extend(blend::filled(a, b, p, &cmds, to));
        }
        let mut draw = |l: &Line, color: Color, width: f32| {
            if color.0 & 0xFF > 0 && width > 0.0 {
                let ends = ed_model::slides::LineEnds {
                    start: l.ends[0],
                    end: l.ends[1],
                };
                form::line(&cmds, color, width, l.dash.as_deref(), ends, out);
            }
        };
        match &self.lines {
            [Some(a), Some(b)] if a.same_kind(b) => {
                draw(a, color(a.color, b.color, p), lerp(a.width, b.width, p));
            }
            [a, b] => {
                for (line, k) in [(a, 1.0 - p), (b, p)] {
                    if let Some(l) = line {
                        draw(l, faded(l.color, k), l.width);
                    }
                }
            }
        }
    }
}

/// A shadow between two others.
fn shade(a: &Shade, b: &Shade, p: f32) -> Shade {
    let part = |a: i64, b: i64| (a as f64 + (b - a) as f64 * f64::from(p)).round() as i64;
    let shadow = Shadow {
        blur: part(a.0.blur, b.0.blur),
        distance: part(a.0.distance, b.0.distance),
        direction: part(a.0.direction.into(), b.0.direction.into()) as _,
        alpha: part(a.0.alpha.into(), b.0.alpha.into()) as _,
        ..a.0.clone()
    };
    let rgb = color(Color(a.1 << 8), Color(b.1 << 8), p).0 >> 8;
    (shadow, rgb, a.2 && b.2)
}

/// The shadow of the parts with a fill, `k` as strong as it is.
fn cast(
    (shadow, rgb, boxed): &Shade,
    k: f32,
    parts: &[Part],
    frame: Rect,
    p: f32,
    to: &impl Fn(Point) -> Point,
    out: &mut Vec<Item>,
) {
    let filled = parts.iter().filter(|p| !p.inks.is_empty());
    let cmds: Vec<PathCmd> = filled.flat_map(|part| part.cmds(p)).collect();
    let (dx, dy) = fills::shadow_offset(shadow);
    for item in fills::cast(shadow, *rgb, &cmds, frame, *boxed) {
        if let Item::Path { cmds, color, .. } = item {
            let away = |q: Point| {
                let q = to(q);
                Point::new(q.x + dx, q.y + dy)
            };
            out.push(Item::Path {
                cmds: cmds.into_iter().map(|c| c.map(away)).collect(),
                color: faded(color, k),
                stroke: None,
            });
        }
    }
}

/// The map that puts the box `from` on `to` and turns it there.
fn onto(from: Rect, to: Rect, degrees: f32) -> Affine {
    let share = |to: f32, from: f32| if from > 0.0 { to / from } else { 1.0 };
    let (sx, sy) = (share(to.w, from.w), share(to.h, from.h));
    let map = Affine([sx, 0.0, 0.0, sy, to.x - from.x * sx, to.y - from.y * sy]);
    if degrees.rem_euclid(360.0) == 0.0 {
        return map;
    }
    let center = Point::new(to.x + to.w / 2.0, to.y + to.h / 2.0);
    Affine::rotation(center, degrees, false, false).then(&map)
}

fn placed(still: usize) -> What {
    What::Still {
        still,
        by: (1.0, 1.0),
        to: Point::default(),
    }
}

/// Adds what can be seen, outlines to the ones before them.
fn put(out: &mut Vec<Seen>, alpha: f32, what: What) {
    if alpha <= 0.0 {
        return;
    }
    if let What::Items(new) = &what {
        if new.is_empty() {
            return;
        }
        if let Some(Seen {
            alpha: a,
            what: What::Items(all),
        }) = out.last_mut()
            && *a == alpha
            && alpha == 1.0
        {
            all.extend(new.iter().cloned());
            return;
        }
    }
    out.push(Seen { alpha, what });
}

impl<S: Shaper> SlideEditor<S> {
    /// Morph from one slide to another, by their places.
    pub fn morph(&mut self, from: usize, to: usize, by: By) -> Option<Morph> {
        let pres = &self.deck.pres;
        let ids = pres.slide_ids();
        let (old, new) = (*ids.get(from)?, *ids.get(to)?);
        let there: &There = &all_there;
        Morph::new(&mut self.renderer, pres, (old, there), (new, there), by)
    }
}
