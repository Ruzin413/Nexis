//! Outlines: flattening, stroking, dashes, clipping and fill rules.
//!
//! The display list fills with the non-zero rule only and knows neither
//! dashes, caps, joins nor clipping by a shape, so all of these become plain
//! outlines here.

use crate::document::Rect;
use crate::matrix::{Matrix, Point, apply};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    /// Starts a subpath; there is one at the start and after each `Close`.
    Move(Point),
    Line(Point),
    Quad(Point, Point),
    Cubic(Point, Point, Point),
    Close,
}

impl Seg {
    pub fn map(self, m: Matrix) -> Seg {
        let at = |p: Point| apply(m, p[0], p[1]);
        match self {
            Seg::Move(p) => Seg::Move(at(p)),
            Seg::Line(p) => Seg::Line(at(p)),
            Seg::Quad(a, p) => Seg::Quad(at(a), at(p)),
            Seg::Cubic(a, b, p) => Seg::Cubic(at(a), at(b), at(p)),
            Seg::Close => Seg::Close,
        }
    }

    pub fn is_finite(&self) -> bool {
        let (points, count) = self.points();
        points[..count].iter().flatten().all(|v| v.is_finite())
    }

    /// The control points and the end point.
    fn points(&self) -> ([Point; 3], usize) {
        match *self {
            Seg::Move(p) | Seg::Line(p) => ([p; 3], 1),
            Seg::Quad(a, p) => ([a, p, p], 2),
            Seg::Cubic(a, b, p) => ([a, b, p], 3),
            Seg::Close => ([[0.0; 2]; 3], 0),
        }
    }
}

/// A flattened subpath.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contour {
    pub points: Vec<Point>,
    pub closed: bool,
}

pub type Polygon = Vec<Point>;

const EMPTY: Rect = Rect {
    x0: f64::INFINITY,
    y0: f64::INFINITY,
    x1: f64::NEG_INFINITY,
    y1: f64::NEG_INFINITY,
};

fn include(rect: &mut Rect, p: Point) {
    rect.x0 = rect.x0.min(p[0]);
    rect.y0 = rect.y0.min(p[1]);
    rect.x1 = rect.x1.max(p[0]);
    rect.y1 = rect.y1.max(p[1]);
}

/// A box around the path, by its control points.
pub fn bounds(path: &[Seg]) -> Rect {
    let mut rect = EMPTY;
    for seg in path {
        let (points, count) = seg.points();
        points[..count].iter().for_each(|&p| include(&mut rect, p));
    }
    rect
}

pub fn polygon_bounds(points: &[Point]) -> Rect {
    let mut rect = EMPTY;
    points.iter().for_each(|&p| include(&mut rect, p));
    rect
}

pub fn contains(outer: &Rect, inner: &Rect) -> bool {
    outer.x0 <= inner.x0 && outer.y0 <= inner.y0 && outer.x1 >= inner.x1 && outer.y1 >= inner.y1
}

fn apart(a: &Rect, b: &Rect) -> bool {
    a.x1 < b.x0 || b.x1 < a.x0 || a.y1 < b.y0 || b.y1 < a.y0
}

/// The subpaths of a path.
fn subpaths(path: &[Seg]) -> impl Iterator<Item = &[Seg]> {
    let mut rest = path;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let next = rest[1..].iter().position(|seg| matches!(seg, Seg::Move(_)));
        let (subpath, tail) = rest.split_at(next.map_or(rest.len(), |index| index + 1));
        rest = tail;
        Some(subpath)
    })
}

/// Turns curves into lines that stay within `tolerance` of them.
pub fn flatten(path: &[Seg], tolerance: f64) -> Vec<Contour> {
    let mut contours: Vec<Contour> = Vec::new();
    let mut current = Contour::default();
    let bend =
        |a: Point, b: Point, c: Point| (a[0] - 2.0 * b[0] + c[0]).hypot(a[1] - 2.0 * b[1] + c[1]);
    let steps = |error: f64| ((error / tolerance).sqrt().ceil()).clamp(1.0, 256.0) as usize;
    for seg in path {
        let last = current.points.last().copied();
        match *seg {
            Seg::Move(p) => {
                contours.push(std::mem::take(&mut current));
                current.points.push(p);
            }
            Seg::Line(p) => current.points.push(p),
            Seg::Quad(a, p) => {
                let from = last.unwrap_or(a);
                let count = steps(bend(from, a, p) / 4.0);
                for step in 1..count {
                    let t = step as f64 / count as f64;
                    let u = 1.0 - t;
                    let at = |i: usize| u * u * from[i] + 2.0 * u * t * a[i] + t * t * p[i];
                    current.points.push([at(0), at(1)]);
                }
                current.points.push(p);
            }
            Seg::Cubic(a, b, p) => {
                let from = last.unwrap_or(a);
                let count = steps(bend(from, a, b).max(bend(a, b, p)) * 0.75);
                for step in 1..count {
                    let t = step as f64 / count as f64;
                    let u = 1.0 - t;
                    let at = |i: usize| {
                        u * u * u * from[i]
                            + 3.0 * u * u * t * a[i]
                            + 3.0 * u * t * t * b[i]
                            + t * t * t * p[i]
                    };
                    current.points.push([at(0), at(1)]);
                }
                current.points.push(p);
            }
            Seg::Close => {
                current.closed = true;
                contours.push(std::mem::take(&mut current));
            }
        }
    }
    contours.push(current);
    contours.retain(|contour| !contour.points.is_empty());
    contours
}

pub fn polygons(path: &[Seg], tolerance: f64) -> Vec<Polygon> {
    let contours = flatten(path, tolerance).into_iter();
    let polygons = contours.map(|contour| contour.points);
    polygons.filter(|points| points.len() > 2).collect()
}

