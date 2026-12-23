//! What is wrong with how a slide looks, measured on the slide as it is laid
//! out: text that does not fit or is covered, too little contrast, margins
//! and gaps. The chat model and the template creator ask it about slides
//! they made.

use std::collections::BTreeMap;
use std::rc::Rc;

use ed_model::slides::{PlaceholderKind, Presentation, ShapeId, SlideId};
use ed_render::{Affine, Color, Gradient, Item, PathCmd, Point, Rect};
use ed_text::Shaper;

use crate::fills::flatten;
use crate::scene::{BoxKind, Renderer, ShapeBox, SlideScene};

/// Letters looked at for one shape.
const SAMPLES: usize = 200;
/// Contrast needed for text of ordinary size, and for large text (WCAG).
const CONTRAST: (f32, f32) = (4.5, 3.0);
/// Points from which text counts as large.
const LARGE: f32 = 18.0;
const SMALLEST: f32 = 12.0;
/// More words than this on a slide are hard to follow.
const MOST_WORDS: usize = 60;

/// One thing that is wrong.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub shape: ShapeId,
    /// The name of the shape.
    pub name: String,
    pub problem: Problem,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    /// The text is so many percent higher than its box.
    TooMuchText { over: u32 },
    /// Text or a table goes beyond the edge of the slide.
    OffSlide,
    /// So many percent of its letters are under another shape.
    Covered { by: ShapeId, share: u32 },
    /// Its text and that of another shape lie on each other.
    TextOnText { other: ShapeId },
    /// The edge of a card runs through its words or just below them.
    OnEdge { by: Option<ShapeId> },
    /// The contrast of its letters with what is behind them.
    Contrast { ratio: f32, needed: f32 },
    /// Text stands so close to an edge, in 1000ths of the slide's width.
    NearEdge { edge: &'static str, distance: u32 },
    /// Its smallest text, in points.
    SmallText { points: f32 },
    /// The slide has so many words.
    ManyWords { words: usize },
    /// The gaps in its row, from the smallest to the largest, in 1000ths of
    /// the slide's width.
    UnevenGaps { least: u32, most: u32 },
    /// Its left edge is nearly that of another shape: so many 1000ths of
    /// the slide's width beside it.
    NotInLine { other: ShapeId, by: u32 },
    /// The text fills so many percent of a large place, at this size.
    MuchSpace { filled: u32, points: f32 },
    /// A place of the layout nobody filled.
    EmptyPlace,
}

impl Finding {
    /// It can stay so: the slide can be read and nothing is in the way.
    pub fn is_advice(&self) -> bool {
        matches!(
            self.problem,
            Problem::MuchSpace { .. }
                | Problem::ManyWords { .. }
                | Problem::NearEdge { .. }
                | Problem::UnevenGaps { .. }
                | Problem::NotInLine { .. }
        )
    }

    /// In plain words, with what helps.
    pub fn words(&self) -> String {
        let what = format!("\u{201c}{}\u{201d} (id {})", self.name, self.shape.0);
        match &self.problem {
            Problem::TooMuchText { over } => format!(
                "The text of {what} is {over} % higher than its box. Shorten it, make it smaller or the box larger."
            ),
            Problem::OffSlide => format!("{what} goes beyond the edge of the slide."),
            Problem::Covered { by, share } => {
                format!(
                    "{share} % of the text of {what} is covered by the shape with id {}.",
                    by.0
                )
            }
            Problem::TextOnText { other } => format!(
                "The text of {what} lies on the text of the shape with id {}.",
                other.0
            ),
            Problem::OnEdge { by } => {
                let card = match by {
                    Some(id) => format!("the shape with id {}", id.0),
                    None => "a card of the layout".to_owned(),
                };
                format!(
                    "The title {what} touches the upper edge of {card}. Leave 20 or more between them: move the title up or the card down."
                )
            }
            Problem::Contrast { ratio, needed } => format!(
                "The text of {what} is hard to read: its contrast with what is behind it is {ratio:.1}, and it needs {needed:.1}. Make one of the two darker or lighter."
            ),
            Problem::NearEdge { edge, distance } => format!(
                "The text of {what} stands only {distance} from the {edge} edge; leave 40 or more."
            ),
            Problem::SmallText { points } => {
                format!("{what} has text of only {points:.0} points.")
            }
            Problem::ManyWords { words } => {
                format!("The slide has {words} words. Under 40 are easier to follow.")
            }
            Problem::UnevenGaps { least, most } => {
                format!("The gaps in the row of {what} are uneven: from {least} to {most}.")
            }
            Problem::NotInLine { other, by } => format!(
                "{what} starts {by} beside the left edge of the shape with id {}; put them in one line.",
                other.0
            ),
            Problem::MuchSpace { filled, points } => {
                let larger = match *points < 23.5 {
                    true => "Write it in 24 to 28, or show",
                    false => "Show",
                };
                format!(
                    "The text of {what} fills only {filled} % of its place, at {points:.0} points. {larger} the contents as a block instead: steps, cards, numbers, a picture or a chart."
                )
            }
            Problem::EmptyPlace => format!("The place {what} is empty: fill or delete it."),
        }
    }
}

