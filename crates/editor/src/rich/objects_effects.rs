//! Glow and reflection of letters.

use std::ops::Range;
use std::sync::Arc;

use ed_model::doc::{BlockId, CharFormat, CharProp, Doc, Pos};
use ed_model::doc_ops::DocOp;
use ed_model::slides::{Glow, LetterLook, Outline, Reflection, Shadow, ShadowSetting};
use ed_render::{Gradient, GradientLine, Item, PathCmd, Point, Rect, path_bounds};
use ed_shapes::see_through;
use ed_text::Shaper;

use super::runs::emu;
use super::{DocEditor, Plan};

/// How many lines, each narrower than the one under it, make a soft edge.
const LAYERS: usize = 6;

/// The light around `letters`, which goes under them.
pub(super) fn glow(doc: &Doc, g: &Glow, letters: &[PathCmd], out: &mut Vec<Item>) {
    let (color, alpha) = (doc.color_rgb(&g.color), g.alpha as f32 / 1e5);
    // It fades away half way to its radius, as in Word.
    let reach = emu(g.radius).clamp(0.0, 200.0);
    if reach < 0.1 || letters.is_empty() {
        return;
    }
    let letters = rounded(letters);
    let mut covered = 0.0f32;
    for i in 1..=LAYERS {
        let total = alpha * i as f32 / LAYERS as f32;
        // What takes the opacity one even step up.
        let a = 1.0 - (1.0 - total) / (1.0 - covered).max(1e-3);
        covered = total;
        let part = 1.15 - 0.85 * (i - 1) as f32 / (LAYERS - 1) as f32;
        out.push(Item::Path {
            cmds: letters.clone(),
            color: see_through(color, a),
            stroke: Some(reach * part),
        });
    }
}

/// The outline with corners that turn in small steps, so that a wide line
/// along it is round there and has no points.
fn rounded(path: &[PathCmd]) -> Vec<PathCmd> {
    const STEP: f32 = 0.35;
    const TINY: f32 = 0.02;
    let mut out = Vec::with_capacity(path.len() * 2);
    let turn = |out: &mut Vec<PathCmd>, at: Point, from: Point, to: Point| {
        let (a, b) = (from.y.atan2(from.x), to.y.atan2(to.x));
        let tau = std::f32::consts::TAU;
        let mut by = (b - a).rem_euclid(tau);
        if by > tau / 2.0 {
            by -= tau;
        }
        let steps = (by.abs() / STEP) as usize;
        let mut p = at;
        for i in 1..=steps {
            let (sin, cos) = (a + by * i as f32 / (steps + 1) as f32).sin_cos();
            p = Point::new(p.x + cos * TINY, p.y + sin * TINY);
            out.push(PathCmd::LineTo(p));
        }
    };
    // Where it is, where it began, and the ways it left and came.
    let (mut at, mut start) = (Point::default(), Point::default());
    let (mut first, mut last): (Option<Point>, Option<Point>) = (None, None);
    for c in path {
        let way = |a: Point, b: Point| {
            let d = Point::new(b.x - a.x, b.y - a.y);
            (d.x.hypot(d.y) > 1e-3).then_some(d)
        };
        let (leaves, comes, to) = match *c {
            PathCmd::MoveTo(p) => {
                (at, start, first, last) = (p, p, None, None);
                out.push(*c);
                continue;
            }
            PathCmd::LineTo(p) => (way(at, p), way(at, p), p),
            PathCmd::QuadTo(a, p) => (way(at, a).or(way(at, p)), way(a, p).or(way(at, p)), p),
            PathCmd::CubicTo(a, b, p) => (
                way(at, a).or(way(at, b)).or(way(at, p)),
                way(b, p).or(way(a, p)).or(way(at, p)),
                p,
            ),
            PathCmd::Close => (way(at, start), way(at, start), start),
        };
        if let (Some(from), Some(to)) = (last, leaves) {
            turn(&mut out, at, from, to);
        }
        if *c == PathCmd::Close {
            if let (Some(from), Some(to)) = (comes.or(last), first) {
                out.push(PathCmd::LineTo(start));
                turn(&mut out, start, from, to);
            }
            last = None;
        } else {
            last = comes.or(last);
            first = first.or(leaves);
        }
        out.push(*c);
        at = to;
    }
    out
}

/// `letters` of the color `rgb` mirrored below the line they stand on.
pub(super) fn reflection(
    r: &Reflection,
    rgb: u32,
    letters: &[PathCmd],
    baseline: f32,
    out: &mut Vec<Item>,
) {
    let Some(b) = path_bounds(letters) else {
        return;
    };
    let top = baseline + emu(r.distance);
    let seen = b.h * r.size as f32 / 1e5;
    if seen < 0.1 {
        return;
    }
    let mirrored = letters
        .iter()
        .map(|c| c.map(|p| Point::new(p.x, top + baseline - p.y)));
    let faded = |share: u32| see_through(rgb, (share as f32 / 1e5).min(1.0));
    out.push(Item::Gradient {
        cmds: mirrored.collect(),
        gradient: Gradient {
            line: GradientLine::Linear {
                from: Point::new(b.x, top),
                to: Point::new(b.x, top + seen),
            },
            stops: vec![(0.0, faded(r.alpha)), (1.0, faded(r.end_alpha))],
            extend: (false, false),
        },
    });
}

