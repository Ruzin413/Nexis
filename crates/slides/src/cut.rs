//! Cuts what masters and layouts paint to the page, so that ornaments that
//! go over its edge do not stand beside it in the editor.

use ed_render::{Item, PathCmd, Point, Rect};

/// What is seen of an item on the page; `None` for nothing.
pub(crate) fn to_page(item: Item, page: Rect) -> Option<Item> {
    match item {
        Item::Path {
            cmds,
            color,
            stroke,
        } => {
            let edge = stroke.unwrap_or(0.0) / 2.0;
            let cmds = match place(&cmds, page, edge) {
                Place::On => cmds,
                Place::Beside => return None,
                Place::Over if stroke.is_some() => lines(&cmds, page),
                Place::Over => areas(&cmds, page),
            };
            let seen = !cmds.is_empty();
            seen.then_some(Item::Path {
                cmds,
                color,
                stroke,
            })
        }
        Item::Gradient { cmds, gradient } => {
            let cmds = match place(&cmds, page, 0.0) {
                Place::On => cmds,
                Place::Beside => return None,
                Place::Over => areas(&cmds, page),
            };
            (!cmds.is_empty()).then_some(Item::Gradient { cmds, gradient })
        }
        Item::Rect { rect, color } => {
            let (x, y) = (rect.x.max(page.x), rect.y.max(page.y));
            let w = (rect.x + rect.w).min(page.x + page.w) - x;
            let h = (rect.y + rect.h).min(page.y + page.h) - y;
            let rect = Rect::new(x, y, w, h);
            (w > 0.0 && h > 0.0).then_some(Item::Rect { rect, color })
        }
        Item::Line {
            from,
            to,
            width,
            color,
        } => {
            let (from, to) = piece(from, to, page)?;
            Some(Item::Line {
                from,
                to,
                width,
                color,
            })
        }
        Item::Layer(mut layer) => {
            let items = std::mem::take(&mut layer.items).into_iter();
            layer.items = items.filter_map(|i| to_page(i, page)).collect();
            (!layer.items.is_empty()).then_some(Item::Layer(layer))
        }
        other => Some(other),
    }
}

enum Place {
    On,
    Over,
    Beside,
}

/// By the points that steer the curves, which are never inside of them.
fn place(cmds: &[PathCmd], page: Rect, edge: f32) -> Place {
    let (mut low, mut high) = (
        Point::new(f32::MAX, f32::MAX),
        Point::new(f32::MIN, f32::MIN),
    );
    let mut see = |p: Point| {
        low = Point::new(low.x.min(p.x), low.y.min(p.y));
        high = Point::new(high.x.max(p.x), high.y.max(p.y));
    };
    for c in cmds {
        match *c {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => see(p),
            PathCmd::QuadTo(a, p) => [a, p].into_iter().for_each(&mut see),
            PathCmd::CubicTo(a, b, p) => [a, b, p].into_iter().for_each(&mut see),
            PathCmd::Close => {}
        }
    }
    let (right, bottom) = (page.x + page.w, page.y + page.h);
    let near = 0.5;
    if low.x >= page.x - near
        && low.y >= page.y - near
        && high.x <= right + near
        && high.y <= bottom + near
    {
        Place::On
    } else if high.x + edge <= page.x
        || high.y + edge <= page.y
        || low.x - edge >= right
        || low.y - edge >= bottom
    {
        Place::Beside
    } else {
        Place::Over
    }
}