pub fn from_polygons(polygons: &[Polygon]) -> Vec<Seg> {
    let mut path = Vec::with_capacity(polygons.iter().map(|p| p.len() + 1).sum());
    for polygon in polygons.iter().filter(|p| p.len() > 2) {
        path.push(Seg::Move(polygon[0]));
        path.extend(polygon[1..].iter().map(|&p| Seg::Line(p)));
        path.push(Seg::Close);
    }
    path
}

pub fn rect_path(r: &Rect) -> [Seg; 5] {
    [
        Seg::Move([r.x0, r.y0]),
        Seg::Line([r.x1, r.y0]),
        Seg::Line([r.x1, r.y1]),
        Seg::Line([r.x0, r.y1]),
        Seg::Close,
    ]
}

/// The rectangle a path describes, when it is one with upright sides.
pub fn as_rect(path: &[Seg]) -> Option<Rect> {
    let path = match path {
        [head @ .., Seg::Close] => head,
        _ => path,
    };
    let mut points = [[0.0; 2]; 5];
    if !(4..=5).contains(&path.len()) {
        return None;
    }
    for (index, seg) in path.iter().enumerate() {
        points[index] = match (index, *seg) {
            (0, Seg::Move(p)) => p,
            (1.., Seg::Line(p)) => p,
            _ => return None,
        };
    }
    let near = |a: f64, b: f64| (a - b).abs() < 1e-3;
    if path.len() == 5 && !(0..2).all(|i| near(points[4][i], points[0][i])) {
        return None;
    }
    let [a, b, c, d, _] = points;
    let across = near(a[1], b[1]) && near(b[0], c[0]) && near(c[1], d[1]) && near(d[0], a[0]);
    let down = near(a[0], b[0]) && near(b[1], c[1]) && near(c[0], d[0]) && near(d[1], a[1]);
    (across || down).then(|| polygon_bounds(&points[..4]))
}

// ---------------------------------------------------------------------------
// Strokes

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    Butt,
    Round,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    Miter,
    Round,
    Bevel,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pen {
    pub width: f64,
    pub cap: Cap,
    pub join: Join,
    pub miter_limit: f64,
}

/// Cuts contours into dashes. `None` when there would be more than `limit`.
pub fn dash(
    contours: &[Contour],
    pattern: &[f64],
    phase: f64,
    limit: usize,
) -> Option<Vec<Contour>> {
    let total: f64 = pattern.iter().sum();
    if pattern.iter().any(|v| *v < 0.0) || !total.is_finite() || total <= 0.0 {
        return None;
    }
    let length_of = |a: Point, b: Point| (b[0] - a[0]).hypot(b[1] - a[1]);
    let mut out: Vec<Contour> = Vec::new();
    // An odd pattern swaps dashes and gaps each time around.
    let period = if pattern.len() % 2 == 1 {
        total * 2.0
    } else {
        total
    };
    for contour in contours {
        let mut points = contour.points.clone();
        if contour.closed {
            points.push(*points.first()?);
        }
        let length: f64 = points.windows(2).map(|w| length_of(w[0], w[1])).sum();
        let count = length / period * pattern.len() as f64 * 2.0;
        if count.is_nan() || count >= limit.saturating_sub(out.len()) as f64 {
            return None;
        }
        let mut index = 0;
        let mut left = phase.rem_euclid(period);
        while left >= pattern[index % pattern.len()] {
            left -= pattern[index % pattern.len()];
            index += 1;
            if index > pattern.len() * 2 {
                break;
            }
        }
        let mut left = (pattern[index % pattern.len()] - left).max(0.0);
        let first_on = index % 2 == 0;
        let first_out = out.len();
        let mut current = Contour::default();
        if first_on {
            current.points.push(points[0]);
        }
        for pair in points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let segment = length_of(a, b);
            let mut done = 0.0;
            while segment - done > left {
                done += left;
                let t = done / segment;
                let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                current.points.push(p);
                if index % 2 == 0 {
                    out.push(std::mem::take(&mut current));
                } else {
                    current.points = vec![p];
                }
                index += 1;
                left = pattern[index % pattern.len()];
            }
            left -= segment - done;
            if index % 2 == 0 {
                current.points.push(b);
            }
        }
        if index % 2 == 0 {
            // The dash across the start of a closed subpath is one dash.
            if contour.closed && first_on && out.len() > first_out {
                current.points.append(&mut out[first_out].points);
                out[first_out] = current;
            } else {
                out.push(current);
            }
        }
    }
    Some(out)
}

fn arc(out: &mut Polygon, center: Point, from: Point, angle: f64, step: f64) {
    let count = (angle.abs() / step).ceil().clamp(1.0, 256.0);
    for index in 1..count as usize {
        let (sin, cos) = (angle * index as f64 / count).sin_cos();
        out.push([
            center[0] + from[0] * cos - from[1] * sin,
            center[1] + from[0] * sin + from[1] * cos,
        ]);
    }
}

/// The outline of stroked contours, for the non-zero rule.
pub fn stroke(contours: &[Contour], pen: &Pen, tolerance: f64) -> Vec<Polygon> {
    let half = pen.width / 2.0;
    let step = 2.0 * (1.0 - (tolerance / half).min(0.5)).acos();
    let mut out = Vec::new();
    let mut points: Vec<Point> = Vec::new();
    for contour in contours {
        points.clear();
        for &p in &contour.points {
            if points.last() != Some(&p) {
                points.push(p);
            }
        }
        if contour.closed && points.len() > 1 && points.first() == points.last() {
            points.pop();
        }
        if points.len() < 2 {
            let Some(&p) = points.first() else { continue };
            dot(&mut out, p, half, pen.cap, step);
            continue;
        }
        let mut outline = Polygon::new();
        if contour.closed && points.len() > 2 {
            side(&mut outline, &points, true, pen, half, step);
            out.push(std::mem::take(&mut outline));
            points.reverse();
            side(&mut outline, &points, true, pen, half, step);
        } else {
            if contour.closed {
                points.push(points[0]);
            }
            side(&mut outline, &points, false, pen, half, step);
            cap(&mut outline, &points, pen.cap, half, step);
            points.reverse();
            side(&mut outline, &points, false, pen, half, step);
            cap(&mut outline, &points, pen.cap, half, step);
        }
        out.push(outline);
    }
    out
}

