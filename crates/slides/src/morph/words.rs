//! The text of a shape as words or letters that can go their own ways.

use ed_editor::rich::text::{ObjectKind, Paint};
use ed_render::{Color, Glyph, Item, Layer, PathCmd, Point, Rect, Scale};
use ed_text::Shaper;

use super::By;
use crate::TextBox;
use crate::scene::ShapeBox;
use crate::text::color;

/// Stands for the bullet or number of a paragraph.
const LABEL: &str = "\u{1}";

/// Where a word is.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    /// Its left end on the baseline, before it is turned.
    pub at: Point,
    pub size: f32,
    /// It is turned about this point.
    pub center: Point,
    pub degrees: f32,
}

/// A letter of a font: which one, and where in sizes from the start.
#[derive(Clone, Copy, Debug)]
struct Sign {
    font: u32,
    id: u32,
    x: f32,
    y: f32,
}

/// A line under or through a word, or the color behind it.
#[derive(Clone, Copy, Debug)]
struct Rule {
    rect: Rect,
    color: Color,
}

/// What moves as one: a word, or a letter with its marks.
#[derive(Clone, Debug)]
pub struct Unit {
    pub text: String,
    pub spot: Spot,
    /// How it is drawn before it is turned.
    pub items: Vec<Item>,
    signs: Vec<Sign>,
    inks: Vec<u32>,
    rules: Vec<Rule>,
}

impl Unit {
    fn new(text: &str, at: Point, size: f32, (center, degrees): (Point, f32)) -> Unit {
        Unit {
            text: text.to_string(),
            spot: Spot {
                at,
                size,
                center,
                degrees,
            },
            items: Vec::new(),
            signs: Vec::new(),
            inks: Vec::new(),
            rules: Vec::new(),
        }
    }

    /// Text that is drawn as a picture, as one unit.
    pub fn whole(text: &str, b: &ShapeBox, items: Vec<Item>) -> Unit {
        let f = b.frame;
        let center = Point::new(f.x + f.w / 2.0, f.y + f.h / 2.0);
        let turn = (center, b.text_degrees());
        let mut unit = Unit::new(text, Point::new(f.x, f.y), f.h.max(1.0), turn);
        // Never the same letters: it may bend otherwise.
        unit.inks.push(0);
        unit.items = items;
        unit
    }

    pub fn shift(&mut self, to: &Scale) {
        self.items = to.items(&self.items);
        self.spot.at = to.point(self.spot.at);
        self.spot.center = to.point(self.spot.center);
    }

    /// As it is on its slide.
    pub fn on_slide(&self) -> Vec<Item> {
        if self.spot.degrees.rem_euclid(360.0) == 0.0 {
            return self.items.clone();
        }
        vec![Item::Rotated {
            center: self.spot.center,
            degrees: self.spot.degrees,
            flip_h: false,
            flip_v: false,
            items: self.items.clone(),
        }]
    }

    fn letters<S: Shaper>(
        &mut self,
        shaper: &S,
        glyphs: impl Iterator<Item = Glyph>,
        at: Point,
        size: f32,
        color: Color,
    ) {
        let own = self.spot;
        let share = own.size.max(1e-3);
        let mut cmds = Vec::new();
        for g in glyphs {
            let to = Point::new(at.x + g.x, at.y + g.y);
            self.signs.push(Sign {
                font: g.font.0,
                id: g.id,
                x: (to.x - own.at.x) / share,
                y: (to.y - own.at.y) / share,
            });
            let outline = shaper.outline(g.font, g.id, size).into_iter();
            cmds.extend(outline.map(|c| c.map(|p| Point::new(p.x + to.x, p.y + to.y))));
        }
        self.inks.push(color.0);
        if cmds.is_empty() {
            return;
        }
        match self.items.last_mut() {
            Some(Item::Path {
                cmds: all,
                color: c,
                ..
            }) if *c == color => all.extend(cmds),
            _ => self.items.push(Item::Path {
                cmds,
                color,
                stroke: None,
            }),
        }
    }