/// The parts of a path as points, close enough that its curves stay round,
/// and whether each is closed.
fn loops(cmds: &[PathCmd]) -> Vec<(Vec<Point>, bool)> {
    let mix = |a: Point, b: Point, t: f32| Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
    let far = |a: Point, b: Point| (b.x - a.x).hypot(b.y - a.y);
    let steps = |long: f32| (long.max(0.0).sqrt() * 1.5).clamp(4.0, 64.0) as usize;
    let mut out: Vec<(Vec<Point>, bool)> = Vec::new();
    for c in cmds {
        if let PathCmd::MoveTo(p) = c {
            out.push((vec![*p], false));
            continue;
        }
        // After a part is closed the next one goes on from its beginning.
        if let Some((points, true)) = out.last()
            && *c != PathCmd::Close
        {
            let first = points[0];
            out.push((vec![first], false));
        }
        let Some((points, closed)) = out.last_mut() else {
            continue;
        };
        let from = *points.last().expect("each has its first point");
        match *c {
            PathCmd::LineTo(p) => points.push(p),
            PathCmd::QuadTo(a, p) => {
                let n = steps(far(from, a) + far(a, p));
                points.extend((1..=n).map(|i| {
                    let t = i as f32 / n as f32;
                    mix(mix(from, a, t), mix(a, p, t), t)
                }));
            }
            PathCmd::CubicTo(a, b, p) => {
                let n = steps(far(from, a) + far(a, b) + far(b, p));
                points.extend((1..=n).map(|i| {
                    let t = i as f32 / n as f32;
                    let (x, y, z) = (mix(from, a, t), mix(a, b, t), mix(b, p, t));
                    mix(mix(x, y, t), mix(y, z, t), t)
                }));
            }
            PathCmd::Close => *closed = true,
            PathCmd::MoveTo(_) => {}
        }
    }
    out
}

/// The filled parts on the page, edge by edge of the page.
fn areas(cmds: &[PathCmd], page: Rect) -> Vec<PathCmd> {
    let (right, bottom) = (page.x + page.w, page.y + page.h);
    // How far a point is inside of each edge.
    let edges: [&dyn Fn(Point) -> f32; 4] = [
        &|p| p.x - page.x,
        &|p| right - p.x,
        &|p| p.y - page.y,
        &|p| bottom - p.y,
    ];
    let mut out = Vec::new();
    for (mut points, _) in loops(cmds) {
        for inside in edges {
            let mut kept = Vec::with_capacity(points.len() + 4);
            for (i, &p) in points.iter().enumerate() {
                let q = points[(i + 1) % points.len()];
                let (a, b) = (inside(p), inside(q));
                if a >= 0.0 {
                    kept.push(p);
                }
                if (a >= 0.0) != (b >= 0.0) {
                    let t = a / (a - b);
                    kept.push(Point::new(p.x + (q.x - p.x) * t, p.y + (q.y - p.y) * t));
                }
            }
            points = kept;
        }
        if points.len() < 3 {
            continue;
        }
        for (i, p) in points.into_iter().enumerate() {
            out.push(match i {
                0 => PathCmd::MoveTo(p),
                _ => PathCmd::LineTo(p),
            });
        }
        out.push(PathCmd::Close);
    }
    out
}

/// The pieces of drawn lines on the page.
fn lines(cmds: &[PathCmd], page: Rect) -> Vec<PathCmd> {
    let mut out = Vec::new();
    for (mut points, closed) in loops(cmds) {
        if closed {
            points.push(points[0]);
        }
        let mut end = None;
        for w in points.windows(2) {
            let Some((from, to)) = piece(w[0], w[1], page) else {
                end = None;
                continue;
            };
            if end != Some(from) {
                out.push(PathCmd::MoveTo(from));
            }
            out.push(PathCmd::LineTo(to));
            end = Some(to);
        }
    }
    out
}

/// The piece of a straight line on the page.
fn piece(from: Point, to: Point, page: Rect) -> Option<(Point, Point)> {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let (mut start, mut end) = (0.0f32, 1.0f32);
    for (d, room) in [
        (-dx, from.x - page.x),
        (dx, page.x + page.w - from.x),
        (-dy, from.y - page.y),
        (dy, page.y + page.h - from.y),
    ] {
        if d == 0.0 {
            if room < 0.0 {
                return None;
            }
        } else if d < 0.0 {
            start = start.max(room / d);
        } else {
            end = end.min(room / d);
        }
    }
    if start > end {
        return None;
    }
    let at = |t: f32| Point::new(from.x + dx * t, from.y + dy * t);
    // The ends themselves stay exact, so that pieces join.
    let first = if start == 0.0 { from } else { at(start) };
    let last = if end == 1.0 { to } else { at(end) };
    Some((first, last))
}