fn dot(out: &mut Vec<Polygon>, p: Point, half: f64, cap: Cap, step: f64) {
    match cap {
        Cap::Butt => {}
        Cap::Round => {
            let mut circle = vec![[p[0] + half, p[1]]];
            arc(&mut circle, p, [half, 0.0], std::f64::consts::TAU, step);
            out.push(circle);
        }
        Cap::Square => out.push(vec![
            [p[0] - half, p[1] - half],
            [p[0] + half, p[1] - half],
            [p[0] + half, p[1] + half],
            [p[0] - half, p[1] + half],
        ]),
    }
}

/// The direction from `a` to `b`, `half` long.
fn direction(a: Point, b: Point, half: f64) -> Point {
    let (x, y) = (b[0] - a[0], b[1] - a[1]);
    let length = x.hypot(y);
    [x / length * half, y / length * half]
}

/// The offset line along one side of the points.
fn side(out: &mut Polygon, points: &[Point], closed: bool, pen: &Pen, half: f64, step: f64) {
    let count = points.len();
    let segments = if closed { count } else { count - 1 };
    for index in 0..segments {
        let (a, b) = (points[index], points[(index + 1) % count]);
        let d = direction(a, b, half);
        let n = [d[1], -d[0]];
        out.push([a[0] + n[0], a[1] + n[1]]);
        out.push([b[0] + n[0], b[1] + n[1]]);
        if index + 1 < segments || closed {
            let next = direction(b, points[(index + 2) % count], half);
            join(out, b, d, next, pen, half, step);
        }
    }
}

fn join(out: &mut Polygon, p: Point, d1: Point, d2: Point, pen: &Pen, half: f64, step: f64) {
    let square = half * half;
    let cross = (d1[0] * d2[1] - d1[1] * d2[0]) / square;
    let dot = (d1[0] * d2[0] + d1[1] * d2[1]) / square;
    if dot > 0.9999 {
        return;
    }
    if cross < 0.0 {
        // The inner side of the corner.
        out.push(p);
        return;
    }
    let (n1, n2) = ([d1[1], -d1[0]], [d2[1], -d2[0]]);
    // Gentle corners are mostly those of flattened curves.
    let gentle = dot > 0.95;
    if pen.join == Join::Round && !gentle {
        arc(out, p, n1, cross.atan2(dot).abs(), step);
    } else if pen.join == Join::Miter || gentle {
        // The miter is 1 / cos(half the turn) times as long as the width.
        let cos_square = (1.0 + dot) / 2.0;
        if gentle || cos_square * pen.miter_limit * pen.miter_limit >= 1.0 {
            let k = 0.5 / cos_square;
            out.push([p[0] + (n1[0] + n2[0]) * k, p[1] + (n1[1] + n2[1]) * k]);
        }
    }
}

/// The cap at the end of the points.
fn cap(out: &mut Polygon, points: &[Point], cap: Cap, half: f64, step: f64) {
    let (a, p) = (points[points.len() - 2], points[points.len() - 1]);
    let d = direction(a, p, half);
    let n = [d[1], -d[0]];
    match cap {
        Cap::Butt => {}
        Cap::Round => arc(out, p, n, std::f64::consts::PI, step),
        Cap::Square => {
            out.push([p[0] + n[0] + d[0], p[1] + n[1] + d[1]]);
            out.push([p[0] - n[0] + d[0], p[1] - n[1] + d[1]]);
        }
    }
}

/// Whether a stroke with butt caps and miter joins up to a limit of 4, which
/// is what the display list draws, looks the same as this pen's.
pub fn is_plain_stroke(path: &[Seg], pen: &Pen) -> bool {
    subpaths(path).all(|subpath| {
        let closed = matches!(subpath.last(), Some(Seg::Close));
        if !closed && pen.cap != Cap::Butt {
            return false;
        }
        // The corners of the control polygon where segments meet.
        let mut last: Option<(Point, Point)> = None;
        let mut first = None;
        let mut start = None;
        let mut at: Option<Point> = None;
        let corner = |from: Point, to: Point, last: Option<(Point, Point)>| {
            let Some((a, b)) = last else { return true };
            let (d1, d2) = (direction(a, b, 1.0), direction(from, to, 1.0));
            let dot = d1[0] * d2[0] + d1[1] * d2[1];
            let cos_square = (1.0 + dot) / 2.0;
            let limit = pen.miter_limit.min(4.0);
            dot > 0.999 || (pen.join == Join::Miter && cos_square * limit * limit >= 1.0)
        };
        for seg in subpath {
            let (points, count) = seg.points();
            let points = &points[..count];
            let points = match seg {
                Seg::Move(p) => {
                    start = Some(*p);
                    at = Some(*p);
                    continue;
                }
                Seg::Close => start.as_slice(),
                _ => points,
            };
            let mut inside = false;
            for &p in points {
                let Some(from) = at.filter(|from| *from != p) else {
                    continue;
                };
                // Between control points there is no corner.
                if !inside && !corner(from, p, last) {
                    return false;
                }
                inside = true;
                first = first.or(Some((from, p)));
                last = Some((from, p));
                at = Some(p);
            }
        }
        match first {
            Some((a, b)) if closed => corner(a, b, last),
            Some(_) => true,
            // A dot.
            None => false,
        }
    })
}