/// Looks at one slide. The worst things come first.
pub fn check<S: Shaper>(
    renderer: &mut Renderer<S>,
    pres: &Presentation,
    slide: SlideId,
) -> Vec<Finding> {
    let (Some(scene), Some(content)) = (renderer.scene(pres, slide), pres.slide(slide)) else {
        return Vec::new();
    };
    let mut look = Look::new(&scene);
    look.items(&scene.items, &Affine::IDENTITY, 1.0, &[]);
    let footer = |id: ShapeId| {
        let place = content.find_shape(id).and_then(|s| s.placeholder.as_ref());
        place.is_some_and(|p| p.kind.is_footer())
    };
    let mut found: Vec<(ShapeId, Problem)> = Vec::new();
    for b in &scene.shapes {
        text_problems(&look, b, footer(b.id), &mut found);
        fit_problems(&scene, b, &mut found);
        if !footer(b.id) {
            space_problems(&look, b, &mut found);
        }
    }
    for (i, a) in look.texts.iter().enumerate() {
        for b in &look.texts[i + 1..] {
            if a.shape != b.shape && a.lies_on(b) {
                found.push((b.shape, Problem::TextOnText { other: a.shape }));
            }
        }
    }
    let titles = scene.shapes.iter().filter(|b| {
        let place = content
            .find_shape(b.id)
            .and_then(|s| s.placeholder.as_ref());
        place.is_some_and(|p| p.kind.master_kind() == PlaceholderKind::Title)
    });
    for b in titles {
        edge_problems(&look, b.id, &mut found);
    }
    place_problems(&look, &footer, &mut found);
    let texts = content.shapes.iter().filter(|s| !footer(s.id));
    let words = texts
        .flat_map(|s| s.flattened())
        .filter_map(|s| s.text().map(|t| t.to_plain().split_whitespace().count()))
        .sum::<usize>();
    if words > MOST_WORDS
        && let Some(first) = content.shapes.first()
    {
        found.push((first.id, Problem::ManyWords { words }));
    }
    let name = |id: ShapeId| content.find_shape(id).map(|s| s.name.clone());
    found
        .into_iter()
        .map(|(shape, problem)| Finding {
            shape,
            name: name(shape).unwrap_or_default(),
            problem,
        })
        .collect()
}

/// The outlines in one place, as straight pieces, and the box around them.
struct Outline {
    loops: Vec<Vec<Point>>,
    around: Rect,
}

impl Outline {
    fn new(cmds: &[PathCmd], map: &Affine) -> Outline {
        let mut loops = Vec::new();
        let mut from = 0;
        let moves = |c: &PathCmd| matches!(c, PathCmd::MoveTo(_));
        for to in 1..=cmds.len() {
            if to == cmds.len() || moves(&cmds[to]) {
                let points = flatten(&cmds[from..to]);
                loops.push(points.into_iter().map(|p| map.apply(p)).collect());
                from = to;
            }
        }
        let around = box_around(loops.iter().flatten().copied());
        Outline { loops, around }
    }

    /// Whether a point is inside, by the non-zero rule.
    fn has(&self, p: Point) -> bool {
        if !self.around.contains(p) {
            return false;
        }
        let mut turns = 0;
        for l in &self.loops {
            for (a, b) in l.iter().zip(l.iter().cycle().skip(1)) {
                if (a.y <= p.y) == (b.y <= p.y) {
                    continue;
                }
                let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
                if x > p.x {
                    turns += if a.y < b.y { 1 } else { -1 };
                }
            }
        }
        turns != 0
    }
}

fn box_around(points: impl Iterator<Item = Point>) -> Rect {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for p in points {
        b = [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)];
    }
    match b[0] <= b[2] {
        true => Rect::new(b[0], b[1], b[2] - b[0], b[3] - b[1]),
        false => Rect::default(),
    }
}