#[cfg(test)]
mod tests {
    use ed_render::Color;

    use super::*;

    const PAGE: Rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 100.0,
        h: 50.0,
    };

    fn path(cmds: Vec<PathCmd>, stroke: Option<f32>) -> Item {
        Item::Path {
            cmds,
            color: Color(0xFF),
            stroke,
        }
    }

    fn square(x: f32, y: f32, s: f32) -> Vec<PathCmd> {
        vec![
            PathCmd::MoveTo(Point::new(x, y)),
            PathCmd::LineTo(Point::new(x + s, y)),
            PathCmd::LineTo(Point::new(x + s, y + s)),
            PathCmd::LineTo(Point::new(x, y + s)),
            PathCmd::Close,
        ]
    }

    /// The area inside of the first part of a path.
    fn area(item: &Item) -> f32 {
        let Item::Path { cmds, .. } = item else {
            panic!("{item:?}")
        };
        let (p, _) = loops(cmds).swap_remove(0);
        let cross = |i: usize| {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            a.x * b.y - b.x * a.y
        };
        (0..p.len()).map(cross).sum::<f32>().abs() / 2.0
    }

    #[test]
    fn areas_end_at_the_edge() {
        let inside = path(square(10.0, 10.0, 20.0), None);
        assert_eq!(to_page(inside.clone(), PAGE), Some(inside));
        assert_eq!(to_page(path(square(120.0, 0.0, 9.0), None), PAGE), None);
        // A corner of it is on the page, 10 by 20.
        let cut = to_page(path(square(90.0, 30.0, 40.0), None), PAGE).unwrap();
        assert!((area(&cut) - 200.0).abs() < 0.01);
        // Around the whole page.
        let cut = to_page(path(square(-50.0, -50.0, 300.0), None), PAGE).unwrap();
        assert!((area(&cut) - 5000.0).abs() < 0.01);
    }

    #[test]
    fn a_circle_stays_round() {
        // One of radius 40 about the left edge: a half is seen.
        let (r, k) = (40.0f32, 40.0 * 0.5523);
        let at = |x: f32, y: f32| Point::new(x, y + 25.0);
        let circle = vec![
            PathCmd::MoveTo(at(r, 0.0)),
            PathCmd::CubicTo(at(r, k), at(k, r), at(0.0, r)),
            PathCmd::CubicTo(at(-k, r), at(-r, k), at(-r, 0.0)),
            PathCmd::CubicTo(at(-r, -k), at(-k, -r), at(0.0, -r)),
            PathCmd::CubicTo(at(k, -r), at(r, -k), at(r, 0.0)),
            PathCmd::Close,
        ];
        let page = Rect::new(0.0, -100.0, 300.0, 300.0);
        let cut = to_page(path(circle, None), page).unwrap();
        let half = std::f32::consts::PI * r * r / 2.0;
        assert!((area(&cut) - half).abs() < half * 0.005, "{}", area(&cut));
    }

    #[test]
    fn a_drawn_line_does_not_run_along_the_edge() {
        let cut = to_page(path(square(80.0, 10.0, 30.0), Some(1.0)), PAGE).unwrap();
        let Item::Path { cmds, .. } = cut else {
            panic!()
        };
        // Along the top to the edge, then from the edge along the bottom and up.
        let want = [
            PathCmd::MoveTo(Point::new(80.0, 10.0)),
            PathCmd::LineTo(Point::new(100.0, 10.0)),
            PathCmd::MoveTo(Point::new(100.0, 40.0)),
            PathCmd::LineTo(Point::new(80.0, 40.0)),
            PathCmd::LineTo(Point::new(80.0, 10.0)),
        ];
        assert_eq!(cmds, want);
        let line = Item::Line {
            from: Point::new(-10.0, 5.0),
            to: Point::new(200.0, 5.0),
            width: 1.0,
            color: Color(0xFF),
        };
        let Some(Item::Line { from, to, .. }) = to_page(line, PAGE) else {
            panic!()
        };
        assert!((from.x - 0.0).abs() < 1e-3 && (to.x - 100.0).abs() < 1e-3);
    }
}