// ---------------------------------------------------------------------------
// Clipping

/// The visible area: `rect` and, inside it, `shape`.
#[derive(Clone, Debug)]
pub struct Clip {
    pub rect: Rect,
    pub shape: Option<std::sync::Arc<Shape>>,
}

/// Polygons for the non-zero rule.
#[derive(Debug)]
pub struct Shape {
    pub polygons: Vec<Polygon>,
    convex: bool,
}

const NOWHERE: Rect = Rect {
    x0: 0.0,
    y0: 0.0,
    x1: 0.0,
    y1: 0.0,
};

impl Clip {
    pub fn is_empty(&self) -> bool {
        self.rect.width() <= 0.0 || self.rect.height() <= 0.0
    }

    pub fn is_outside(&self, rect: &Rect) -> bool {
        self.is_empty() || apart(&self.rect, rect)
    }

    /// Narrows the area to the inside of a path.
    pub fn intersect(&mut self, path: &[Seg], even_odd: bool, tolerance: f64, work: &mut usize) {
        if let Some(rect) = as_rect(path) {
            self.rect = self.rect.intersection(&rect).unwrap_or(NOWHERE);
            return;
        }
        let path = if even_odd {
            to_non_zero(path, tolerance, work)
        } else {
            path.to_vec()
        };
        let polygons = self.cut(&path, tolerance, work);
        let mut rect = EMPTY;
        polygons
            .iter()
            .flatten()
            .for_each(|&p| include(&mut rect, p));
        self.rect = self.rect.intersection(&rect).unwrap_or(NOWHERE);
        self.shape = Some(std::sync::Arc::new(Shape {
            convex: matches!(polygons.as_slice(), [only] if is_convex(only)),
            polygons,
        }));
    }

    /// The part of a path (non-zero rule) inside this area, or `None` when it
    /// is all inside.
    pub fn apply(&self, path: &[Seg], tolerance: f64, work: &mut usize) -> Option<Vec<Seg>> {
        if self.shape.is_none() && contains(&self.rect, &bounds(path)) {
            return None;
        }
        if self.shape.is_none() {
            // Subpaths inside keep their curves.
            let mut out = Vec::new();
            for subpath in subpaths(path) {
                let bounds = bounds(subpath);
                if contains(&self.rect, &bounds) {
                    out.extend_from_slice(subpath);
                } else if !apart(&self.rect, &bounds) {
                    let polygons = cut_rect(polygons(subpath, tolerance), &self.rect);
                    out.extend(from_polygons(&polygons));
                }
            }
            return Some(out);
        }
        Some(from_polygons(&self.cut(path, tolerance, work)))
    }

    fn cut(&self, path: &[Seg], tolerance: f64, work: &mut usize) -> Vec<Polygon> {
        let polygons = cut_rect(polygons(path, tolerance), &self.rect);
        match &self.shape {
            None => polygons,
            Some(shape) if shape.convex => cut_convex(polygons, &shape.polygons[0], work),
            Some(shape) => {
                combine(&polygons, false, Some(&shape.polygons), work).unwrap_or(polygons)
            }
        }
    }
}

fn cut_half(polygon: &[Point], distance: impl Fn(Point) -> f64) -> Polygon {
    let mut out = Polygon::with_capacity(polygon.len() + 4);
    let Some(&last) = polygon.last() else {
        return out;
    };
    let (mut a, mut da) = (last, distance(last));
    for &b in polygon {
        let db = distance(b);
        if (da < 0.0) != (db < 0.0) {
            let t = da / (da - db);
            out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        }
        if db >= 0.0 {
            out.push(b);
        }
        (a, da) = (b, db);
    }
    out
}

fn cut_rect(polygons: Vec<Polygon>, rect: &Rect) -> Vec<Polygon> {
    let cut = polygons.into_iter().map(|polygon| {
        let bounds = polygon_bounds(&polygon);
        if contains(rect, &bounds) {
            return polygon;
        }
        if apart(rect, &bounds) {
            return Polygon::new();
        }
        let polygon = cut_half(&polygon, |p| p[0] - rect.x0);
        let polygon = cut_half(&polygon, |p| rect.x1 - p[0]);
        let polygon = cut_half(&polygon, |p| p[1] - rect.y0);
        cut_half(&polygon, |p| rect.y1 - p[1])
    });
    cut.filter(|polygon| polygon.len() > 2).collect()
}

fn cut_convex(polygons: Vec<Polygon>, clip: &[Point], work: &mut usize) -> Vec<Polygon> {
    let sign = area(clip).signum();
    let cut = polygons.into_iter().map(|mut polygon| {
        for (index, &a) in clip.iter().enumerate() {
            let b = clip[(index + 1) % clip.len()];
            *work = work.saturating_sub(polygon.len());
            polygon = cut_half(&polygon, |p| {
                sign * ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]))
            });
            if polygon.is_empty() {
                break;
            }
        }
        polygon
    });
    cut.filter(|polygon| polygon.len() > 2).collect()
}

/// Twice the signed area.
fn area(polygon: &[Point]) -> f64 {
    let next = polygon.iter().cycle().skip(1);
    let sum = polygon.iter().zip(next);
    sum.map(|(a, b)| a[0] * b[1] - a[1] * b[0]).sum()
}

