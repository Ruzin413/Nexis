//! Drawing by hand: lines with the pressure of the pen, their outline, and
//! what an eraser and a lasso do to them. In pixels of 1/96 inch.

use std::f32::consts::PI;

use ed_render::{PathCmd, Point, Rect};

/// The pressure of a mouse, and of what has none.
pub const USUAL_PRESSURE: f32 = 0.75;
/// Points this near to the line between others are not kept.
const FINE: f32 = 0.2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InkPoint {
    pub at: Point,
    /// From 0 to 1.
    pub pressure: f32,
}

impl InkPoint {
    pub fn new(x: f32, y: f32) -> InkPoint {
        InkPoint {
            at: Point::new(x, y),
            pressure: USUAL_PRESSURE,
        }
    }

    fn between(self, other: InkPoint, t: f32) -> InkPoint {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        InkPoint {
            at: Point::new(mix(self.at.x, other.at.x), mix(self.at.y, other.at.y)),
            pressure: mix(self.pressure, other.pressure),
        }
    }
}

/// What a line is drawn with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nib {
    /// 0xRRGGBB.
    pub color: u32,
    pub alpha: u8,
    pub width: f32,
    pub height: f32,
    /// A flat tip, upright, as highlighters have it; else a round one.
    pub flat: bool,
    /// Darkens what is below it instead of covering it.
    pub marks: bool,
}

impl Nib {
    pub fn pen(color: u32, width: f32) -> Nib {
        Nib {
            color,
            alpha: 255,
            width,
            height: width,
            flat: false,
            marks: false,
        }
    }

    pub fn highlighter(color: u32, height: f32) -> Nib {
        Nib {
            alpha: 128,
            width: height / 2.0,
            height,
            flat: true,
            marks: true,
            ..Nib::pen(color, height)
        }
    }