enum Paint {
    Plain(Color),
    /// With the way back to where its places are stated.
    Gradient(Gradient, Affine),
    /// A picture: its colours are not known here.
    Picture,
}

/// Something painted over an area.
struct Mark {
    /// The one of the slide's own shapes it belongs to.
    shape: Option<ShapeId>,
    outline: Outline,
    clips: Vec<Rc<Outline>>,
    paint: Paint,
    alpha: f32,
}

impl Mark {
    /// The colour at a point and how much it covers; `None` beside it.
    fn at(&self, p: Point) -> Option<(Option<Color>, f32)> {
        if !self.outline.has(p) || !self.clips.iter().all(|c| c.has(p)) {
            return None;
        }
        let color = match &self.paint {
            Paint::Picture => return Some((None, self.alpha)),
            Paint::Plain(c) => *c,
            Paint::Gradient(g, back) => g.color(g.place(back.apply(p))?)?,
        };
        let alpha = (color.0 & 0xFF) as f32 / 255.0 * self.alpha;
        Some((Some(color), alpha))
    }
}

struct Letter {
    at: Point,
    color: Color,
    /// In points.
    size: f32,
    /// How many marks were painted before it.
    after: usize,
}

/// The letters of one shape.
struct Text {
    shape: ShapeId,
    letters: Vec<Letter>,
    lines: Vec<Rect>,
}

fn shared(a: Rect, b: Rect) -> f32 {
    let w = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
    let h = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
    if w > 0.0 && h > 0.0 { w * h } else { 0.0 }
}

impl Text {
    fn lies_on(&self, other: &Text) -> bool {
        let area = |t: &Text| t.lines.iter().map(|r| r.w * r.h).sum::<f32>();
        let both = self
            .lines
            .iter()
            .flat_map(|a| other.lines.iter().map(move |b| shared(*a, *b)));
        both.sum::<f32>() > 0.08 * area(self).min(area(other)).max(1.0)
    }
}

/// Everything painted, back to front.
struct Look<'a> {
    scene: &'a SlideScene,
    now: Option<ShapeId>,
    marks: Vec<Mark>,
    texts: Vec<Text>,
}

impl<'a> Look<'a> {
    fn new(scene: &'a SlideScene) -> Self {
        Look {
            scene,
            now: None,
            marks: Vec::new(),
            texts: Vec::new(),
        }
    }

    fn items(&mut self, items: &[Item], map: &Affine, alpha: f32, clips: &[Rc<Outline>]) {
        // Only the outermost list is divided among the shapes.
        let outermost = std::ptr::eq(items.as_ptr(), self.scene.items.as_ptr());
        let mut parts = self.scene.parts.iter().peekable();
        for (i, item) in items.iter().enumerate() {
            if outermost {
                while parts.next_if(|(_, r)| r.end <= i).is_some() {}
                let part = parts.peek().filter(|(_, r)| r.contains(&i));
                self.now = part.map(|p| p.0);
            }
            self.item(item, map, alpha, clips);
        }
    }

    fn mark(
        &mut self,
        cmds: &[PathCmd],
        map: &Affine,
        alpha: f32,
        clips: &[Rc<Outline>],
        paint: Paint,
    ) {
        self.marks.push(Mark {
            shape: self.now,
            outline: Outline::new(cmds, map),
            clips: clips.to_vec(),
            paint,
            alpha,
        });
    }