fn is_convex(polygon: &[Point]) -> bool {
    let count = polygon.len();
    if !(3..=256).contains(&count) {
        return false;
    }
    let sign = area(polygon).signum();
    let mut turned = 0.0;
    for index in 0..count {
        let (a, b, c) = (
            polygon[index],
            polygon[(index + 1) % count],
            polygon[(index + 2) % count],
        );
        let (x1, y1) = (b[0] - a[0], b[1] - a[1]);
        let (x2, y2) = (c[0] - b[0], c[1] - b[1]);
        let (cross, dot) = (x1 * y2 - y1 * x2, x1 * x2 + y1 * y2);
        if cross * sign < -1e-9 {
            return false;
        }
        turned += cross.atan2(dot).abs();
    }
    // A star turns the same way all around, but more than once.
    turned < std::f64::consts::TAU + 0.1
}

/// A path that the non-zero rule fills as the even-odd rule fills `path`.
pub fn to_non_zero(path: &[Seg], tolerance: f64, work: &mut usize) -> Vec<Seg> {
    let parts: Vec<&[Seg]> = subpaths(path).collect();
    let flat: Vec<Polygon> = parts
        .iter()
        .map(|part| {
            let mut points = polygons(part, tolerance).pop().unwrap_or_default();
            points.dedup();
            while points.len() > 1 && points.first() == points.last() {
                points.pop();
            }
            points
        })
        .collect();
    if let Some(turned) = turn_nested(&parts, &flat, work) {
        return turned;
    }
    match combine(&flat, true, None, work) {
        Some(polygons) => from_polygons(&polygons),
        None => path.to_vec(),
    }
}