/// One of the effects letters can have, for changing it alone.
#[derive(Clone, Debug, PartialEq)]
pub enum LetterEffect {
    Outline(Option<Outline>),
    Shadow(Option<Shadow>),
    Glow(Option<Glow>),
    Reflection(Option<Reflection>),
}

impl LetterEffect {
    fn put(&self, look: &mut LetterLook) {
        match self.clone() {
            LetterEffect::Outline(o) => look.outline = o,
            LetterEffect::Shadow(s) => {
                look.shadow = s.map(ShadowSetting::On);
            }
            LetterEffect::Glow(g) => look.glow = g,
            LetterEffect::Reflection(r) => look.reflection = r,
        }
    }
}

/// The look `f` has, with `effects` changed.
fn changed(f: &CharFormat, effects: &[LetterEffect]) -> CharProp {
    let mut look = f.look.as_deref().cloned().unwrap_or_default();
    effects.iter().for_each(|e| e.put(&mut look));
    CharProp::Look((!look.is_plain()).then(|| Arc::new(look)))
}

impl<S: Shaper> DocEditor<S> {
    pub fn set_letter_effect(&mut self, effect: &LetterEffect) -> bool {
        self.set_letter_effects(std::slice::from_ref(effect))
    }

    /// Changes these effects of the selected letters, or of the word that the
    /// caret is in, and leaves the others as they are.
    pub fn set_letter_effects(&mut self, effects: &[LetterEffect]) -> bool {
        if effects.is_empty() {
            return false;
        }
        let before = self.core.sel;
        let inside = self.chosen_text();
        let ranges: Vec<(BlockId, Range<usize>)> = match &inside {
            Some(paras) => paras
                .iter()
                .map(|b| (*b, 0..self.core.para_text(*b).len()))
                .collect(),
            None => {
                let (a, b) = self.core.ordered();
                let (a, b) = match a == b {
                    true => self.word_around(a),
                    false => (a, b),
                };
                self.core.ranges_between(a, b)
            }
        };
        let mut ops = Vec::new();
        for (block, r) in ranges {
            let Some(p) = self.core.doc.paragraph(block) else {
                continue;
            };
            let mut at = 0;
            for s in &p.text.spans {
                let (from, to) = (at.max(r.start), (at + s.len).min(r.end));
                at += s.len;
                if from < to {
                    ops.push(DocOp::FormatText {
                        at: Pos::new(block, from),
                        len: to - from,
                        props: vec![changed(&s.format, effects)],
                    });
                }
            }
        }
        if ops.is_empty() {
            if inside.is_none() && before.anchor == before.head {
                // For what is typed next.
                let mut f = self.core.typing_format(before.head);
                f.apply(&changed(&f, effects));
                self.core.pending = Some(f);
                return true;
            }
            return false;
        }
        let ops = self.core.track_formats(ops);
        let others = self.chosen_objects();
        self.history.end_merge();
        let done = self
            .run("Text effects", None, Plan::new(ops, before))
            .is_ok();
        self.history.end_merge();
        if done && inside.is_some() {
            self.choose(&others);
        }
        done
    }

    /// The word around `at`, or nothing.
    fn word_around(&mut self, at: Pos) -> (Pos, Pos) {
        if !self.is_inside_word(at) {
            return (at, at);
        }
        let before = self.core.sel;
        self.core.select_word(at);
        let word = self.core.ordered();
        self.core.sel = before;
        word
    }

