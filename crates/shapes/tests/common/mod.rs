use ed_render::{PathCmd, Point, Rect};

/// The room that the path itself takes, not that of the handles of its curves.
pub fn bounds(path: &[PathCmd]) -> Option<Rect> {
    let mut all: Vec<Point> = Vec::new();
    let mix = |a: Point, b: Point, t: f32| Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
    for c in path {
        let at = all.last().copied().unwrap_or_default();
        let (a, b, end) = match *c {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => {
                all.push(p);
                continue;
            }
            PathCmd::QuadTo(q, p) => (mix(at, q, 2.0 / 3.0), mix(p, q, 2.0 / 3.0), p),
            PathCmd::CubicTo(a, b, p) => (a, b, p),
            PathCmd::Close => continue,
        };
        for i in 1..=64 {
            let t = i as f32 / 64.0;
            let (p, q, r) = (mix(at, a, t), mix(a, b, t), mix(b, end, t));
            all.push(mix(mix(p, q, t), mix(q, r, t), t));
        }
    }
    let first = *all.first()?;
    let (low, high) = all.iter().fold((first, first), |(l, h), p| {
        (
            Point::new(l.x.min(p.x), l.y.min(p.y)),
            Point::new(h.x.max(p.x), h.y.max(p.y)),
        )
    });
    Some(Rect::new(low.x, low.y, high.x - low.x, high.y - low.y))
}