    /// Half the width of the line where the pen is pressed so much.
    fn reach(&self, pressure: f32) -> f32 {
        let pressure = if self.flat { USUAL_PRESSURE } else { pressure };
        (self.width / 2.0 * (0.25 + pressure.clamp(0.0, 1.0))).max(0.1)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct InkStroke {
    pub nib: Nib,
    pub points: Vec<InkPoint>,
}

fn far(a: Point, b: Point) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

/// The place on the way from `a` to `b` nearest to `p`, as a part of the way.
fn nearest(p: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let long = dx * dx + dy * dy;
    if long <= f32::EPSILON {
        return 0.0;
    }
    (((p.x - a.x) * dx + (p.y - a.y) * dy) / long).clamp(0.0, 1.0)
}

/// The part of the way from `a` to `b` that is within `r` of `p`.
fn below(p: Point, r: f32, a: Point, b: Point) -> Option<(f32, f32)> {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let (fx, fy) = (a.x - p.x, a.y - p.y);
    let long = dx * dx + dy * dy;
    let half = fx * dx + fy * dy;
    let root = half * half - long * (fx * fx + fy * fy - r * r);
    if long <= f32::EPSILON || root <= 0.0 {
        return None;
    }
    let (from, to) = ((-half - root.sqrt()) / long, (-half + root.sqrt()) / long);
    (from < 1.0 && to > 0.0).then(|| (from.max(0.0), to.min(1.0)))
}

/// The points without those that change nothing one can see.
pub fn thinned(points: &[InkPoint]) -> Vec<InkPoint> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    let last = points.len() - 1;
    (keep[0], keep[last]) = (true, true);
    let mut todo = vec![(0, last)];
    while let Some((from, to)) = todo.pop() {
        let (a, b) = (points[from], points[to]);
        let off = |i: usize| {
            let p = points[i];
            let there = a.between(b, nearest(p.at, a.at, b.at));
            far(p.at, there.at) + (p.pressure - there.pressure).abs()
        };
        let most = (from + 1..to)
            .map(|i| (i, off(i)))
            .max_by(|x, y| x.1.total_cmp(&y.1));
        if let Some((i, by)) = most
            && by > FINE
        {
            keep[i] = true;
            todo.extend([(from, i), (i, to)]);
        }
    }
    let kept = points.iter().zip(keep).filter(|(_, k)| *k);
    kept.map(|(p, _)| *p).collect()
}

/// More points on a smooth way through `points`.
fn smooth(points: &[InkPoint]) -> Vec<InkPoint> {
    let n = points.len();
    if n < 3 {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity(n * 3);
    for i in 0..n - 1 {
        let (a, b) = (points[i], points[i + 1]);
        let before = points[i.saturating_sub(1)];
        let after = points[(i + 2).min(n - 1)];
        out.push(a);
        let steps = (far(a.at, b.at) / 3.0).ceil().clamp(1.0, 12.0) as usize;
        let way = |p: f32, a: f32, b: f32, q: f32, t: f32| {
            let (c, d) = ((b - p) / 2.0, (q - a) / 2.0);
            let (t2, t3) = (t * t, t * t * t);
            a * (2.0 * t3 - 3.0 * t2 + 1.0)
                + c * (t3 - 2.0 * t2 + t)
                + b * (3.0 * t2 - 2.0 * t3)
                + d * (t3 - t2)
        };
        for s in 1..steps {
            let t = s as f32 / steps as f32;
            let at = Point::new(
                way(before.at.x, a.at.x, b.at.x, after.at.x, t),
                way(before.at.y, a.at.y, b.at.y, after.at.y, t),
            );
            let pressure = a.between(b, t).pressure;
            out.push(InkPoint { at, pressure });
        }
    }
    out.push(points[n - 1]);
    out
}

fn ring(points: impl IntoIterator<Item = Point>, out: &mut Vec<PathCmd>) {
    let mut points = points.into_iter();
    let Some(first) = points.next() else {
        return;
    };
    out.push(PathCmd::MoveTo(first));
    out.extend(points.map(PathCmd::LineTo));
    out.push(PathCmd::Close);
}

/// Points on a circle from one angle, clockwise on the screen.
fn arc(center: Point, r: f32, from: f32, through: f32) -> impl Iterator<Item = Point> {
    let steps = ((through / 0.35 * (r / 4.0).sqrt().clamp(0.7, 2.0)).ceil() as usize).max(4);
    (0..=steps).map(move |i| {
        let a = from + through * i as f32 / steps as f32;
        Point::new(center.x + r * a.cos(), center.y + r * a.sin())
    })
}

/// The corners around all points, clockwise on the screen.
fn hull(mut points: Vec<Point>) -> Vec<Point> {
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    points.dedup();
    if points.len() < 3 {
        return points;
    }
    let turn = |a: Point, b: Point, c: Point| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let half = |points: &mut dyn Iterator<Item = Point>| {
        let mut side: Vec<Point> = Vec::new();
        for p in points {
            while side.len() > 1 && turn(side[side.len() - 2], side[side.len() - 1], p) <= 0.0 {
                side.pop();
            }
            side.push(p);
        }
        side.pop();
        side
    };
    let mut all = half(&mut points.iter().copied());
    all.extend(half(&mut points.iter().rev().copied()));
    all
}

impl InkStroke {
    /// The outline of the line, to be filled with the non-zero rule.
    pub fn outline(&self) -> Vec<PathCmd> {
        let points = smooth(&self.points);
        if self.nib.flat {
            return self.swept(&points);
        }
        let mut out = Vec::new();
        let mut way: Vec<InkPoint> = Vec::with_capacity(points.len());
        for p in points {
            if way.last().is_none_or(|q| far(q.at, p.at) > 0.05) {
                way.push(p);
            }
        }
        let radius = |p: &InkPoint| self.nib.reach(p.pressure);
        let (Some(first), Some(last)) = (way.first(), way.last()) else {
            return out;
        };
        if way.len() == 1 {
            ring(arc(first.at, radius(first), 0.0, 2.0 * PI), &mut out);
            return out;
        }
        let angle = |a: &InkPoint, b: &InkPoint| (b.at.y - a.at.y).atan2(b.at.x - a.at.x);
        let ways: Vec<f32> = way.windows(2).map(|w| angle(&w[0], &w[1])).collect();
        let mut left = Vec::with_capacity(way.len());
        let mut right = Vec::with_capacity(way.len());
        for (i, p) in way.iter().enumerate() {
            let comes = ways[i.saturating_sub(1)];
            let goes = ways[i.min(ways.len() - 1)];
            let mut turn = goes - comes;
            if turn > PI {
                turn -= 2.0 * PI;
            } else if turn < -PI {
                turn += 2.0 * PI;
            }
            let (r, side) = (radius(p), comes + turn / 2.0 - PI / 2.0);
            if turn.abs() > 0.6 {
                ring(arc(p.at, r, 0.0, 2.0 * PI), &mut out);
            }
            let (sin, cos) = side.sin_cos();
            left.push(Point::new(p.at.x + r * cos, p.at.y + r * sin));
            right.push(Point::new(p.at.x - r * cos, p.at.y - r * sin));
        }
        let end = arc(last.at, radius(last), ways[ways.len() - 1] - PI / 2.0, PI);
        let start = arc(first.at, radius(first), ways[0] + PI / 2.0, PI);
        let sides = left.into_iter().chain(end);
        let sides = sides.chain(right.into_iter().rev()).chain(start);
        ring(sides, &mut out);
        out
    }

    /// What a flat tip covers.
    fn swept(&self, points: &[InkPoint]) -> Vec<PathCmd> {
        let (w, h) = (self.nib.width / 2.0, self.nib.height / 2.0);
        let tip = |p: &InkPoint| {
            [(-w, -h), (w, -h), (w, h), (-w, h)].map(|(x, y)| Point::new(p.at.x + x, p.at.y + y))
        };
        let mut out = Vec::new();
        if let [one] = points {
            ring(hull(tip(one).to_vec()), &mut out);
        }
        for two in points.windows(2) {
            let corners = tip(&two[0]).into_iter().chain(tip(&two[1]));
            ring(hull(corners.collect()), &mut out);
        }
        out
    }

    /// The room that the line takes, with its width.
    pub fn bounds(&self) -> Option<Rect> {
        let mut edges: Option<[f32; 4]> = None;
        for p in &self.points {
            let (w, h) = match self.nib.flat {
                true => (self.nib.width / 2.0, self.nib.height / 2.0),
                false => (self.nib.reach(p.pressure), self.nib.reach(p.pressure)),
            };
            let own = [p.at.x - w, p.at.y - h, p.at.x + w, p.at.y + h];
            edges = Some(match edges {
                None => own,
                Some(e) => [
                    e[0].min(own[0]),
                    e[1].min(own[1]),
                    e[2].max(own[2]),
                    e[3].max(own[3]),
                ],
            });
        }
        edges.map(|e| Rect::new(e[0], e[1], e[2] - e[0], e[3] - e[1]))
    }

    /// Whether a round eraser touches the line.
    pub fn touches(&self, p: Point, eraser: f32) -> bool {
        let near = |q: InkPoint| {
            let own = match self.nib.flat {
                true => self.nib.width.max(self.nib.height) / 2.0,
                false => self.nib.reach(q.pressure),
            };
            far(p, q.at) < eraser + own
        };
        match &self.points[..] {
            [one] => near(*one),
            all => all.windows(2).any(|w| {
                let t = nearest(p, w[0].at, w[1].at);
                near(w[0].between(w[1], t))
            }),
        }
    }

    /// What is left after a round eraser took what is below it; `None` when
    /// it touched nothing.
    pub fn rubbed(&self, p: Point, eraser: f32) -> Option<Vec<InkStroke>> {
        if !self.touches(p, eraser) {
            return None;
        }
        if self.points.len() < 2 {
            return Some(Vec::new());
        }
        let mut left: Vec<Vec<InkPoint>> = Vec::new();
        // Whether the last of them reaches the point where the next begins.
        let mut goes_on = false;
        for w in self.points.windows(2) {
            let (a, b) = (w[0], w[1]);
            let r = eraser + self.nib.reach(a.pressure.max(b.pressure));
            let (from, to) = below(p, r, a.at, b.at).unwrap_or((1.0, 1.0));
            if from > 0.0 {
                let end = a.between(b, from);
                match left.last_mut() {
                    Some(now) if goes_on => now.push(end),
                    _ => left.push(vec![a, end]),
                }
            }
            if to < 1.0 {
                left.push(vec![a.between(b, to), b]);
            }
            goes_on = from >= 1.0 || to < 1.0;
        }
        let nib = self.nib;
        let rest = left.into_iter();
        Some(rest.map(|points| InkStroke { nib, points }).collect())
    }

    /// Whether most of the line lies in the loop drawn around it.
    pub fn is_in(&self, lasso: &[Point]) -> bool {
        let count = self.points.iter().filter(|p| inside(p.at, lasso)).count();
        count * 2 > self.points.len()
    }

    pub fn moved(&self, f: impl Fn(Point) -> Point) -> InkStroke {
        let points = self.points.iter().map(|p| InkPoint {
            at: f(p.at),
            pressure: p.pressure,
        });
        InkStroke {
            nib: self.nib,
            points: points.collect(),
        }
    }
}

fn inside(p: Point, lasso: &[Point]) -> bool {
    let ends = lasso.iter().zip(lasso.iter().cycle().skip(1));
    let crossed = ends.filter(|(a, b)| {
        (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x
    });
    crossed.count() % 2 == 1
}

/// The room of several lines.
pub fn ink_bounds(strokes: &[InkStroke]) -> Option<Rect> {
    let all = strokes.iter().filter_map(InkStroke::bounds);
    all.reduce(|a, b| {
        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
        let (right, bottom) = ((a.x + a.w).max(b.x + b.w), (a.y + a.h).max(b.y + b.h));
        Rect::new(x, y, right - x, bottom - y)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(points: &[(f32, f32)]) -> InkStroke {
        InkStroke {
            nib: Nib::pen(0, 4.0),
            points: points.iter().map(|p| InkPoint::new(p.0, p.1)).collect(),
        }
    }

    /// The area of an outline, by the corners of its rings.
    fn area(cmds: &[PathCmd]) -> f32 {
        let (mut sum, mut first, mut last) = (0.0, Point::new(0.0, 0.0), Point::new(0.0, 0.0));
        for c in cmds {
            match *c {
                PathCmd::MoveTo(p) => (first, last) = (p, p),
                PathCmd::LineTo(p) => {
                    sum += last.x * p.y - p.x * last.y;
                    last = p;
                }
                PathCmd::Close => sum += last.x * first.y - first.x * last.y,
                _ => unreachable!(),
            }
        }
        sum / 2.0
    }

    #[test]
    fn a_line_is_as_wide_as_the_pen_with_round_ends() {
        let s = line(&[(10.0, 10.0), (110.0, 10.0)]);
        let b = ed_render::path_bounds(&s.outline()).unwrap();
        assert!(
            (b.x - 8.0).abs() < 0.1 && (b.w - 104.0).abs() < 0.2,
            "{b:?}"
        );
        assert!(
            (b.y - 8.0).abs() < 0.01 && (b.h - 4.0).abs() < 0.02,
            "{b:?}"
        );
        // 100 by 4, and a circle of 2.
        assert!((area(&s.outline()) - (400.0 + PI * 4.0)).abs() < 0.6);
        assert_eq!(s.bounds(), Some(Rect::new(8.0, 8.0, 104.0, 4.0)));
        // A point is a dot.
        let dot = line(&[(10.0, 10.0)]).outline();
        assert!((area(&dot) - PI * 4.0).abs() < 0.5);
    }

    #[test]
    fn pressure_makes_it_wider() {
        let mut s = line(&[(0.0, 0.0), (100.0, 0.0)]);
        s.points[1].pressure = 1.0;
        s.points[0].pressure = 0.25;
        let b = ed_render::path_bounds(&s.outline()).unwrap();
        // From half to five quarters of the width.
        assert!(
            (b.x + 1.0).abs() < 0.05 && (b.h - 5.0).abs() < 0.05,
            "{b:?}"
        );
    }

    #[test]
    fn a_highlighter_has_a_flat_tip() {
        let mut s = line(&[(0.0, 0.0), (50.0, 0.0)]);
        s.nib = Nib::highlighter(0xFF_FF00, 20.0);
        let b = ed_render::path_bounds(&s.outline()).unwrap();
        assert_eq!((b.x, b.y, b.w, b.h), (-5.0, -10.0, 60.0, 20.0));
        assert!((area(&s.outline()) - 1200.0).abs() < 0.1);
    }

    #[test]
    fn points_on_a_straight_line_are_left_out() {
        let points: Vec<_> = (0..=100).map(|x| InkPoint::new(x as f32, 0.0)).collect();
        assert_eq!(thinned(&points), [points[0], points[100]]);
        let mut corner = points.clone();
        corner.extend((1..=100).map(|y| InkPoint::new(100.0, y as f32)));
        assert_eq!(thinned(&corner), [corner[0], corner[100], corner[200]]);
    }

    #[test]
    fn an_eraser_takes_the_line_or_what_is_below_it() {
        let s = line(&[(0.0, 0.0), (50.0, 0.0), (100.0, 0.0)]);
        assert!(s.touches(Point::new(20.0, 5.0), 4.0));
        assert!(!s.touches(Point::new(20.0, 7.0), 4.0));
        assert_eq!(s.rubbed(Point::new(20.0, 7.0), 4.0), None);
        // 4 and half the pen at both sides.
        let left = s.rubbed(Point::new(20.0, 0.0), 4.0).unwrap();
        let ways: Vec<Vec<f32>> = left
            .iter()
            .map(|s| s.points.iter().map(|p| p.at.x.round()).collect())
            .collect();
        assert_eq!(ways, [vec![0.0, 14.0], vec![26.0, 50.0, 100.0]]);
        let left = s.rubbed(Point::new(50.0, 0.0), 4.0).unwrap();
        assert_eq!(left.len(), 2);
        let left = s.rubbed(Point::new(0.0, 0.0), 4.0).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(s.rubbed(Point::new(50.0, 0.0), 60.0).unwrap(), []);
    }

    #[test]
    fn a_lasso_takes_what_is_mostly_in_it() {
        let s = line(&[(0.0, 0.0), (10.0, 0.0), (20.0, 0.0)]);
        let loop_to =
            |x: f32| [(-5.0, -5.0), (x, -5.0), (x, 5.0), (-5.0, 5.0)].map(|p| Point::new(p.0, p.1));
        assert!(s.is_in(&loop_to(15.0)));
        assert!(!s.is_in(&loop_to(5.0)));
    }
}