    /// Draws a line, or makes the one before longer.
    fn rule(&mut self, rect: Rect, color: Color) {
        let joins = |r: &&mut Rule| {
            r.color == color
                && r.rect.y == rect.y
                && r.rect.h == rect.h
                && (r.rect.x + r.rect.w - rect.x).abs() < 0.5
        };
        match self.rules.iter_mut().find(joins) {
            Some(r) => r.rect.w = rect.x + rect.w - r.rect.x,
            None => self.rules.push(Rule { rect, color }),
        }
    }

    /// Its lines and background to its letters.
    fn finish(&mut self, behind: &[Rule]) {
        for r in &self.rules {
            self.inks.push(r.color.0);
            self.items.push(Item::Rect {
                rect: r.rect,
                color: r.color,
            });
        }
        for r in behind {
            self.inks.push(r.color.0);
            self.items.insert(
                0,
                Item::Rect {
                    rect: r.rect,
                    color: r.color,
                },
            );
        }
    }
}

/// Whether two words are the same letters of the same font, whatever their
/// size and color.
pub fn same_letters(a: &Unit, b: &Unit) -> bool {
    let near = |x: f32, y: f32| (x - y).abs() < 0.02;
    let same = |(a, b): (&Sign, &Sign)| {
        a.font == b.font && a.id == b.id && near(a.x, b.x) && near(a.y, b.y)
    };
    !a.signs.is_empty()
        && a.signs.len() == b.signs.len()
        && a.rules.len() == b.rules.len()
        && a.inks.len() == b.inks.len()
        && a.signs.iter().zip(&b.signs).all(same)
}

pub fn same_ink(a: &Unit, b: &Unit) -> bool {
    a.inks == b.inks
}

/// The lines through and under a stretch of text, and the color behind it.
fn rules(paint: &Paint, size: f32, (x, w): (f32, f32), base: f32) -> Vec<(Rect, Color)> {
    let thick = (size / 18.0).max(0.5);
    let ink = color(paint.color);
    let line = |y: f32| (Rect::new(x, y - thick / 2.0, w, thick), ink);
    let mut all = Vec::new();
    if paint.underline {
        let y = base + (size * 0.12).max(1.0);
        all.push(line(y));
        if paint.double_underline {
            all.push(line(y + 2.0 * thick));
        }
    }
    if paint.strike {
        all.push(line(base - size * 0.27));
    }
    if paint.double_strike {
        all.push(line(base - size * 0.22));
        all.push(line(base - size * 0.32));
    }
    all
}