    fn item(&mut self, item: &Item, map: &Affine, alpha: f32, clips: &[Rc<Outline>]) {
        let boxed = ed_render::rect_path;
        match item {
            Item::Rect { rect, color } => {
                self.mark(&boxed(*rect), map, alpha, clips, Paint::Plain(*color));
            }
            Item::Path {
                cmds,
                color,
                stroke: None,
            } => self.mark(cmds, map, alpha, clips, Paint::Plain(*color)),
            Item::Gradient { cmds, gradient } => {
                if let Some(back) = map.invert() {
                    let paint = Paint::Gradient(gradient.clone(), back);
                    self.mark(cmds, map, alpha, clips, paint);
                }
            }
            Item::Image { rect, .. } | Item::ClippedImage { clip: rect, .. } => {
                self.mark(&boxed(*rect), map, alpha, clips, Paint::Picture);
            }
            Item::Picture { map: placed, .. } => {
                let unit = boxed(Rect::new(0.0, 0.0, 1.0, 1.0));
                self.mark(&unit, &map.then(placed), alpha, clips, Paint::Picture);
            }
            Item::Rotated {
                center,
                degrees,
                flip_h,
                flip_v,
                items,
            } => {
                let turn = Affine::rotation(*center, *degrees, *flip_h, *flip_v);
                self.items(items, &map.then(&turn), alpha, clips);
            }
            Item::Layer(layer) => {
                let mut clips = clips.to_vec();
                clips.extend(layer.clip.iter().map(|c| Rc::new(Outline::new(c, map))));
                self.items(&layer.items, map, alpha * layer.alpha, &clips);
            }
            Item::Glyphs {
                origin,
                size,
                color,
                glyphs,
            } => {
                let Some(shape) = self.now else { return };
                if self.texts.last().is_none_or(|t| t.shape != shape) {
                    self.texts.push(Text {
                        shape,
                        letters: Vec::new(),
                        lines: Vec::new(),
                    });
                }
                let (after, Some(text)) = (self.marks.len(), self.texts.last_mut()) else {
                    return;
                };
                let (Some(first), Some(last)) = (glyphs.first(), glyphs.last()) else {
                    return;
                };
                let (left, right) = (origin.x + first.x, origin.x + last.x + size * 0.5);
                let line = Rect::new(left, origin.y - size * 0.72, right - left, size * 0.8);
                let corners = [
                    Point::new(line.x, line.y),
                    Point::new(line.x + line.w, line.y),
                    Point::new(line.x + line.w, line.y + line.h),
                    Point::new(line.x, line.y + line.h),
                ];
                text.lines
                    .push(box_around(corners.iter().map(|p| map.apply(*p))));
                // Slide pixels are 96 to the inch, points 72.
                let points = size * 0.75;
                text.letters.extend(glyphs.iter().map(|g| Letter {
                    at: map.apply(Point::new(
                        origin.x + g.x + size * 0.25,
                        origin.y + g.y - size * 0.3,
                    )),
                    color: *color,
                    size: points,
                    after,
                }));
            }
            Item::Line { .. } | Item::Path { .. } => {}
        }
    }

    /// 0xRRGGBB behind a letter; `None` over a picture.
    fn behind(&self, letter: &Letter) -> Option<[f32; 3]> {
        let mut below = Some([255.0; 3]);
        for m in &self.marks[..letter.after] {
            let Some((color, alpha)) = m.at(letter.at) else {
                continue;
            };
            below = match (color, below) {
                (Some(c), _) if alpha > 0.98 => Some(rgb(c)),
                (Some(c), Some(b)) => Some(mix(b, rgb(c), alpha)),
                (None, _) if alpha > 0.1 => None,
                (_, b) => b,
            };
        }
        below
    }
}

fn rgb(c: Color) -> [f32; 3] {
    let [r, g, b, _] = c.0.to_be_bytes();
    [r, g, b].map(f32::from)
}

fn mix(below: [f32; 3], over: [f32; 3], alpha: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| below[i] + (over[i] - below[i]) * alpha)
}

