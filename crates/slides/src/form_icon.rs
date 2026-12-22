//! Icons as shapes: their strokes become outlines to fill, so that an icon
//! keeps its look at every size and takes any fill, here and in PowerPoint.

use ed_model::slides::{CustomForm, Form};
use ed_render::{PathCmd, Point, Rect};
use ed_shapes::{Custom, CustomCmd, CustomPath, Fill, Value};

/// The square the outlines are stated for.
const SIZE: f32 = 24_000.0;
/// Pieces of a curve.
const PIECES: usize = 8;
/// A round end or corner has a point every so many degrees.
const STEP: f32 = 22.5;

/// The icon with this name as the form of a shape.
pub fn icon_form(name: &str) -> Option<Form> {
    let paths = ed_shapes::icon(name)?.paths(Rect::new(0.0, 0.0, SIZE, SIZE));
    let mut out: Vec<Vec<Vec<Point>>> = Vec::new();
    for (points, closed) in loops(&paths.lines) {
        for (piece, closed) in uncrossed(points, closed) {
            out.extend(outlines(&piece, closed, paths.width / 2.0));
        }
    }
    let filled = loops(&paths.fills).into_iter().map(|l| l.0);
    let filled: Vec<Vec<Point>> = filled.collect();
    if !filled.is_empty() {
        out.push(filled);
    }
    let custom = Custom {
        paths: out.into_iter().map(path).collect(),
        ..Custom::default()
    };
    Some(Form {
        adjusts: Vec::new(),
        custom: Some(CustomForm::new(&custom)),
    })
}

fn path(loops: Vec<Vec<Point>>) -> CustomPath {
    let at = |p: &Point| [p.x, p.y].map(|v| Value::Number(f64::from(v.round())));
    let mut cmds = Vec::new();
    for points in &loops {
        for (i, p) in points.iter().enumerate() {
            cmds.push(match i {
                0 => CustomCmd::MoveTo(at(p)),
                _ => CustomCmd::LineTo(at(p)),
            });
        }
        cmds.push(CustomCmd::Close);
    }
    CustomPath {
        w: f64::from(SIZE),
        h: f64::from(SIZE),
        fill: Fill::Normal,
        stroke: false,
        cmds,
    }
}

/// The parts of a path as points, and whether each is closed.
fn loops(cmds: &[PathCmd]) -> Vec<(Vec<Point>, bool)> {
    let mix = |a: Point, b: Point, t: f32| Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
    let mut out: Vec<(Vec<Point>, bool)> = Vec::new();
    for c in cmds {
        if let PathCmd::MoveTo(p) = c {
            out.push((vec![*p], false));
            continue;
        }
        let Some((points, closed)) = out.last_mut() else {
            continue;
        };
        let from = points.last().copied().unwrap_or_default();
        match *c {
            PathCmd::MoveTo(_) => {}
            PathCmd::LineTo(p) => points.push(p),
            PathCmd::QuadTo(a, p) => points.extend((1..=PIECES).map(|i| {
                let t = i as f32 / PIECES as f32;
                mix(mix(from, a, t), mix(a, p, t), t)
            })),
            PathCmd::CubicTo(a, b, p) => points.extend((1..=PIECES).map(|i| {
                let t = i as f32 / PIECES as f32;
                let (q, r, s) = (mix(from, a, t), mix(a, b, t), mix(b, p, t));
                mix(mix(q, r, t), mix(r, s, t), t)
            })),
            PathCmd::Close => *closed = true,
        }
    }
    for (points, closed) in &mut out {
        points.dedup_by(|a, b| (a.x - b.x).hypot(a.y - b.y) < 1.0);
        let ends = points.first().copied().zip(points.last().copied());
        if points.len() > 2
            && let Some((a, b)) = ends
            && (a.x - b.x).hypot(a.y - b.y) < 1.0
        {
            points.pop();
            *closed = true;
        }
    }
    out
}

/// Whether two pieces of lines cross, not only touch.
fn cross(a: [Point; 2], b: [Point; 2]) -> bool {
    let side = |p: Point, q: Point, r: Point| (q.x - p.x) * (r.y - p.y) - (q.y - p.y) * (r.x - p.x);
    side(a[0], a[1], b[0]) * side(a[0], a[1], b[1]) < 0.0
        && side(b[0], b[1], a[0]) * side(b[0], b[1], a[1]) < 0.0
}

