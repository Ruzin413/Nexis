//! Outlines that become each other.

use ed_render::{PathCmd, Point, Rect};

use super::blend::point;

/// Straight pieces for a curve that has no partner.
const FLAT: usize = 24;
/// Points of one line around a shape, at most.
const MOST: usize = 2000;

pub fn same_steps(a: &[PathCmd], b: &[PathCmd]) -> bool {
    let same =
        |(a, b): (&PathCmd, &PathCmd)| std::mem::discriminant(a) == std::mem::discriminant(b);
    a.len() == b.len() && a.iter().zip(b).all(same)
}

/// Between two steps of one kind.
pub fn between(a: &PathCmd, b: &PathCmd, p: f32) -> PathCmd {
    match (*a, *b) {
        (PathCmd::MoveTo(a), PathCmd::MoveTo(b)) => PathCmd::MoveTo(point(a, b, p)),
        (PathCmd::LineTo(a), PathCmd::LineTo(b)) => PathCmd::LineTo(point(a, b, p)),
        (PathCmd::QuadTo(a, c), PathCmd::QuadTo(b, d)) => {
            PathCmd::QuadTo(point(a, b, p), point(c, d, p))
        }
        (PathCmd::CubicTo(a, c, e), PathCmd::CubicTo(b, d, f)) => {
            PathCmd::CubicTo(point(a, b, p), point(c, d, p), point(e, f, p))
        }
        (a, _) => a,
    }
}

/// An outline in the box `from` as it is in the box `to`.
pub fn reframed(cmds: &[PathCmd], from: Rect, to: Rect) -> Vec<PathCmd> {
    let share = |v: f32, size: f32| if size > 0.0 { v / size } else { 0.0 };
    let at = |p: Point| {
        Point::new(
            to.x + share(p.x - from.x, from.w) * to.w,
            to.y + share(p.y - from.y, from.h) * to.h,
        )
    };
    cmds.iter().map(|c| c.map(at)).collect()
}

/// One line of an outline, as points.
struct Loop {
    points: Vec<Point>,
    closed: bool,
}

impl Loop {
    /// Where each point is on the way along the line, 0 to 1.
    fn shares(&self) -> Vec<f32> {
        let mut far = 0.0;
        let mut all = vec![0.0];
        for w in self.points.windows(2) {
            far += (w[1].x - w[0].x).hypot(w[1].y - w[0].y);
            all.push(far);
        }
        if far > 0.0 {
            all.iter_mut().for_each(|v| *v /= far);
        }
        all
    }

    fn at(&self, shares: &[f32], t: f32) -> Point {
        let last = self.points.len() - 1;
        let i = shares.partition_point(|s| *s <= t).clamp(1, last.max(1));
        let (a, b) = (self.points[i - 1], self.points[i.min(last)]);
        let (from, to) = (shares[i - 1], shares[i.min(last)]);
        let k = if to > from {
            (t - from) / (to - from)
        } else {
            1.0
        };
        point(a, b, k.clamp(0.0, 1.0))
    }

    /// Twice the area, below zero when it goes around to the left.
    fn area(&self) -> f32 {
        let cross = |w: &[Point]| w[0].x * w[1].y - w[1].x * w[0].y;
        self.points.windows(2).map(cross).sum()
    }

    fn middle(&self) -> Point {
        let n = self.points.len() as f32;
        let add = |s: Point, p: &Point| Point::new(s.x + p.x / n, s.y + p.y / n);
        self.points.iter().fold(Point::default(), add)
    }
}

fn loops(cmds: &[PathCmd]) -> Vec<Loop> {
    let mut all: Vec<Loop> = Vec::new();
    for c in cmds {
        if let PathCmd::MoveTo(p) = c {
            all.push(Loop {
                points: vec![*p],
                closed: false,
            });
            continue;
        }
        let Some(now) = all.last_mut() else { continue };
        let from = now.points[now.points.len() - 1];
        let flat = |i: usize| i as f32 / FLAT as f32;
        match *c {
            PathCmd::MoveTo(_) => {}
            PathCmd::LineTo(p) => now.points.push(p),
            PathCmd::QuadTo(a, p) => now.points.extend((1..=FLAT).map(|i| {
                let t = flat(i);
                point(point(from, a, t), point(a, p, t), t)
            })),
            PathCmd::CubicTo(a, b, p) => now.points.extend((1..=FLAT).map(|i| {
                let t = flat(i);
                let (q, r, s) = (point(from, a, t), point(a, b, t), point(b, p, t));
                point(point(q, r, t), point(r, s, t), t)
            })),
            PathCmd::Close => {
                let start = now.points[0];
                if start != from {
                    now.points.push(start);
                }
                now.closed = true;
            }
        }
    }
    all.retain(|l| l.points.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
    all
}

/// Two outlines with the same steps, so that one can become the other: point
/// by point from where each begins.
pub fn matched(a: &[PathCmd], b: &[PathCmd]) -> [Vec<PathCmd>; 2] {
    if same_steps(a, b) {
        return [a.to_vec(), b.to_vec()];
    }
    let (a, b) = (loops(a), loops(b));
    let (mut first, mut second) = (Vec::new(), Vec::new());
    // What there is more of on one side comes out of a point.
    let small = |l: &Loop| Loop {
        points: vec![l.middle(); 2],
        closed: l.closed,
    };
    for n in 0..a.len().max(b.len()) {
        let (mut own, mut other) = (None, None);
        let (x, y) = match (a.get(n), b.get(n)) {
            (Some(x), Some(y)) => (x, y),
            (Some(x), None) => (x, &*other.insert(small(x))),
            (None, Some(y)) => (&*own.insert(small(y)), y),
            (None, None) => break,
        };
        let mut back = None;
        let y = if x.area() * y.area() < 0.0 {
            let mut points = y.points.clone();
            points.reverse();
            &*back.insert(Loop {
                points,
                closed: y.closed,
            })
        } else {
            y
        };
        let (s, t) = (x.shares(), y.shares());
        let mut places: Vec<f32> = s.iter().chain(&t).copied().collect();
        places.sort_by(f32::total_cmp);
        places.dedup_by(|a, b| *a - *b < 1e-4);
        if places.len() > MOST {
            let by = places.len().div_ceil(MOST);
            places = places.into_iter().step_by(by).chain([1.0]).collect();
        }
        for (out, l, shares) in [(&mut first, x, &s), (&mut second, y, &t)] {
            for (i, at) in places.iter().enumerate() {
                let p = l.at(shares, *at);
                out.push(match i {
                    0 => PathCmd::MoveTo(p),
                    _ => PathCmd::LineTo(p),
                });
            }
            if x.closed || y.closed {
                out.push(PathCmd::Close);
            }
        }
    }
    [first, second]
}
