//! Text bent along the lines of a warp (`a:prstTxWarp`).
//!
//! A warp with single lines carries the text on them, letter by letter in its
//! own size. The others have pairs of lines, and the text is stretched to
//! fill the space between them.

use crate::curve::{Curve, Part, flat, mix, parts};
use crate::{Adjust, Geometry};
use ed_render::{PathCmd, Point, Rect};
use std::ops::Range;

/// A letter, or a group of letters that belong together, as laid out in one
/// block of text without a warp.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Piece {
    /// Its outline, placed in the block.
    pub cmds: Vec<PathCmd>,
    /// From where to where it reaches in its line, the space at its sides
    /// included.
    pub x: (f32, f32),
    /// Whether it bends along a line. Letters do not, but the headline of
    /// Devanagari would break if it did not.
    pub bends: bool,
}

/// One line of the block.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TextLine {
    pub pieces: Vec<Piece>,
    pub baseline: f32,
    /// How far its font reaches below the baseline. Text on a single line
    /// hangs over it by that much, as in Office.
    pub descent: f32,
}

/// The outlines of the text in `frame`, by line and piece as given. `align`
/// says where a line stands on a longer path: 0 at the start, 0.5 in the
/// middle, 1 at the end.
pub fn bend(
    warp: &Geometry,
    frame: Rect,
    adjusts: &[Adjust],
    lines: &[TextLine],
    align: f32,
) -> Vec<Vec<Vec<PathCmd>>> {
    let rails: Vec<Rail> = warp
        .outlines(frame, adjusts)
        .iter()
        .filter_map(|o| Rail::new(parts(&o.cmds)))
        .collect();
    let all_ink = lines.iter().flat_map(ink).reduce(joined);
    let (Some(ink_box), false) = (all_ink, rails.is_empty()) else {
        let same = |l: &TextLine| l.pieces.iter().map(|p| p.cmds.clone()).collect();
        return lines.iter().map(same).collect();
    };
    let mut out = Vec::with_capacity(lines.len());
    if rails.len() % 2 == 1 {
        for (rail, lines) in rails.iter().zip(shared(lines, rails.len())) {
            // The block stands on the line outside a bow, hangs under it below.
            let stands = if rail.bows_up() {
                lines.last()
            } else {
                lines.first()
            };
            let base = stands.map_or(0.0, |l| l.baseline);
            let row = |l: &TextLine| along(rail, l, l.baseline - base, align);
            out.extend(lines.iter().map(row));
        }
        return out;
    }
    let pairs: Vec<&[Rail]> = rails.chunks_exact(2).collect();
    // How far the letters of all lines reach over and under the baseline.
    let reach = |of: fn(&TextLine, Rect) -> f32| {
        let all = lines.iter().flat_map(|l| ink(l).map(move |r| of(l, r)));
        all.fold(f32::NEG_INFINITY, f32::max)
    };
    let rise = reach(|l, r| l.baseline - r.y);
    let fall = reach(|l, r| r.y + r.h - l.baseline);
    for (pair, lines) in pairs.iter().zip(shared(lines, pairs.len())) {
        let Some(own) = lines.iter().flat_map(ink).reduce(joined) else {
            out.extend(lines.iter().map(|l| vec![Vec::new(); l.pieces.len()]));
            continue;
        };
        let mut space = Rect::new(ink_box.x, own.y, ink_box.w, own.h);
        if pairs.len() > 1 {
            // Letters get the same height in all of them.
            space.y = lines[0].baseline - rise;
            space.h = lines[lines.len() - 1].baseline + fall - space.y;
        }
        out.extend(lines.iter().map(|l| {
            let bent = |p: &Piece| between(pair, space, &p.cmds);
            l.pieces.iter().map(bent).collect()
        }));
    }
    out
}

/// Deals the lines out to `count` places: the first ones get one more.
fn shared(lines: &[TextLine], count: usize) -> impl Iterator<Item = &[TextLine]> {
    let each = lines.len() / count;
    let more = lines.len() % count;
    let mut at = 0;
    (0..count).map(move |i| {
        let from = at;
        at += each + usize::from(i < more);
        &lines[from..at]
    })
}

fn ink(line: &TextLine) -> impl Iterator<Item = Rect> {
    line.pieces
        .iter()
        .filter_map(|p| ed_render::path_bounds(&p.cmds))
}