    /// The effects of the first selected letter.
    pub fn letter_look(&self) -> LetterLook {
        let at = match self.chosen_text() {
            Some(paras) => match paras.first() {
                Some(b) => Pos::new(*b, 0),
                None => return LetterLook::default(),
            },
            None => {
                let (a, b) = self.core.ordered();
                if a == b {
                    let f = self.core.typing_format(a);
                    return f.look.as_deref().cloned().unwrap_or_default();
                }
                a
            }
        };
        let p = self.core.doc.paragraph(at.block);
        let look = p.and_then(|p| {
            let f = self
                .core
                .doc
                .resolve_char(&p.format, p.text.format_at(at.offset)?);
            f.look.as_deref().cloned()
        });
        look.unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use ed_model::doc::Color;
    use ed_text::TextShaper;

    use super::*;

    const GLOW: Glow = Glow {
        color: Color::Rgb(0xFF_0000),
        alpha: 40_000,
        radius: 127_000,
    };
    const MIRROR: Reflection = Reflection {
        blur: 6_350,
        distance: 12_700,
        alpha: 50_000,
        end_alpha: 0,
        size: 50_000,
    };

    fn editor(text: &str) -> DocEditor<TextShaper> {
        let mut e = DocEditor::new(TextShaper::bundled().unwrap(), ed_docx::blank());
        e.set_viewport(1000.0);
        e.type_text(text);
        e
    }

    #[test]
    fn one_effect_leaves_the_others() {
        let mut e = editor("one दुई three");
        let block = e.doc().body()[0];
        let before = e.doc().clone();
        e.select_range(Pos::new(block, 0), Pos::new(block, 3));
        assert!(e.set_letter_effect(&LetterEffect::Shadow(Some(Shadow::default()))));
        e.select_range(Pos::new(block, 0), Pos::new(block, 19));
        assert!(e.set_letter_effect(&LetterEffect::Glow(Some(GLOW))));
        let spans = &e.doc().paragraph(block).unwrap().text.spans;
        let has: Vec<_> = spans
            .iter()
            .map(|s| {
                let l = s.format.look.as_ref().unwrap();
                (s.len, l.shadow.is_some(), l.glow.is_some())
            })
            .collect();
        // Devanagari letters have three bytes, and a piece of their own with
        // the space behind them.
        let glow = |len| (len, false, true);
        assert_eq!(has, [(3, true, true), glow(1), glow(10), glow(5)]);
        assert_eq!(e.letter_look().glow, Some(GLOW));
        assert!(e.set_letter_effect(&LetterEffect::Glow(None)));
        assert!(e.set_letter_effect(&LetterEffect::Shadow(None)));
        assert_eq!(e.doc().body(), before.body());
        for _ in 0..4 {
            assert!(e.undo());
        }
        assert_eq!(e.doc().body(), before.body());
        // The word that the caret is in.
        e.select_range(Pos::new(block, 1), Pos::new(block, 1));
        assert!(e.set_letter_effect(&LetterEffect::Reflection(Some(MIRROR))));
        let spans = &e.doc().paragraph(block).unwrap().text.spans;
        assert_eq!(spans[0].len, 3);
        assert!(spans[1].format.look.is_none());
    }

    #[test]
    fn the_mirror_starts_under_the_letters_and_ends_in_time() {
        // Letters 10 high on a line at 100, seen for one half.
        let letters = ed_render::rect_path(Rect::new(20.0, 90.0, 8.0, 10.0));
        let mut out = Vec::new();
        reflection(&MIRROR, 0, &letters, 100.0, &mut out);
        let [Item::Gradient { cmds, gradient }] = &out[..] else {
            panic!("{out:?}");
        };
        let b = path_bounds(cmds).unwrap();
        // One point is 4/3 of a pixel.
        let top = 100.0 + 4.0 / 3.0;
        assert!(
            (b.y - top).abs() < 0.01 && (b.h - 10.0).abs() < 0.01,
            "{b:?}"
        );
        let GradientLine::Linear { from, to } = gradient.line else {
            panic!()
        };
        assert!((from.y - top).abs() < 0.01 && (to.y - top - 5.0).abs() < 0.01);
        assert_eq!(gradient.extend, (false, false));
    }

    #[test]
    fn corners_turn_in_small_steps() {
        let square = ed_render::rect_path(Rect::new(0.0, 0.0, 8.0, 10.0));
        let round = rounded(&square);
        let points: Vec<Point> = round
            .iter()
            .filter_map(|c| match c {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) => Some(*p),
                _ => None,
            })
            .collect();
        let ways: Vec<f32> = points
            .windows(2)
            .filter(|w| w[0] != w[1])
            .map(|w| (w[1].y - w[0].y).atan2(w[1].x - w[0].x))
            .collect();
        for w in ways.windows(2) {
            let by = (w[1] - w[0]).rem_euclid(std::f32::consts::TAU);
            assert!(by < 0.4, "{by}");
        }
        // Nobody sees that anything moved.
        let b = path_bounds(&round).unwrap();
        assert!(b.x > -0.2 && b.y > -0.2 && b.w < 8.4 && b.h < 10.4, "{b:?}");
        // A line that goes on straight gets nothing.
        let straight = [
            PathCmd::MoveTo(Point::new(0.0, 0.0)),
            PathCmd::LineTo(Point::new(5.0, 0.0)),
            PathCmd::LineTo(Point::new(9.0, 0.0)),
        ];
        assert_eq!(rounded(&straight), straight);
    }

    #[test]
    fn the_glow_is_soft_and_as_opaque_as_asked() {
        let letters = ed_render::rect_path(Rect::new(0.0, 0.0, 8.0, 10.0));
        let mut out = Vec::new();
        glow(&Doc::new(), &GLOW, &letters, &mut out);
        let mut through = 1.0;
        let mut last = f32::MAX;
        for i in &out {
            let Item::Path {
                color,
                stroke: Some(w),
                ..
            } = i
            else {
                panic!("{i:?}");
            };
            assert_eq!(color.0 >> 8, 0xFF_0000);
            assert!(*w < last);
            last = *w;
            through *= 1.0 - (color.0 & 0xFF) as f32 / 255.0;
        }
        assert!((1.0 - through - 0.4).abs() < 0.02, "{through}");
    }
}