/// A line in pieces of which none crosses itself: PowerPoint leaves a hole
/// where one outline covers a place twice.
fn uncrossed(mut points: Vec<Point>, closed: bool) -> Vec<(Vec<Point>, bool)> {
    if closed && let Some(first) = points.first() {
        points.push(*first);
    }
    let mut out = Vec::new();
    let mut start = 0;
    for i in 1..points.len() {
        let now = [points[i - 1], points[i]];
        let before = points[start..i].windows(2);
        if before.into_iter().any(|w| cross([w[0], w[1]], now)) {
            out.push((points[start..i].to_vec(), false));
            start = i - 1;
        }
    }
    if start == 0 {
        if closed {
            points.pop();
        }
        return vec![(points, closed)];
    }
    out.push((points[start..].to_vec(), false));
    out
}

/// Whether the edges of some closed loops cross each other.
fn tangled(loops: &[Vec<Point>]) -> bool {
    let whole = |p: &Point| Point::new(p.x.round(), p.y.round());
    let edges = |l: &Vec<Point>| -> Vec<[Point; 2]> {
        let next = l.iter().cycle().skip(1);
        l.iter()
            .zip(next)
            .map(|(a, b)| [whole(a), whole(b)])
            .collect()
    };
    let edges: Vec<[Point; 2]> = loops.iter().flat_map(edges).collect();
    (0..edges.len()).any(|i| edges[..i].iter().any(|e| cross(*e, edges[i])))
}

/// The outlines of a line, each to fill by itself. A bend narrower than the
/// pen would tangle its outline, so there the line goes on as a new piece.
fn outlines(points: &[Point], closed: bool, r: f32) -> Vec<Vec<Vec<Point>>> {
    let whole = outline(points, closed, r);
    if points.len() <= 2 || !tangled(&whole) {
        return vec![whole];
    }
    let mut points = points.to_vec();
    if closed {
        points.push(points[0]);
    }
    let mut out = Vec::new();
    let mut start = 0;
    while start + 1 < points.len() {
        let mut end = start + 1;
        let mut best = outline(&points[start..=end], false, r);
        while end + 1 < points.len() {
            let longer = outline(&points[start..=end + 1], false, r);
            if tangled(&longer) {
                break;
            }
            (best, end) = (longer, end + 1);
        }
        out.push(best);
        start = end;
    }
    out
}

/// What a pen of twice the radius `r` with a round tip draws along `points`:
/// one loop, or for a closed line one outside and one inside.
fn outline(points: &[Point], closed: bool, r: f32) -> Vec<Vec<Point>> {
    if let [only] = points {
        return vec![round(*only, r, 0.0, 360.0 - STEP)];
    }
    let back: Vec<Point> = points.iter().rev().copied().collect();
    let closed = closed && points.len() > 2;
    let mut out = match closed {
        true => vec![side(points, true, r), side(&back, true, r)],
        false => vec![[side(points, false, r), side(&back, false, r)].concat()],
    };
    // In a narrow bend a side runs over the line itself: what the pen covers
    // is no edge.
    let mut line = points.to_vec();
    if closed {
        line.push(points[0]);
    }
    for edge in &mut out {
        edge.retain(|p| line.windows(2).all(|w| distance(*p, w[0], w[1]) > 0.97 * r));
    }
    out.retain(|edge| edge.len() > 2);
    out
}

fn distance(p: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let along = ((p.x - a.x) * dx + (p.y - a.y) * dy) / (dx * dx + dy * dy).max(1e-6);
    let t = along.clamp(0.0, 1.0);
    (p.x - a.x - t * dx).hypot(p.y - a.y - t * dy)
}

fn round(c: Point, r: f32, from: f32, sweep: f32) -> Vec<Point> {
    let n = (sweep.abs() / STEP).ceil().max(1.0) as usize;
    let at = |i: usize| {
        let (sin, cos) = (from + sweep * i as f32 / n as f32).to_radians().sin_cos();
        Point::new(c.x + r * cos, c.y + r * sin)
    };
    (0..=n).map(at).collect()
}