fn joined(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let right = (a.x + a.w).max(b.x + b.w);
    let bottom = (a.y + a.h).max(b.y + b.h);
    Rect::new(x, y, right - x, bottom - y)
}

fn along(rail: &Rail, line: &TextLine, down: f32, align: f32) -> Vec<Vec<PathCmd>> {
    let left = line
        .pieces
        .iter()
        .map(|p| p.x.0)
        .fold(f32::INFINITY, f32::min);
    let right = line
        .pieces
        .iter()
        .map(|p| p.x.1)
        .fold(f32::NEG_INFINITY, f32::max);
    let width = right - left;
    if width <= 0.0 || !width.is_finite() {
        return line.pieces.iter().map(|p| p.cmds.clone()).collect();
    }
    // A line that is longer than its path gets smaller.
    let scale = (rail.length / width).min(1.0);
    let start = (rail.length - width * scale) * align;
    let place = |x: f32| (start + (x - left) * scale) / rail.length;
    let beside = |u: f32, x: f32, y: f32| {
        let (p, (dx, dy)) = rail.at(u);
        Point::new(p.x + dx * x - dy * y, p.y + dy * x + dx * y)
    };
    let height = |y: f32| (y - line.baseline + line.descent) * scale + down;
    let one = |piece: &Piece| {
        if piece.bends {
            let to = |p: Point| beside(place(p.x), 0.0, height(p.y));
            return mapped(&piece.cmds, width / 48.0, &[], to);
        }
        let middle = (piece.x.0 + piece.x.1) / 2.0;
        let u = place(middle);
        moved(&piece.cmds, |p| {
            beside(u, (p.x - middle) * scale, height(p.y))
        })
    };
    line.pieces.iter().map(one).collect()
}

fn between(pair: &[Rail], space: Rect, cmds: &[PathCmd]) -> Vec<PathCmd> {
    let (w, h) = (space.w.max(1e-3), space.h.max(1e-3));
    let to = |p: Point| {
        let u = (p.x - space.x) / w;
        let (a, b) = (pair[0].at(u).0, pair[1].at(u).0);
        mix(a, b, (p.y - space.y) / h)
    };
    let mut corners: Vec<f32> = pair
        .iter()
        .flat_map(|r| r.corners.iter().copied())
        .collect();
    for c in &mut corners {
        *c = space.x + *c * w;
    }
    mapped(cmds, w / 32.0, &corners, to)
}

fn moved(cmds: &[PathCmd], to: impl Fn(Point) -> Point) -> Vec<PathCmd> {
    let one = |c: &PathCmd| match *c {
        PathCmd::MoveTo(p) => PathCmd::MoveTo(to(p)),
        PathCmd::LineTo(p) => PathCmd::LineTo(to(p)),
        PathCmd::QuadTo(a, p) => PathCmd::QuadTo(to(a), to(p)),
        PathCmd::CubicTo(a, b, p) => PathCmd::CubicTo(to(a), to(b), to(p)),
        PathCmd::Close => PathCmd::Close,
    };
    cmds.iter().map(one).collect()
}

/// The path with every point moved by `to`, in pieces that reach over `step`
/// at most and end at the `corners`, which are places on the x axis.
fn mapped(
    cmds: &[PathCmd],
    step: f32,
    corners: &[f32],
    to: impl Fn(Point) -> Point,
) -> Vec<PathCmd> {
    let mut out = Vec::with_capacity(cmds.len() * 2);
    for Part { curves, is_closed } in parts(cmds) {
        let Some(first) = curves.first() else {
            continue;
        };
        out.push(PathCmd::MoveTo(to(first.0[0])));
        for c in &curves {
            let reach = |i: usize| {
                let values = c.0.map(|p| if i == 0 { p.x } else { p.y });
                values.into_iter().fold(f32::NEG_INFINITY, f32::max)
                    - values.into_iter().fold(f32::INFINITY, f32::min)
            };
            // Upright lines stay straight between two rails.
            let size = reach(0).max(if c.1 { 0.0 } else { reach(1) / 4.0 });
            let count = (size / step).ceil().clamp(1.0, 64.0);
            let mut places: Vec<f32> = (0..=count as u32).map(|i| i as f32 / count).collect();
            for corner in corners {
                split_at(c, *corner, &mut places);
            }
            for pair in places.windows(2) {
                out.push(fitted(c, pair[0]..pair[1], &to));
            }
        }
        if is_closed {
            out.push(PathCmd::Close);
        }
    }
    out
}