/// Adds the words of a text, or its letters. `turn` is how all of it is
/// turned; a cell can turn its own.
pub fn units<S: Shaper>(shaper: &S, tb: &TextBox, by: By, turn: (Point, f32), out: &mut Vec<Unit>) {
    let f = tb.frame;
    let turn = match tb.turn == 0.0 {
        true => turn,
        false => (Point::new(f.x + f.w / 2.0, f.y + f.h / 2.0), tb.turn),
    };
    for b in &tb.paras {
        let l = &b.layout;
        for (k, line) in l.lines.iter().enumerate() {
            let top = b.y + line.top;
            let baseline = top + line.baseline;
            if k == 0
                && let Some(label) = &l.label
                && !label.shaped.glyphs.is_empty()
            {
                let at = Point::new(b.x + b.shift(0) + l.label_x(), baseline);
                let size = label.style.size;
                let mut unit = Unit::new(LABEL, at, size, turn);
                let glyphs = label.shaped.glyphs.iter().copied();
                unit.letters(shaper, glyphs, at, size, color(label.paint.color));
                out.push(unit);
            }
            let clusters = &l.shaped.clusters;
            let from = clusters.partition_point(|c| c.text.start < line.start);
            // The word it is in, the last one of the line, and the colors
            // behind that.
            let mut open = false;
            let mut last: Option<usize> = None;
            let mut behind: Vec<Rule> = Vec::new();
            // What lines go on below spaces, if another word follows.
            let mut gap: Vec<(Rect, Color)> = Vec::new();
            for c in &clusters[from..] {
                if c.text.start >= line.end {
                    break;
                }
                let run = l
                    .shaped
                    .runs
                    .partition_point(|r| r.text.end <= c.text.start);
                let (Some(run), Some(text)) = (l.shaped.runs.get(run), b.text.get(c.text.clone()))
                else {
                    continue;
                };
                let Some(paint) = l.paints.get(run.style) else {
                    continue;
                };
                let x = b.x + l.line_x(&b.text, k, c.text.start);
                let base = baseline - paint.raise;
                let own = rules(paint, run.size, (x, c.advance), base);
                let back = paint.highlight.map(|h| Rule {
                    rect: Rect::new(x, top, c.advance, line.height),
                    color: color(h),
                });
                let space = paint.object.is_none() && text.chars().all(char::is_whitespace);
                if space {
                    open = false;
                    gap.extend(own);
                    continue;
                }
                if !open || by == By::Character {
                    if let Some(i) = last {
                        for (rect, color) in gap.drain(..) {
                            out[i].rule(rect, color);
                        }
                        out[i].finish(&std::mem::take(&mut behind));
                    }
                    gap.clear();
                    out.push(Unit::new("", Point::new(x, base), run.size, turn));
                    last = Some(out.len() - 1);
                    open = true;
                }
                let Some(unit) = out.last_mut() else { continue };
                let at = Point::new(x, base);
                let ink = color(paint.color);
                match &paint.object {
                    Some(ObjectKind::Opaque(shown)) => {
                        unit.text.push_str(shown);
                        let glyphs = shaper.shape(shown, run.size).glyphs;
                        unit.letters(shaper, glyphs.into_iter(), at, run.size, ink);
                    }
                    Some(_) => {}
                    None => {
                        unit.text.push_str(text);
                        let glyphs = l.shaped.glyphs.get(c.glyphs.clone()).unwrap_or_default();
                        let glyphs = glyphs.iter().map(|g| Glyph { x: g.x - c.x, ..*g });
                        unit.letters(shaper, glyphs, at, run.size, ink);
                    }
                }
                for (rect, color) in own {
                    unit.rule(rect, color);
                }
                match (behind.last_mut(), back) {
                    (Some(a), Some(b)) if a.color == b.color => {
                        a.rect.w = b.rect.x + b.rect.w - a.rect.x;
                    }
                    (_, b) => behind.extend(b),
                }
            }
            if let Some(i) = last {
                out[i].finish(&behind);
            }
        }
    }
}

/// `items` with outlines in place of letters.
pub fn outlined<S: Shaper>(shaper: &S, items: &[Item]) -> Vec<Item> {
    let one = |item: &Item| match item {
        Item::Glyphs {
            origin,
            size,
            color,
            glyphs,
        } => {
            let mut cmds: Vec<PathCmd> = Vec::new();
            for g in glyphs {
                let at = |p: Point| Point::new(p.x + origin.x + g.x, p.y + origin.y + g.y);
                let outline = shaper.outline(g.font, g.id, *size).into_iter();
                cmds.extend(outline.map(|c| c.map(at)));
            }
            Item::Path {
                cmds,
                color: *color,
                stroke: None,
            }
        }
        Item::Rotated {
            center,
            degrees,
            flip_h,
            flip_v,
            items,
        } => Item::Rotated {
            center: *center,
            degrees: *degrees,
            flip_h: *flip_h,
            flip_v: *flip_v,
            items: outlined(shaper, items),
        },
        Item::Layer(layer) => Item::Layer(Layer {
            items: outlined(shaper, &layer.items),
            ..layer.clone()
        }),
        other => other.clone(),
    };
    items.iter().map(one).collect()
}
