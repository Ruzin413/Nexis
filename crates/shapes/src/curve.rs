//! Paths as curves of one kind.

use ed_render::{PathCmd, Point};
use std::f32::consts::FRAC_1_SQRT_2;

/// A Bezier curve; the mark says that it is a straight line.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Curve(pub [Point; 4], pub bool);

impl Curve {
    pub fn line(a: Point, b: Point) -> Curve {
        Curve([a, mix(a, b, 1.0 / 3.0), mix(a, b, 2.0 / 3.0), b], true)
    }

    pub fn at(&self, t: f32) -> Point {
        if self.1 {
            return mix(self.0[0], self.0[3], t);
        }
        self.split(t).0.0[3]
    }

    pub fn split(&self, t: f32) -> (Curve, Curve) {
        let [a, b, c, d] = self.0;
        if self.1 {
            let m = mix(a, d, t);
            return (Curve::line(a, m), Curve::line(m, d));
        }
        let (ab, bc, cd) = (mix(a, b, t), mix(b, c, t), mix(c, d, t));
        let (abc, bcd) = (mix(ab, bc, t), mix(bc, cd, t));
        let m = mix(abc, bcd, t);
        (Curve([a, ab, abc, m], false), Curve([m, bcd, cd, d], false))
    }

    pub fn cmd(&self) -> PathCmd {
        let [_, b, c, d] = self.0;
        if self.1 {
            PathCmd::LineTo(d)
        } else {
            PathCmd::CubicTo(b, c, d)
        }
    }
}

pub(crate) fn mix(a: Point, b: Point, t: f32) -> Point {
    Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

pub(crate) struct Part {
    pub curves: Vec<Curve>,
    pub is_closed: bool,
}

impl Part {
    pub fn cmds(&self) -> impl Iterator<Item = PathCmd> {
        let start = self.curves.first().map(|c| PathCmd::MoveTo(c.0[0]));
        let close = self.is_closed.then_some(PathCmd::Close);
        start
            .into_iter()
            .chain(self.curves.iter().map(Curve::cmd))
            .chain(close)
    }
}

pub(crate) fn parts(path: &[PathCmd]) -> Vec<Part> {
    let mut out: Vec<Part> = Vec::new();
    let mut at = Point::default();
    let mut start = at;
    let mut is_open = false;
    for c in path {
        if !is_open && !matches!(c, PathCmd::MoveTo(_) | PathCmd::Close) {
            start = at;
            is_open = true;
            out.push(Part {
                curves: Vec::new(),
                is_closed: false,
            });
        }
        let curve = match *c {
            PathCmd::MoveTo(p) => {
                (at, start, is_open) = (p, p, true);
                out.push(Part {
                    curves: Vec::new(),
                    is_closed: false,
                });
                continue;
            }
            PathCmd::LineTo(p) => Curve::line(at, p),
            PathCmd::QuadTo(a, p) => {
                let near = 2.0 / 3.0;
                Curve([at, mix(at, a, near), mix(p, a, near), p], false)
            }
            PathCmd::CubicTo(a, b, p) => Curve([at, a, b, p], false),
            PathCmd::Close => {
                if is_open && let Some(part) = out.last_mut() {
                    part.is_closed = true;
                    if at != start {
                        part.curves.push(Curve::line(at, start));
                    }
                }
                at = start;
                is_open = false;
                continue;
            }
        };
        at = curve.0[3];
        if let Some(part) = out.last_mut() {
            part.curves.push(curve);
        }
    }
    out
}

/// The curves as points on them, `error` away from them at most, and how long they are together.
pub(crate) fn flat(curves: &[Curve], error: f32) -> (Vec<Point>, f32) {
    let mut points: Vec<Point> = curves.first().map(|c| c.0[0]).into_iter().collect();
    for c in curves {
        if c.1 {
            points.push(c.0[3]);
            continue;
        }
        // The distance of a curve from its points falls with the square of
        // their number.
        let [a, b, cc, d] = c.0;
        let bend =
            |p: Point, q: Point, r: Point| (p.x - 2.0 * q.x + r.x).hypot(p.y - 2.0 * q.y + r.y);
        let most = bend(a, b, cc).max(bend(b, cc, d));
        let steps = (most * FRAC_1_SQRT_2 / error)
            .sqrt()
            .ceil()
            .clamp(1.0, 256.0) as u32;
        points.extend((1..=steps).map(|i| c.at(i as f32 / steps as f32)));
    }
    let whole = points
        .windows(2)
        .map(|p| (p[1].x - p[0].x).hypot(p[1].y - p[0].y))
        .sum();
    (points, whole)
}