/// The left side of a line, and the round end at its last point when it is
/// open.
fn side(points: &[Point], closed: bool, r: f32) -> Vec<Point> {
    let n = points.len();
    let angle = |a: Point, b: Point| (b.y - a.y).atan2(b.x - a.x).to_degrees();
    let length = |a: Point, b: Point| (b.x - a.x).hypot(b.y - a.y);
    let mut out = Vec::new();
    let first = usize::from(!closed);
    if !closed {
        let (sin, cos) = (angle(points[0], points[1]) - 90.0).to_radians().sin_cos();
        out.push(Point::new(points[0].x + r * cos, points[0].y + r * sin));
    }
    for i in first..n {
        let p = points[i];
        let before = points[(i + n - 1) % n];
        let a = angle(before, p);
        if !closed && i == n - 1 {
            out.extend(round(p, r, a - 90.0, 180.0));
            break;
        }
        let after = points[(i + 1) % n];
        let b = angle(p, after);
        let turn = (b - a + 540.0).rem_euclid(360.0) - 180.0;
        if turn >= 0.0 {
            // This side is the outer one.
            out.extend(round(p, r, a - 90.0, turn));
            continue;
        }
        // Where the two sides meet, unless a piece is too short for that.
        let half = (turn / 2.0).to_radians();
        let far = r / half.cos().max(0.05);
        let reach = r * half.tan().abs();
        if reach <= length(before, p).min(length(p, after)) {
            let (sin, cos) = (a - 90.0 + turn / 2.0).to_radians().sin_cos();
            out.push(Point::new(p.x + far * cos, p.y + far * sin));
        } else {
            for angle in [a, b] {
                let (sin, cos) = (angle - 90.0).to_radians().sin_cos();
                out.push(Point::new(p.x + r * cos, p.y + r * sin));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f32, y: f32) -> Point {
        Point::new(x, y)
    }

    fn area(poly: &[Point]) -> f32 {
        let n = poly.len();
        let cross = |i: usize| {
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            a.x * b.y - b.x * a.y
        };
        (0..n).map(cross).sum::<f32>() / 2.0
    }

    #[test]
    fn a_line_becomes_a_bar_with_round_ends() {
        let bar = outline(&[p(0.0, 0.0), p(100.0, 0.0)], false, 10.0);
        assert_eq!(bar.len(), 1);
        // 100 x 20 and a circle, whose polygon is a little smaller.
        let want = 2000.0 + 0.974 * std::f32::consts::PI * 100.0;
        assert!((area(&bar[0]) - want).abs() < 3.0, "{}", area(&bar[0]));
    }

    #[test]
    fn a_square_becomes_a_ring() {
        let square = [p(0.0, 0.0), p(100.0, 0.0), p(100.0, 100.0), p(0.0, 100.0)];
        let ring = outline(&square, true, 10.0);
        assert_eq!(ring.len(), 2);
        // The hole goes the other way round and has sharp corners.
        assert!((area(&ring[1]) + 6400.0).abs() < 1.0, "{}", area(&ring[1]));
        let outside = 10_000.0 + 4000.0 + 0.974 * std::f32::consts::PI * 100.0;
        assert!((area(&ring[0]) - outside).abs() < 3.0);
    }

    #[test]
    fn the_outline_of_an_icon_does_not_cross_itself() {
        let mut crossed = Vec::new();
        for icon in ed_shapes::icons() {
            let form = icon_form(icon.name).unwrap();
            let g = &form.custom.unwrap().geometry;
            // Fills come as they are drawn; only the strokes are made here.
            let has_fills = !icon.paths(Rect::new(0.0, 0.0, SIZE, SIZE)).fills.is_empty();
            let mut parts = g.outlines(Rect::new(0.0, 0.0, SIZE, SIZE), &[]);
            if has_fills {
                parts.pop();
            }
            for part in parts {
                let parts: Vec<Vec<Point>> = loops(&part.cmds).into_iter().map(|l| l.0).collect();
                if tangled(&parts) {
                    crossed.push(icon.name);
                }
            }
        }
        crossed.dedup();
        assert!(crossed.is_empty(), "{} {crossed:?}", crossed.len());
    }

    #[test]
    fn every_icon_has_a_form_inside_its_square() {
        for icon in ed_shapes::icons() {
            let form = icon_form(icon.name).unwrap();
            let g = &form.custom.unwrap().geometry;
            let frame = Rect::new(0.0, 0.0, 240.0, 240.0);
            for part in g.outlines(frame, &[]) {
                let b = ed_render::path_bounds(&part.cmds).unwrap();
                let inside = b.x > -4.0 && b.y > -4.0 && b.x + b.w < 244.0 && b.y + b.h < 244.0;
                assert!(inside, "{}: {b:?}", icon.name);
            }
        }
    }
}