/// Adds the places where the curve crosses `x`.
fn split_at(c: &Curve, x: f32, places: &mut Vec<f32>) {
    let mut found = Vec::new();
    for pair in places.windows(2) {
        let (mut a, mut b) = (pair[0], pair[1]);
        let side = |t: f32| c.at(t).x < x;
        if side(a) == side(b) {
            continue;
        }
        for _ in 0..16 {
            let middle = (a + b) / 2.0;
            if side(middle) == side(a) {
                a = middle;
            } else {
                b = middle;
            }
        }
        found.push((a + b) / 2.0);
    }
    if !found.is_empty() {
        places.extend(found);
        places.sort_by(f32::total_cmp);
        places.dedup_by(|a, b| *a - *b < 1e-4);
    }
}

/// A curve through what `to` makes of this part of `c`, with the same
/// directions at both ends.
fn fitted(c: &Curve, part: Range<f32>, to: &impl Fn(Point) -> Point) -> PathCmd {
    let length = part.end - part.start;
    let at = |t: f32| to(c.at(t));
    let (a, d) = (at(part.start), at(part.end));
    let (p, q) = (at(part.start + length / 3.0), at(part.end - length / 3.0));
    // The curve that passes through all four at even places.
    let near = |s: Point, e: Point, p: Point, q: Point| {
        let one = |s: f32, e: f32, p: f32, q: f32| (18.0 * p - 9.0 * q - 5.0 * s + 2.0 * e) / 6.0;
        Point::new(one(s.x, e.x, p.x, q.x), one(s.y, e.y, p.y, q.y))
    };
    let (b, c) = (near(a, d, p, q), near(d, a, q, p));
    let flat = |m: Point, t: f32| {
        let on = mix(a, d, t);
        (m.x - on.x).hypot(m.y - on.y) < 0.01
    };
    if flat(p, 1.0 / 3.0) && flat(q, 2.0 / 3.0) {
        PathCmd::LineTo(d)
    } else {
        PathCmd::CubicTo(b, c, d)
    }
}

/// A line of a warp.
struct Rail {
    points: Vec<Point>,
    /// How far each point is along the line.
    along: Vec<f32>,
    length: f32,
    /// Where it has corners, as parts of its length.
    corners: Vec<f32>,
}

impl Rail {
    fn new(parts: Vec<Part>) -> Option<Rail> {
        let curves: Vec<Curve> = parts.into_iter().flat_map(|p| p.curves).collect();
        let (points, length) = flat(&curves, 0.002);
        if points.len() < 2 || length <= 0.0 || !length.is_finite() {
            return None;
        }
        let mut sum = 0.0;
        let mut along = vec![0.0];
        along.extend(points.windows(2).map(|p| {
            sum += (p[1].x - p[0].x).hypot(p[1].y - p[0].y);
            sum
        }));
        let mut corners = Vec::new();
        let mut done = 0.0;
        for pair in curves.windows(2) {
            done += flat(&pair[..1], 0.002).1;
            if pair[0].1 && pair[1].1 {
                corners.push(done / length);
            }
        }
        Some(Rail {
            points,
            along,
            length,
            corners,
        })
    }

    /// The point at this part of its length and the direction there. Goes on
    /// straight at both ends.
    fn at(&self, u: f32) -> (Point, (f32, f32)) {
        let s = u * self.length;
        let i = self.along.partition_point(|a| *a <= s);
        let i = i.clamp(1, self.points.len() - 1);
        let (a, b) = (self.points[i - 1], self.points[i]);
        let d = (self.along[i] - self.along[i - 1]).max(1e-6);
        let direction = ((b.x - a.x) / d, (b.y - a.y) / d);
        (mix(a, b, (s - self.along[i - 1]) / d), direction)
    }

    fn bows_up(&self) -> bool {
        let (_, start) = self.at(0.0);
        let (_, end) = self.at(1.0);
        // Turns clockwise, as the numbers on a clock do.
        let turn = start.0 * end.1 - start.1 * end.0;
        let middle = self.at(0.5).0;
        let (a, b) = (self.points[0], self.points[self.points.len() - 1]);
        let side = (b.x - a.x) * (middle.y - a.y) - (b.y - a.y) * (middle.x - a.x);
        if side.abs() > 1.0 {
            side < 0.0
        } else {
            turn >= 0.0
        }
    }
}