/// Subpaths that do not touch need only the right directions: those inside
/// an odd number of others are holes.
fn turn_nested(parts: &[&[Seg]], flat: &[Polygon], work: &mut usize) -> Option<Vec<Seg>> {
    const MAX_EDGES: usize = 1500;
    let count: usize = flat.iter().map(Vec::len).sum();
    if count > MAX_EDGES {
        return None;
    }
    *work = work.checked_sub(count * count / 2)?;
    let edges: Vec<(usize, usize, Point, Point)> = flat
        .iter()
        .enumerate()
        .flat_map(|(part, polygon)| {
            let next = polygon.iter().cycle().skip(1);
            let edges = polygon.iter().zip(next).enumerate();
            edges.map(move |(index, (&a, &b))| (part, index, a, b))
        })
        .filter(|(.., a, b)| a != b)
        .collect();
    let turn = |a: Point, b: Point, c: Point| {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    for (index, &(part, at, a, b)) in edges.iter().enumerate() {
        for &(other, other_at, c, d) in &edges[index + 1..] {
            if a[0].max(b[0]) < c[0].min(d[0])
                || c[0].max(d[0]) < a[0].min(b[0])
                || a[1].max(b[1]) < c[1].min(d[1])
                || c[1].max(d[1]) < a[1].min(b[1])
            {
                continue;
            }
            let count = flat[part].len();
            let neighbours =
                part == other && (at.abs_diff(other_at) <= 1 || at.abs_diff(other_at) + 1 == count);
            if !neighbours
                && turn(a, b, c) * turn(a, b, d) <= 0.0
                && turn(c, d, a) * turn(c, d, b) <= 0.0
            {
                return None;
            }
        }
    }
    let mut out = Vec::new();
    for (index, (part, polygon)) in parts.iter().zip(flat).enumerate() {
        let Some(&p) = polygon.first() else { continue };
        let around = flat.iter().enumerate();
        let around = around.filter(|(other, o)| *other != index && is_inside(o, p));
        let hole = around.count() % 2 == 1;
        if (area(polygon) < 0.0) == hole {
            out.extend_from_slice(part);
        } else {
            reverse(part, &mut out);
        }
    }
    Some(out)
}

fn is_inside(polygon: &[Point], p: Point) -> bool {
    let next = polygon.iter().cycle().skip(1);
    let crossed = polygon.iter().zip(next).filter(|(a, b)| {
        (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
    });
    crossed.count() % 2 == 1
}

/// Appends one subpath, closed and drawn backwards.
fn reverse(subpath: &[Seg], out: &mut Vec<Seg>) {
    let ends: Vec<Point> = subpath
        .iter()
        .filter_map(|seg| {
            let (points, count) = seg.points();
            (count > 0).then(|| points[count - 1])
        })
        .collect();
    let Some(&end) = ends.last() else { return };
    out.push(Seg::Move(end));
    let drawn = subpath.iter().filter(|seg| !matches!(seg, Seg::Close));
    let drawn: Vec<&Seg> = drawn.collect();
    for (index, seg) in drawn.iter().enumerate().skip(1).rev() {
        let to = ends[index - 1];
        out.push(match **seg {
            Seg::Quad(a, _) => Seg::Quad(a, to),
            Seg::Cubic(a, b, _) => Seg::Cubic(b, a, to),
            _ => Seg::Line(to),
        });
    }
    out.push(Seg::Close);
}

// ---------------------------------------------------------------------------
// Combining polygons

struct Edge {
    x: f64,
    y0: f64,
    y1: f64,
    slope: f64,
    direction: i32,
    clip: bool,
}

impl Edge {
    fn at(&self, y: f64) -> f64 {
        self.x + (y - self.y0) * self.slope
    }
}

const NEAR: f64 = 1e-7;

/// The area inside `subject` and, if given, also inside `clip` (non-zero
/// rule), as polygons for the non-zero rule. Works through horizontal bands
/// between the heights where edges start, end or cross. `None` when that
/// takes more than `work`, which counts down.
pub fn combine(
    subject: &[Polygon],
    even_odd: bool,
    clip: Option<&[Polygon]>,
    work: &mut usize,
) -> Option<Vec<Polygon>> {
    let mut edges: Vec<Edge> = Vec::new();
    let mut add = |polygons: &[Polygon], clip: bool| {
        for polygon in polygons {
            let next = polygon.iter().cycle().skip(1);
            for (&a, &b) in polygon.iter().zip(next) {
                let (from, to, direction) = if a[1] < b[1] { (a, b, 1) } else { (b, a, -1) };
                if to[1] - from[1] > NEAR {
                    edges.push(Edge {
                        x: from[0],
                        y0: from[1],
                        y1: to[1],
                        slope: (to[0] - from[0]) / (to[1] - from[1]),
                        direction,
                        clip,
                    });
                }
            }
        }
    };
    add(subject, false);
    add(clip.unwrap_or_default(), true);
    edges.sort_by(|a, b| a.y0.total_cmp(&b.y0));

    let mut heights: Vec<f64> = edges.iter().flat_map(|e| [e.y0, e.y1]).collect();
    let mut active: Vec<usize> = Vec::new();
    for (index, edge) in edges.iter().enumerate() {
        active.retain(|&other| edges[other].y1 > edge.y0);
        *work = work.checked_sub(active.len())?;
        for other in active.iter().map(|&other| &edges[other]) {
            let (top, bottom) = (edge.y0, edge.y1.min(other.y1));
            let before = edge.at(top) - other.at(top);
            let after = edge.at(bottom) - other.at(bottom);
            if before * after < 0.0 {
                heights.push(top + (bottom - top) * before / (before - after));
            }
        }
        active.push(index);
    }
    heights.sort_by(f64::total_cmp);
    heights.dedup_by(|b, a| *b - *a < NEAR);

    struct Open {
        left: Polygon,
        right: Polygon,
    }
    fn close(open: Open) -> Polygon {
        let mut polygon = open.left;
        polygon.extend(open.right.into_iter().rev());
        polygon
    }
    let mut out = Vec::new();
    let mut open: Vec<Open> = Vec::new();
    let mut crossing: Vec<(f64, usize)> = Vec::new();
    let mut next = 0;
    active.clear();
    for band in heights.windows(2) {
        let (top, bottom) = (band[0], band[1]);
        let middle = (top + bottom) / 2.0;
        while next < edges.len() && edges[next].y0 <= middle {
            active.push(next);
            next += 1;
        }
        active.retain(|&index| edges[index].y1 > middle);
        *work = work.checked_sub(active.len())?;
        crossing.clear();
        crossing.extend(active.iter().map(|&index| (edges[index].at(middle), index)));
        crossing.sort_by(|a, b| a.0.total_cmp(&b.0));

        let mut before = std::mem::take(&mut open).into_iter().peekable();
        let (mut subject_winding, mut clip_winding) = (0i32, 0i32);
        let mut from: Option<usize> = None;
        for &(_, index) in &crossing {
            let edge = &edges[index];
            if edge.clip {
                clip_winding += edge.direction;
            } else {
                subject_winding += edge.direction;
            }
            let inside = if even_odd {
                subject_winding % 2 != 0
            } else {
                subject_winding != 0
            } && (clip.is_none() || clip_winding != 0);
            let Some(left) = from else {
                from = inside.then_some(index);
                continue;
            };
            if inside {
                continue;
            }
            from = None;
            let (left, right) = (&edges[left], edge);
            let (x0, x1) = (left.at(top), right.at(top));
            let near = |p: Option<&Point>, x: f64| p.is_some_and(|p| (p[0] - x).abs() < 1e-6);
            while let Some(done) =
                before.next_if(|o| o.left.last().is_some_and(|p| p[0] < x0 - 1e-6))
            {
                out.push(close(done));
            }
            let joined = before.next_if(|o| near(o.left.last(), x0) && near(o.right.last(), x1));
            let mut part = joined.unwrap_or_else(|| Open {
                left: vec![[x0, top]],
                right: vec![[x1, top]],
            });
            extend(&mut part.left, [left.at(bottom), bottom]);
            extend(&mut part.right, [right.at(bottom), bottom]);
            open.push(part);
        }
        out.extend(before.map(close));
    }
    out.extend(open.into_iter().map(close));
    Some(out)
}

/// Adds a point, in place of the last one when that lies on the line.
fn extend(line: &mut Polygon, p: Point) {
    if let [.., a, b] = line.as_slice() {
        let cross = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
        if cross.abs() < 1e-9 {
            line.pop();
        }
    }
    line.push(p);
}

// ---------------------------------------------------------------------------
// Coverage

/// How much of each pixel of a grid lies inside polygons (non-zero rule),
/// from 0 to 255. The grid starts at 0,0 with pixels of size 1.
pub fn coverage(polygons: &[Polygon], width: usize, height: usize) -> Vec<u8> {
    const LINES: usize = 5;
    let mut edges: Vec<(Point, Point, i32)> = Vec::new();
    for polygon in polygons {
        let next = polygon.iter().cycle().skip(1);
        for (&a, &b) in polygon.iter().zip(next) {
            if a[1] < b[1] {
                edges.push((a, b, 1));
            } else if b[1] < a[1] {
                edges.push((b, a, -1));
            }
        }
    }
    edges.sort_by(|a, b| a.0[1].total_cmp(&b.0[1]));
    let mut out = vec![0; width * height];
    let mut row = vec![0f32; width];
    let mut crossing: Vec<(f64, i32)> = Vec::new();
    let mut active: Vec<usize> = Vec::new();
    let mut next = 0;
    for y in 0..height {
        row.fill(0.0);
        for line in 0..LINES {
            let at = y as f64 + (line as f64 + 0.5) / LINES as f64;
            while next < edges.len() && edges[next].0[1] <= at {
                active.push(next);
                next += 1;
            }
            active.retain(|&index| edges[index].1[1] > at);
            crossing.clear();
            crossing.extend(active.iter().map(|&index| {
                let (a, b, direction) = edges[index];
                let x = a[0] + (at - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                (x.clamp(0.0, width as f64), direction)
            }));
            crossing.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut winding = 0;
            for pair in crossing.windows(2) {
                winding += pair[0].1;
                if winding != 0 {
                    cover(&mut row, pair[0].0, pair[1].0);
                }
            }
        }
        for (out, covered) in out[y * width..].iter_mut().zip(&row) {
            *out = (covered * 255.0 / LINES as f32 + 0.5) as u8;
        }
    }
    out
}

fn cover(row: &mut [f32], x0: f64, x1: f64) {
    let (first, last) = (x0 as usize, x1 as usize);
    if first >= row.len() {
        return;
    }
    if first == last {
        row[first] += (x1 - x0) as f32;
        return;
    }
    row[first] += (first as f64 + 1.0 - x0) as f32;
    let end = last.min(row.len());
    row[first + 1..end].iter_mut().for_each(|v| *v += 1.0);
    if last < row.len() {
        row[last] += (x1 - last as f64) as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOLERANCE: f64 = 0.01;
    const WORK: usize = 10_000_000;

    fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> Polygon {
        vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
    }

    /// The filled area under the non-zero rule, from exact coverage.
    fn filled(polygons: &[Polygon]) -> f64 {
        let covered = coverage(polygons, 100, 100);
        covered.iter().map(|&c| f64::from(c) / 255.0).sum()
    }

    fn close(a: f64, b: f64, by: f64) {
        assert!((a - b).abs() < by, "{a} is not {b}");
    }

    fn line(points: &[Point], closed: bool) -> Vec<Contour> {
        vec![Contour {
            points: points.to_vec(),
            closed,
        }]
    }

    fn pen(cap: Cap, join: Join) -> Pen {
        Pen {
            width: 10.0,
            cap,
            join,
            miter_limit: 10.0,
        }
    }

    #[test]
    fn areas_of_strokes() {
        let straight = line(&[[20.0, 50.0], [60.0, 50.0]], false);
        let area = |cap| filled(&stroke(&straight, &pen(cap, Join::Miter), TOLERANCE));
        close(area(Cap::Butt), 400.0, 0.5);
        close(area(Cap::Square), 500.0, 0.5);
        close(area(Cap::Round), 400.0 + 25.0 * std::f64::consts::PI, 1.0);

        // Two arms of 30 x 10 and the corner of 10 x 10, less what the join
        // leaves out: nothing, half of 5 x 5, or 5 x 5 less a quarter circle.
        let corner = line(&[[20.0, 20.0], [50.0, 20.0], [50.0, 50.0]], false);
        let area = |join| filled(&stroke(&corner, &pen(Cap::Butt, join), TOLERANCE));
        close(area(Join::Miter), 600.0, 0.5);
        close(area(Join::Bevel), 587.5, 0.5);
        close(
            area(Join::Round),
            600.0 - 25.0 + 25.0 * std::f64::consts::PI / 4.0,
            0.5,
        );

        let ring = line(&square(20.0, 20.0, 60.0, 60.0), true);
        let ring = stroke(&ring, &pen(Cap::Butt, Join::Miter), TOLERANCE);
        close(filled(&ring), 50.0 * 50.0 - 30.0 * 30.0, 0.5);
    }

    #[test]
    fn miter_limit_cuts_sharp_corners() {
        // At 90 degrees the miter is 1.414 times the width.
        let corner = line(&[[20.0, 20.0], [50.0, 20.0], [50.0, 50.0]], false);
        let mut pen = pen(Cap::Butt, Join::Miter);
        pen.miter_limit = 1.4;
        close(filled(&stroke(&corner, &pen, TOLERANCE)), 587.5, 0.5);
        pen.miter_limit = 1.42;
        close(filled(&stroke(&corner, &pen, TOLERANCE)), 600.0, 0.5);
    }

    #[test]
    fn dashes_start_and_end_where_the_pattern_says() {
        let straight = line(&[[0.0, 0.0], [10.0, 0.0]], false);
        let ends = |pattern: &[f64], phase| -> Vec<(f64, f64)> {
            let dashes = dash(&straight, pattern, phase, 1000).unwrap();
            let ends = dashes.iter().map(|dash| {
                let last = dash.points.last().unwrap();
                (dash.points[0][0], last[0])
            });
            ends.collect()
        };
        assert_eq!(ends(&[3.0], 0.0), [(0.0, 3.0), (6.0, 9.0)]);
        assert_eq!(
            ends(&[2.0, 1.0], 1.0),
            [(0.0, 1.0), (2.0, 4.0), (5.0, 7.0), (8.0, 10.0)]
        );
        assert_eq!(ends(&[2.0, 3.0], 3.0), [(2.0, 4.0), (7.0, 9.0)]);
        assert_eq!(dash(&straight, &[0.0, 0.0], 0.0, 1000), None);
        assert_eq!(dash(&straight, &[1e-9], 0.0, 1000), None);
        // The dash over the start of a square goes around the corner.
        let ring = line(&square(0.0, 0.0, 10.0, 10.0), true);
        let dashes = dash(&ring, &[8.0, 12.0], 4.0, 1000).unwrap();
        assert_eq!(dashes[0].points[0], [0.0, 4.0]);
        assert_eq!(dashes[0].points.last(), Some(&[4.0, 0.0]));
    }

    #[test]
    fn even_odd_becomes_non_zero() {
        let path = |polygons: &[Polygon]| from_polygons(polygons);
        // A ring drawn in one direction, with a square inside the hole.
        let ring = [
            square(0.0, 0.0, 30.0, 30.0),
            square(5.0, 5.0, 25.0, 25.0),
            square(10.0, 10.0, 20.0, 20.0),
        ];
        assert_eq!(filled(&ring), 900.0);
        let turned = polygons(
            &to_non_zero(&path(&ring), TOLERANCE, &mut { WORK }),
            TOLERANCE,
        );
        assert_eq!(filled(&turned), 900.0 - 400.0 + 100.0);

        // Overlapping squares leave out what they share.
        let crossed = [square(0.0, 0.0, 20.0, 20.0), square(10.0, 10.0, 30.0, 30.0)];
        let split = polygons(
            &to_non_zero(&path(&crossed), TOLERANCE, &mut { WORK }),
            TOLERANCE,
        );
        assert_eq!(filled(&split), 800.0 - 200.0);

        // Curves of nested shapes stay curves.
        let bump = [
            Seg::Move([0.0, 0.0]),
            Seg::Line([50.0, 0.0]),
            Seg::Cubic([50.0, 40.0], [0.0, 40.0], [0.0, 0.0]),
            Seg::Close,
            Seg::Move([20.0, 10.0]),
            Seg::Line([30.0, 10.0]),
            Seg::Quad([25.0, 20.0], [20.0, 10.0]),
            Seg::Close,
        ];
        let turned = to_non_zero(&bump, TOLERANCE, &mut { WORK });
        assert_eq!(turned[..4], bump[..4]);
        assert_eq!(turned[5], Seg::Quad([25.0, 20.0], [30.0, 10.0]));
    }

    #[test]
    fn clipping() {
        let page = Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 100.0,
            y1: 100.0,
        };
        let page = Clip {
            rect: page,
            shape: None,
        };
        let subject = from_polygons(&[square(0.0, 0.0, 50.0, 50.0)]);
        let area = |clip: &Clip| {
            let cut = clip.apply(&subject, TOLERANCE, &mut { WORK });
            filled(&polygons(&cut.unwrap_or(subject.clone()), TOLERANCE))
        };
        let mut rect = page.clone();
        rect.intersect(
            &from_polygons(&[square(40.0, 30.0, 90.0, 90.0)]),
            false,
            0.1,
            &mut { WORK },
        );
        assert!(rect.shape.is_none());
        assert_eq!(area(&rect), 200.0);

        let mut convex = page.clone();
        let triangle = vec![[0.0, 0.0], [40.0, 0.0], [0.0, 40.0]];
        convex.intersect(
            &from_polygons(std::slice::from_ref(&triangle)),
            false,
            0.1,
            &mut { WORK },
        );
        close(area(&convex), 800.0, 0.5);

        // An L with an area of 20 x 60 + 40 x 20, of which the square leaves
        // out 20 x 10 and 10 x 20.
        let l = vec![
            [0.0, 0.0],
            [60.0, 0.0],
            [60.0, 20.0],
            [20.0, 20.0],
            [20.0, 60.0],
            [0.0, 60.0],
        ];
        let mut shape = page.clone();
        shape.intersect(&from_polygons(&[l]), false, 0.1, &mut { WORK });
        close(area(&shape), 2000.0 - 400.0, 0.5);
        // And with the triangle on top: 800 less the triangle beyond 20,20.
        shape.intersect(&from_polygons(&[triangle]), false, 0.1, &mut { WORK });
        close(area(&shape), 800.0, 0.5);

        let mut nothing = page;
        nothing.intersect(&[], false, 0.1, &mut { WORK });
        assert!(nothing.is_empty());
    }

    #[test]
    fn plain_strokes() {
        let miter = pen(Cap::Butt, Join::Miter);
        let square = from_polygons(&[square(0.0, 0.0, 9.0, 9.0)]);
        assert!(is_plain_stroke(&square, &miter));
        assert!(!is_plain_stroke(&square, &pen(Cap::Butt, Join::Round)));
        assert!(is_plain_stroke(&square, &pen(Cap::Round, Join::Miter)));
        assert!(!is_plain_stroke(
            &square[..3],
            &pen(Cap::Round, Join::Miter)
        ));
        let sharp = [
            Seg::Move([0.0, 0.0]),
            Seg::Line([100.0, 0.0]),
            Seg::Line([0.0, 5.0]),
        ];
        assert!(!is_plain_stroke(&sharp, &miter));
    }

    proptest::proptest! {
        /// Cutting never loses or invents area: inside plus outside is all.
        #[test]
        fn combined_area_is_right(
            points in proptest::collection::vec((0..100i32, 0..100i32), 3..12),
            other in proptest::collection::vec((0..100i32, 0..100i32), 3..12),
        ) {
            let polygon = |points: &[(i32, i32)]| -> Polygon {
                points.iter().map(|&(x, y)| [f64::from(x), f64::from(y)]).collect()
            };
            let (a, b) = ([polygon(&points)], [polygon(&other)]);
            let (in_a, in_b) = (coverage(&a, 100, 100), coverage(&b, 100, 100));
            let both = combine(&a, false, Some(&b), &mut { WORK }).unwrap();
            let both = coverage(&both, 100, 100);
            for ((&a, &b), &both) in in_a.iter().zip(&in_b).zip(&both) {
                if a == 0 || b == 0 {
                    proptest::prop_assert!(both <= 1);
                } else if a == 255 {
                    proptest::prop_assert!(both.abs_diff(b) <= 2, "{} is not {}", both, b);
                }
            }
            let alone = combine(&a, false, None, &mut { WORK }).unwrap();
            for (&a, &alone) in in_a.iter().zip(&coverage(&alone, 100, 100)) {
                proptest::prop_assert!(a.abs_diff(alone) <= 2);
            }
        }
    }
}