/// How far apart two colours are to the eye, from 1 to 21 (WCAG).
fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
    let light = |c: [f32; 3]| {
        let [r, g, b] = c.map(|v| {
            let v = v / 255.0;
            match v <= 0.040_45 {
                true => v / 12.92,
                false => ((v + 0.055) / 1.055).powf(2.4),
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn percent(part: usize, all: usize) -> u32 {
    (part * 100 / all.max(1)) as u32
}

/// Problems with the letters of a shape.
fn text_problems(look: &Look, b: &ShapeBox, footer: bool, out: &mut Vec<(ShapeId, Problem)>) {
    let all = look.texts.iter().filter(|t| t.shape == b.id);
    let letters: Vec<&Letter> = all.clone().flat_map(|t| &t.letters).collect();
    if letters.is_empty() {
        return;
    }
    let page = Rect::new(-2.0, -2.0, look.scene.width + 4.0, look.scene.height + 4.0);
    let ends = |r: &Rect| {
        page.contains(Point::new(r.x, r.y)) && page.contains(Point::new(r.x + r.w, r.y + r.h))
    };
    if !all.clone().flat_map(|t| &t.lines).all(ends) {
        out.push((b.id, Problem::OffSlide));
    }
    let step = letters.len().div_ceil(SAMPLES);
    let some: Vec<&&Letter> = letters.iter().step_by(step).collect();

    let mut covered: BTreeMap<ShapeId, usize> = BTreeMap::new();
    let mut hard: Vec<(f32, f32)> = Vec::new();
    for letter in &some {
        let over = look.marks[letter.after..].iter().find(|m| {
            let other = m.shape.is_some_and(|s| s != b.id);
            other && m.at(letter.at).is_some_and(|(_, alpha)| alpha > 0.5)
        });
        if let Some(shape) = over.and_then(|m| m.shape) {
            *covered.entry(shape).or_default() += 1;
        }
        let Some(behind) = look.behind(letter) else {
            continue;
        };
        let alpha = (letter.color.0 & 0xFF) as f32 / 255.0;
        let ratio = contrast(mix(behind, rgb(letter.color), alpha), behind);
        let needed = match letter.size >= LARGE {
            true => CONTRAST.1,
            false => CONTRAST.0,
        };
        // Dates and numbers are meant to stand back.
        let needed = if footer { 2.5 } else { needed };
        if ratio < needed {
            hard.push((ratio, needed));
        }
    }
    if let Some((by, count)) = covered.into_iter().max_by_key(|c| c.1) {
        let share = percent(count, some.len());
        if share >= 3 {
            out.push((b.id, Problem::Covered { by, share }));
        }
    }
    if percent(hard.len(), some.len()) >= 10 {
        hard.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (ratio, needed) = hard[hard.len() / 2];
        out.push((b.id, Problem::Contrast { ratio, needed }));
    }
    if footer {
        return;
    }
    let points = letters.iter().map(|l| l.size).fold(f32::MAX, f32::min);
    if points < SMALLEST - 0.3 {
        out.push((b.id, Problem::SmallText { points }));
    }
    let around = box_around(
        all.flat_map(|t| &t.lines)
            .flat_map(|r| [Point::new(r.x, r.y), Point::new(r.x + r.w, r.y + r.h)]),
    );
    let (w, h) = (look.scene.width, look.scene.height);
    let nearest = [
        ("left", around.x),
        ("right", w - around.x - around.w),
        ("top", around.y),
        ("bottom", h - around.y - around.h),
    ];
    let nearest = nearest.into_iter().min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((edge, distance)) = nearest
        && (0.0..w * 0.02).contains(&distance)
    {
        let distance = thousandths(distance, w);
        out.push((b.id, Problem::NearEdge { edge, distance }));
    }
}

/// A card that begins inside of a title or directly below its letters.
fn edge_problems(look: &Look, title: ShapeId, out: &mut Vec<(ShapeId, Problem)>) {
    let own = || look.texts.iter().filter(|t| t.shape == title);
    let corners = own().flat_map(|t| &t.lines);
    let words =
        box_around(corners.flat_map(|r| [Point::new(r.x, r.y), Point::new(r.x + r.w, r.y + r.h)]));
    let sizes = own().flat_map(|t| &t.letters).map(|l| l.size);
    // Slide pixels again, from points.
    let size = sizes.fold(0.0, f32::max) / 0.75;
    let (w, h) = (look.scene.width, look.scene.height);
    let touches = |m: &&Mark| {
        let r = m.outline.around;
        let beside = r.x >= words.x + words.w || r.x + r.w <= words.x;
        let near = r.y > words.y && r.y < words.y + words.h + 0.12 * size;
        if m.shape == Some(title) || beside || !near {
            return false;
        }
        // A card, not a line, a small sign or a landscape: its upper edge
        // is straight.
        let card = r.w > 0.15 * w && r.w < 0.95 * w && r.h > 0.08 * h;
        let inside = |x: f32| m.outline.has(Point::new(r.x + r.w * x, r.y + 2.0));
        card && m.alpha > 0.3 && [0.12, 0.5, 0.88].into_iter().all(inside)
    };
    if size > 0.0
        && let Some(m) = look.marks.iter().find(touches)
    {
        out.push((title, Problem::OnEdge { by: m.shape }));
    }
}

fn thousandths(v: f32, width: f32) -> u32 {
    (v / width.max(1.0) * 1000.0).round().max(0.0) as u32
}

/// Whether the text of a shape fits, and whether a place is empty.
fn fit_problems(scene: &SlideScene, b: &ShapeBox, out: &mut Vec<(ShapeId, Problem)>) {
    if b.empty_placeholder {
        out.push((b.id, Problem::EmptyPlace));
        return;
    }
    let in_group = scene.inner.iter().filter(|x| x.group == Some(b.id));
    for x in std::iter::once(b).chain(in_group) {
        let Some(t) = &x.text else { continue };
        let written = t.paras.iter().any(|p| p.height() > 0.0) && t.height > 0.0;
        let room = t.inner.h.max(1.0);
        if written && t.height > room * 1.03 + 2.0 {
            let over = ((t.height / room - 1.0) * 100.0).round() as u32;
            out.push((b.id, Problem::TooMuchText { over }));
            break;
        }
    }
    let r = b.bounds();
    let beyond =
        r.x < -4.0 || r.y < -4.0 || r.x + r.w > scene.width + 4.0 || r.y + r.h > scene.height + 4.0;
    if b.kind == BoxKind::Table && beyond {
        out.push((b.id, Problem::OffSlide));
    }
}

/// A few small words at the top of a large place, with nothing else in it.
fn space_problems(look: &Look, b: &ShapeBox, out: &mut Vec<(ShapeId, Problem)>) {
    let (scene, r) = (look.scene, b.bounds());
    let Some(t) = b.text.as_ref().filter(|_| !b.empty_placeholder) else {
        return;
    };
    let share = t.height / t.inner.h.max(1.0);
    if r.h < scene.height * 0.42 || r.w < scene.width * 0.3 || share >= 0.5 {
        return;
    }
    let letters = look.texts.iter().filter(|x| x.shape == b.id);
    let sizes = letters.flat_map(|x| &x.letters).map(|l| l.size);
    let points = sizes.fold(0.0, f32::max);
    // Large words with air around them are meant so.
    if points <= 0.0 || points >= 32.0 {
        return;
    }
    let holds = |x: &&ShapeBox| x.id != b.id && (x.text.is_some() || x.kind != BoxKind::Shape);
    let others = scene.shapes.iter().filter(holds);
    let taken: f32 = others.map(|x| shared(x.bounds(), r)).sum();
    if taken < 0.1 * r.w * r.h {
        let filled = (share * 100.0).round() as u32;
        out.push((b.id, Problem::MuchSpace { filled, points }));
    }
}

/// Edges nearly in line, and rows with uneven gaps.
fn place_problems(
    look: &Look,
    footer: &dyn Fn(ShapeId) -> bool,
    out: &mut Vec<(ShapeId, Problem)>,
) {
    let holds = |b: &&ShapeBox| {
        let content = match b.kind {
            BoxKind::Shape => b.text.is_some() && !b.empty_placeholder,
            BoxKind::Picture | BoxKind::Table | BoxKind::Opaque => true,
            BoxKind::Line | BoxKind::Group => false,
        };
        content && b.degrees == 0.0 && !footer(b.id)
    };
    let boxes: Vec<&ShapeBox> = look.scene.shapes.iter().filter(holds).collect();
    let width = look.scene.width;
    // Where the words begin; centered ones need not stand in a line.
    let words = |id: ShapeId| {
        let own = look.texts.iter().filter(|t| t.shape == id);
        let lines = own.flat_map(|t| &t.lines).map(|r| r.x);
        lines.fold(f32::MAX, f32::min)
    };
    let beside = |by: f32| by > width * 0.002 && by < width * 0.012;
    'line: for (i, a) in boxes.iter().enumerate() {
        for b in &boxes[i + 1..] {
            let by = (a.frame.x - b.frame.x).abs();
            let below = a.frame.y + a.frame.h <= b.frame.y + 2.0
                || b.frame.y + b.frame.h <= a.frame.y + 2.0;
            if below && beside(by) && beside((words(a.id) - words(b.id)).abs()) {
                let by = thousandths(by, width).max(1);
                out.push((b.id, Problem::NotInLine { other: a.id, by }));
                break 'line;
            }
        }
    }
    let mut left = boxes;
    while let Some(first) = left.first().copied() {
        let near = |a: f32, b: f32| (a - b).abs() < 3.0;
        let same = |b: &&ShapeBox| near(b.frame.y, first.frame.y) && near(b.frame.h, first.frame.h);
        let (mut row, rest): (Vec<_>, Vec<_>) = left.into_iter().partition(same);
        left = rest;
        if row.len() < 3 {
            continue;
        }
        row.sort_by(|a, b| a.frame.x.total_cmp(&b.frame.x));
        let gaps = row
            .windows(2)
            .map(|w| w[1].frame.x - w[0].frame.x - w[0].frame.w);
        let (least, most) = gaps.fold((f32::MAX, f32::MIN), |(a, b), g| (a.min(g), b.max(g)));
        if least >= 0.0 && most - least > width * 0.006 {
            let (least, most) = (thousandths(least, width), thousandths(most, width));
            out.push((first.id, Problem::UnevenGaps { least, most }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_model::doc::{CharProp, Color as Ink, Theme};
    use ed_model::history::Document;
    use ed_model::slide_ops::SlideOp;
    use ed_model::slides::{
        Autofit, Background, Fill, FillDetail, Geometry, GradientShape, Layout, Master, Shape,
        ShapeKind, Slide, SlideSize, TextLoc, Transform,
    };
    use ed_text::FakeShaper;

    /// A slide 1000 units wide, where a unit is 12,192 EMU, of these shapes.
    fn problems(
        shapes: Vec<Shape>,
        change: impl Fn(SlideId) -> Vec<SlideOp>,
    ) -> Vec<(u64, Problem)> {
        let mut pres = Presentation::new(SlideSize::WIDESCREEN);
        let master = pres.add_master(Master::new(Theme::default()));
        let layout = Layout {
            name: String::new(),
            kind: None,
            master,
            background: Background::Inherit,
            shapes: Vec::new(),
            show_master_shapes: true,
            color_map: None,
            source: None,
        };
        let layout = pres.add_layout(layout).unwrap();
        let mut slide = Slide::new(layout);
        slide.shapes = shapes;
        let id = pres.push_slide(slide).unwrap();
        for op in change(id) {
            pres.apply(&op).unwrap();
        }
        let mut renderer = Renderer::new(FakeShaper);
        let found = check(&mut renderer, &pres, id);
        found.into_iter().map(|f| (f.shape.0, f.problem)).collect()
    }

    fn at(x: i64, y: i64, w: i64, h: i64) -> Transform {
        Transform::new(x * 12_192, y * 12_192, w * 12_192, h * 12_192)
    }

    fn text(id: u64, t: Transform, words: &str) -> Shape {
        let mut s = Shape::text_box(ShapeId(id), t, words);
        if let ShapeKind::Auto(a) = &mut s.kind
            && let Some(t) = &mut a.text
        {
            t.props.autofit = Some(Autofit::None);
        }
        s
    }

    fn card(id: u64, t: Transform, color: u32) -> Shape {
        let mut s = Shape::geometry(ShapeId(id), t, Geometry::Rect);
        s.fill = Some(Fill::Solid(Ink::Rgb(color)));
        s
    }

    fn none(_: SlideId) -> Vec<SlideOp> {
        Vec::new()
    }

    #[test]
    fn a_tidy_slide_has_no_problem() {
        let shapes = vec![
            text(20, at(80, 40, 840, 60), "A title"),
            card(21, at(80, 150, 400, 300), 0xDDEEFF),
            text(22, at(80, 160, 400, 200), "Words on a pale card"),
        ];
        assert_eq!(problems(shapes, none), []);
    }

    #[test]
    fn covered_words_are_found_by_what_covers_them() {
        let words = text(20, at(100, 100, 800, 60), "Twenty letters there");
        let half = card(21, at(0, 90, 160, 80), 0xFFFFFF);
        let found = problems(vec![words.clone(), half.clone()], none);
        let [(20, Problem::Covered { by, share })] = found[..] else {
            panic!("{found:?}")
        };
        assert!(by == ShapeId(21) && (10..60).contains(&share), "{share}");
        // The same shape behind them, or drawn beside them, covers nothing.
        assert_eq!(problems(vec![half, words.clone()], none), []);
        let mut round = card(21, at(80, 95, 100, 100), 0xFFFFFF);
        round.kind = Shape::geometry(ShapeId(21), at(0, 0, 1, 1), Geometry::Ellipse).kind;
        round.transform = Some(at(0, 60, 110, 60));
        assert_eq!(problems(vec![words, round], none), []);
    }

    #[test]
    fn contrast_is_measured_with_what_is_painted_there() {
        // Black on white is 21, and #777777 on white is known to be 4.48.
        assert!((contrast([0.0; 3], [255.0; 3]) - 21.0).abs() < 0.01);
        assert!((contrast([119.0; 3], [255.0; 3]) - 4.48).abs() < 0.01);
        let words = || text(20, at(100, 100, 800, 60), "Dark words on it");
        let dark = problems(vec![card(21, at(0, 0, 1000, 560), 0x202020), words()], none);
        assert!(
            matches!(dark[..], [(20, Problem::Contrast { ratio, .. })] if ratio < 2.0),
            "{dark:?}"
        );
        // On a background from white to black only the lower words fade.
        let fade = |slide| {
            let shape = GradientShape::Linear { angle: 5_400_000 };
            let detail = FillDetail::gradient(Ink::Rgb(0xFFFFFF), Ink::Rgb(0), shape);
            vec![SlideOp::fill_background(slide, detail)]
        };
        let low = text(22, at(100, 460, 800, 60), "Dark words below");
        let found = problems(vec![words(), low], fade);
        assert!(
            matches!(found[..], [(22, Problem::Contrast { .. })]),
            "{found:?}"
        );
        // White words on it are fine there.
        let light = |slide| {
            let at = TextLoc::shape(slide, ShapeId(22)).at(0, 0);
            let props = vec![CharProp::Color(Some(Ink::Rgb(0xFFFFFF)))];
            let mut ops = fade(slide);
            ops.push(SlideOp::FormatText { at, len: 16, props });
            ops
        };
        let low = text(22, at(100, 460, 800, 60), "Dark words below");
        assert_eq!(problems(vec![low], light), []);
    }

    #[test]
    fn a_title_on_the_edge_of_a_card_is_found() {
        let title = |y: i64| {
            let mut s = text(20, at(80, y, 840, 40), "Two ways to the mountain");
            s.placeholder = Some(ed_model::slides::Placeholder {
                kind: PlaceholderKind::Title,
                index: 0,
            });
            s
        };
        let cards = |y: i64| card(21, at(60, y, 440, 300), 0xEEEEEE);
        let found = |shapes| {
            let all = problems(shapes, none).into_iter();
            all.filter(|(_, p)| matches!(p, Problem::OnEdge { .. }))
                .collect::<Vec<_>>()
        };
        let edge = Problem::OnEdge {
            by: Some(ShapeId(21)),
        };
        // Its letters go from about 104 to 125.
        assert_eq!(found(vec![cards(115), title(100)]), [(20, edge)]);
        // Below it with a gap, behind all of it, or a line under it.
        assert_eq!(found(vec![cards(160), title(100)]), []);
        assert_eq!(found(vec![cards(80), title(100)]), []);
        let line = card(21, at(60, 126, 440, 3), 0);
        assert_eq!(found(vec![line, title(100)]), []);
    }

    #[test]
    fn what_does_not_fit_is_found() {
        let long = "many words ".repeat(12);
        let found = problems(vec![text(20, at(100, 100, 300, 50), &long)], none);
        assert!(
            matches!(found[..], [(20, Problem::TooMuchText { over })] if over > 100),
            "{found:?}"
        );
        let found = problems(
            vec![text(20, at(900, 100, 300, 60), "Beyond the edge")],
            none,
        );
        assert!(found.contains(&(20, Problem::OffSlide)), "{found:?}");
        let found = problems(vec![text(20, at(2, 100, 300, 60), "Close")], none);
        assert!(
            matches!(found[..], [(20, Problem::NearEdge { edge: "left", .. })]),
            "{found:?}"
        );
    }

    #[test]
    fn a_large_place_with_few_small_words_is_found() {
        let place = |h: i64| text(20, at(60, 130, 880, h), "One\nTwo\nThree");
        let found = problems(vec![place(330)], none);
        assert!(
            matches!(found[..], [(20, Problem::MuchSpace { filled, points })] if filled < 50 && points == 18.0),
            "{found:?}"
        );
        // A smaller place, or a picture of its own in the empty part, is fine.
        assert_eq!(problems(vec![place(150)], none), []);
        let chart = text(
            21,
            at(60, 300, 880, 150),
            "What it means\nin words\nand so on",
        );
        assert_eq!(problems(vec![place(330), chart], none), []);
    }

    #[test]
    fn texts_on_each_other_and_uneven_rows() {
        let shapes = vec![
            text(20, at(100, 100, 400, 60), "First words"),
            text(21, at(110, 105, 400, 60), "Other words"),
        ];
        let found = problems(shapes, none);
        let on = (21, Problem::TextOnText { other: ShapeId(20) });
        assert!(found.contains(&on), "{found:?}");
        let row = |last: i64| {
            let place = [100, 320, last].map(|x| at(x, 200, 200, 100));
            let made = place
                .into_iter()
                .zip(20..)
                .map(|(t, id)| text(id, t, "Step"));
            problems(made.collect(), none)
        };
        assert_eq!(row(540), []);
        let uneven = Problem::UnevenGaps {
            least: 20,
            most: 60,
        };
        assert_eq!(row(580), [(20, uneven)]);
        let shapes = vec![
            text(20, at(100, 100, 400, 60), "Above"),
            text(21, at(106, 300, 400, 60), "Below"),
        ];
        let beside = Problem::NotInLine {
            other: ShapeId(20),
            by: 6,
        };
        assert_eq!(problems(shapes, none), [(21, beside)]);
    }
}
