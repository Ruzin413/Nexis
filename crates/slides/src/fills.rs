//! Gradient and picture fills and shadows, built from what the display list
//! has: plain colours, paths and pictures in a box.
//!
//! A gradient is cut into bands of one colour each. A picture in a shape
//! that is not a box is cut into thin slabs. A shadow's soft edge is a few
//! see-through copies of the outline, each a little smaller.

use ed_model::doc::Media;
use ed_model::slides::{
    FillDetail, Gradient, GradientShape, PictureFill, Presentation, Shadow, SlideId,
};
use ed_render::{Color, Item, PathCmd, Point, Rect};

use crate::geom;
use crate::text::px;

/// Straight pieces per curve segment.
const FLAT: usize = 10;
const MAX_BANDS: usize = 64;
/// Bands reach this far into the next one, so no gap shows between them.
const OVERLAP: f32 = 0.75;
const MAX_TILES: f32 = 400.0;
const SHADOW_LAYERS: usize = 6;

/// 0xRRGGBB with an opacity from 0 to 1.
pub(crate) fn see_through(rgb: u32, alpha: f32) -> Color {
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    Color(((rgb & 0xFF_FFFF) << 8) | a)
}

/// Fills the outline `path`, which is the box `frame` itself when `boxed`,
/// with what `detail` says. Returns false when there is nothing to draw.
pub(crate) fn fill(
    pres: &Presentation,
    slide: SlideId,
    detail: &FillDetail,
    path: &[PathCmd],
    boxed: bool,
    turned: bool,
    frame: Rect,
    out: &mut Vec<Item>,
) -> bool {
    match detail {
        FillDetail::Gradient(g) => gradient(pres, slide, g, path, boxed, frame, out),
        FillDetail::Picture(p) => match pres.media.get(&p.media) {
            // A turned picture cannot be cut into slabs.
            Some(m) => picture(p, m, path, boxed || turned, frame, out),
            None => return false,
        },
    }
    true
}

#[derive(Clone, Copy)]
struct Stop {
    at: f32,
    rgb: [f32; 3],
    alpha: f32,
}

fn stops(pres: &Presentation, slide: SlideId, g: &Gradient) -> Vec<Stop> {
    let mut v: Vec<Stop> = g
        .stops
        .iter()
        .map(|s| {
            let c = pres.rgb(slide, &s.color);
            Stop {
                at: s.position as f32 / 100_000.0,
                rgb: [(c >> 16) & 255, (c >> 8) & 255, c & 255].map(|x| x as f32),
                alpha: s.alpha as f32 / 100_000.0,
            }
        })
        .collect();
    v.sort_by(|a, b| a.at.total_cmp(&b.at));
    v
}

fn color_at(stops: &[Stop], t: f32) -> Color {
    let i = stops.partition_point(|s| s.at <= t);
    let (a, b) = (&stops[i.max(1) - 1], &stops[i.min(stops.len() - 1)]);
    let k = if b.at > a.at {
        ((t - a.at) / (b.at - a.at)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mix = |x: f32, y: f32| x + (y - x) * k;
    let [r, g, bl] = [0, 1, 2].map(|c| mix(a.rgb[c], b.rgb[c]).round() as u32);
    see_through(r << 16 | g << 8 | bl, mix(a.alpha, b.alpha))
}

/// Enough bands that neighbours differ by a few steps of colour, and none
/// thinner than a few pixels.
fn band_count(stops: &[Stop], length: f32) -> usize {
    let change: f32 = stops
        .windows(2)
        .map(|w| {
            let c = (0..3).map(|c| (w[1].rgb[c] - w[0].rgb[c]).abs());
            c.fold((w[1].alpha - w[0].alpha).abs() * 255.0, f32::max)
        })
        .sum();
    ((change / 3.0).min(length / 3.0) as usize).clamp(4, MAX_BANDS)
}

fn gradient(
    pres: &Presentation,
    slide: SlideId,
    g: &Gradient,
    path: &[PathCmd],
    boxed: bool,
    frame: Rect,
    out: &mut Vec<Item>,
) {
    let stops = stops(pres, slide, g);
    if stops.is_empty() || frame.w <= 0.0 || frame.h <= 0.0 {
        return;
    }
    let solid = stops.iter().all(|s| s.alpha >= 1.0);
    let overlap = if solid { OVERLAP } else { 0.0 };
    let c = Point::new(frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
    if let GradientShape::Linear { angle } = g.shape {
        let (sin, cos) = (angle as f32 / 60_000.0).to_radians().sin_cos();
        let length = (frame.w * cos).abs() + (frame.h * sin).abs();
        let n = band_count(&stops, length);
        let start = c.x * cos + c.y * sin - length / 2.0;
        let poly = flatten(path);
        for i in 0..n {
            let (t0, t1) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
            let color = color_at(&stops, (t0 + t1) / 2.0);
            // The last band ends at the edge; the others run on a little.
            let (a, b) = (
                start + t0 * length,
                start + (t1 * length + overlap).min(length),
            );
            if boxed && (sin.abs() < 1e-4 || cos.abs() < 1e-4) {
                out.push(Item::Rect {
                    rect: straight_band(frame, cos, sin, a, b),
                    color,
                });
                continue;
            }
            let p = clip(&poly, cos, sin, a);
            let p = clip(&p, -cos, -sin, -b);
            push_ring(&p, &[], color, out);
        }
        return;
    }
    // From the centre out: ring `i` is the shape within region `i + 1` but
    // not within region `i`.
    let poly = flatten(path);
    let n = band_count(&stops, frame.w.min(frame.h) / 2.0);
    let region = |t: f32| -> Vec<Point> {
        if t <= 0.0 {
            return Vec::new();
        }
        if t >= 1.0 {
            return poly.clone();
        }
        let around = match g.shape {
            GradientShape::Outline => {
                let grow = |q: &Point| Point::new(c.x + (q.x - c.x) * t, c.y + (q.y - c.y) * t);
                return poly.iter().map(grow).collect();
            }
            // The circle that reaches the corners.
            GradientShape::Circle => {
                let (w, h) = (
                    frame.w * t * std::f32::consts::SQRT_2,
                    frame.h * t * std::f32::consts::SQRT_2,
                );
                geom::ellipse(Rect::new(c.x - w / 2.0, c.y - h / 2.0, w, h))
            }
            _ => {
                let (w, h) = (frame.w * t, frame.h * t);
                geom::rect(Rect::new(c.x - w / 2.0, c.y - h / 2.0, w, h))
            }
        };
        clip_convex(&poly, &flatten(&around))
    };
    let shrink = overlap / (frame.w.min(frame.h) / 2.0).max(1.0);
    for i in 0..n {
        let (t0, t1) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
        let color = color_at(&stops, (t0 + t1) / 2.0);
        push_ring(&region(t1), &region(t0 - shrink), color, out);
    }
}

/// The part of a box between distances `a` and `b` along an upright axis.
fn straight_band(f: Rect, cos: f32, sin: f32, a: f32, b: f32) -> Rect {
    let (lo, hi) = if cos + sin > 0.0 { (a, b) } else { (-b, -a) };
    if cos.abs() > sin.abs() {
        Rect::new(lo, f.y, hi - lo, f.h)
    } else {
        Rect::new(f.x, lo, f.w, hi - lo)
    }
}

/// `outer` with `hole` cut out.
fn push_ring(outer: &[Point], hole: &[Point], color: Color, out: &mut Vec<Item>) {
    if outer.len() < 3 {
        return;
    }
    let mut cmds = Vec::with_capacity(outer.len() + hole.len() + 2);
    let mut add = |points: &mut dyn Iterator<Item = &Point>| {
        for (i, p) in points.enumerate() {
            cmds.push(if i == 0 {
                PathCmd::MoveTo(*p)
            } else {
                PathCmd::LineTo(*p)
            });
        }
        cmds.push(PathCmd::Close);
    };
    add(&mut outer.iter());
    if hole.len() >= 3 {
        // Drawn the other way round, so the two cancel out.
        add(&mut hole.iter().rev());
    }
    out.push(Item::Path {
        cmds,
        color,
        stroke: None,
    });
}

/// The outline as straight pieces. All outlines in [`geom`] are one loop.
pub(crate) fn flatten(path: &[PathCmd]) -> Vec<Point> {
    let mut v: Vec<Point> = Vec::new();
    let mix = |a: Point, b: Point, t: f32| Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
    for c in path {
        let from = v.last().copied().unwrap_or_default();
        match *c {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => v.push(p),
            PathCmd::QuadTo(a, p) => v.extend((1..=FLAT).map(|i| {
                let t = i as f32 / FLAT as f32;
                mix(mix(from, a, t), mix(a, p, t), t)
            })),
            PathCmd::CubicTo(a, b, p) => v.extend((1..=FLAT).map(|i| {
                let t = i as f32 / FLAT as f32;
                let (q, r, s) = (mix(from, a, t), mix(a, b, t), mix(b, p, t));
                mix(mix(q, r, t), mix(r, s, t), t)
            })),
            PathCmd::Close => {}
        }
    }
    v
}

/// What is left of a polygon on the side of a line where
/// `x nx + y ny >= d`.
fn clip(poly: &[Point], nx: f32, ny: f32, d: f32) -> Vec<Point> {
    let mut out = Vec::with_capacity(poly.len() + 2);
    let side = |p: &Point| p.x * nx + p.y * ny - d;
    for (i, p) in poly.iter().enumerate() {
        let q = &poly[(i + 1) % poly.len()];
        let (a, b) = (side(p), side(q));
        if a >= 0.0 {
            out.push(*p);
        }
        if (a >= 0.0) != (b >= 0.0) {
            let t = a / (a - b);
            out.push(Point::new(p.x + (q.x - p.x) * t, p.y + (q.y - p.y) * t));
        }
    }
    out
}

/// What is left of a polygon inside a convex one drawn clockwise on the
/// screen.
fn clip_convex(poly: &[Point], convex: &[Point]) -> Vec<Point> {
    let mut left = poly.to_vec();
    for (i, a) in convex.iter().enumerate() {
        let b = &convex[(i + 1) % convex.len()];
        let (nx, ny) = (a.y - b.y, b.x - a.x);
        if nx == 0.0 && ny == 0.0 {
            continue;
        }
        left = clip(&left, nx, ny, a.x * nx + a.y * ny);
        if left.is_empty() {
            break;
        }
    }
    left
}

fn picture(
    p: &PictureFill,
    media: &Media,
    path: &[PathCmd],
    boxed: bool,
    frame: Rect,
    out: &mut Vec<Item>,
) {
    if frame.w <= 0.0 || frame.h <= 0.0 {
        return;
    }
    let parts = if boxed { vec![frame] } else { slabs(path) };
    let mut put = |clip: Rect, image: Rect| {
        out.push(Item::ClippedImage {
            clip,
            image,
            media: p.media.clone(),
        })
    };
    let size = crate::shapes::picture_size(&media.bytes).filter(|s| s.0 > 0 && s.1 > 0);
    if let (true, Some((w, h))) = (p.tile, size) {
        let (w, h) = (w as f32, h as f32);
        let (nx, ny) = ((frame.w / w).ceil(), (frame.h / h).ceil());
        if nx * ny <= MAX_TILES {
            for part in &parts {
                for (i, j) in (0..ny as usize).flat_map(|j| (0..nx as usize).map(move |i| (i, j))) {
                    let tile = Rect::new(frame.x + i as f32 * w, frame.y + j as f32 * h, w, h);
                    if let Some(clip) = overlap(tile, *part) {
                        put(clip, tile);
                    }
                }
            }
            return;
        }
    }
    let image = cropped(frame, p.crop);
    for part in parts {
        put(part, image);
    }
}

/// Where the whole picture goes so that what `crop` leaves fills `frame`.
pub(crate) fn cropped(frame: Rect, crop: ed_model::slides::Crop) -> Rect {
    let part = |v: i32| v as f32 / 100_000.0;
    let (l, t) = (part(crop.left), part(crop.top));
    let w = frame.w / (1.0 - l - part(crop.right)).max(0.001);
    let h = frame.h / (1.0 - t - part(crop.bottom)).max(0.001);
    Rect::new(frame.x - l * w, frame.y - t * h, w, h)
}

fn overlap(a: Rect, b: Rect) -> Option<Rect> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let (r, bt) = ((a.x + a.w).min(b.x + b.w), (a.y + a.h).min(b.y + b.h));
    (r > x && bt > y).then(|| Rect::new(x, y, r - x, bt - y))
}

/// A shape as boxes: thin where its sides slope, one where they are
/// straight.
fn slabs(path: &[PathCmd]) -> Vec<Rect> {
    let poly = flatten(path);
    let (top, bottom) = poly
        .iter()
        .fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.y), b.max(p.y)));
    if poly.len() < 3 || bottom <= top {
        return Vec::new();
    }
    let n = ((bottom - top) as usize).clamp(8, 200);
    let step = (bottom - top) / n as f32;
    let mut out: Vec<Rect> = Vec::new();
    // Boxes the slab above ended with.
    let mut above = 0..0;
    for i in 0..n {
        let y = top + (i as f32 + 0.5) * step;
        let mut xs: Vec<f32> = Vec::new();
        for (k, a) in poly.iter().enumerate() {
            let b = &poly[(k + 1) % poly.len()];
            if (a.y <= y) != (b.y <= y) {
                xs.push(a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y));
            }
        }
        xs.sort_by(f32::total_cmp);
        let spans: Vec<(f32, f32)> = xs.chunks_exact(2).map(|p| (p[0], p[1])).collect();
        let same = spans.len() == above.len()
            && spans
                .iter()
                .zip(&out[above.clone()])
                .all(|(s, r)| (s.0 - r.x).abs() < 0.01 && (s.1 - r.x - r.w).abs() < 0.01);
        if same {
            for r in &mut out[above.clone()] {
                r.h += step;
            }
            continue;
        }
        above = out.len()..out.len() + spans.len();
        let t = top + i as f32 * step;
        out.extend(spans.into_iter().map(|(a, b)| Rect::new(a, t, b - a, step)));
    }
    out
}

/// Where a shadow falls from its shape, slide pixels.
pub(crate) fn shadow_offset(s: &Shadow) -> (f32, f32) {
    let (sin, cos) = (s.direction as f32 / 60_000.0).to_radians().sin_cos();
    let d = px(s.distance);
    (d * cos, d * sin)
}

/// The shadow of a filled outline, not yet moved by [`shadow_offset`].
pub(crate) fn cast(s: &Shadow, rgb: u32, path: &[PathCmd], frame: Rect, boxed: bool) -> Vec<Item> {
    let alpha = s.alpha as f32 / 100_000.0;
    let blur = px(s.blur).max(0.0);
    let n = if blur < 0.5 { 1 } else { SHADOW_LAYERS };
    let c = Point::new(frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
    let mut out = Vec::with_capacity(n);
    let mut covered = 0.0f32;
    for i in 1..=n {
        // Each copy adds what takes the opacity one even step up.
        let total = alpha * i as f32 / n as f32;
        let a = 1.0 - (1.0 - total) / (1.0 - covered).max(1e-3);
        covered = total;
        let grow = if n == 1 {
            0.0
        } else {
            blur * (0.5 - (i - 1) as f32 / (n - 1) as f32)
        };
        let (w, h) = (
            (frame.w + 2.0 * grow).max(0.0),
            (frame.h + 2.0 * grow).max(0.0),
        );
        let cmds = if boxed {
            let r = Rect::new(c.x - w / 2.0, c.y - h / 2.0, w, h);
            geom::rounded(r, grow + blur / 2.0)
        } else {
            let (sx, sy) = (w / frame.w.max(0.01), h / frame.h.max(0.01));
            let at = |p: Point| Point::new(c.x + (p.x - c.x) * sx, c.y + (p.y - c.y) * sy);
            path.iter()
                .map(|c| match *c {
                    PathCmd::MoveTo(p) => PathCmd::MoveTo(at(p)),
                    PathCmd::LineTo(p) => PathCmd::LineTo(at(p)),
                    PathCmd::QuadTo(a, p) => PathCmd::QuadTo(at(a), at(p)),
                    PathCmd::CubicTo(a, b, p) => PathCmd::CubicTo(at(a), at(b), at(p)),
                    PathCmd::Close => PathCmd::Close,
                })
                .collect()
        };
        out.push(Item::Path {
            cmds,
            color: see_through(rgb, a),
            stroke: None,
        });
    }
    out
}

/// The shadow of lines and letters: the same in the shadow's colour.
pub(crate) fn cast_lines(s: &Shadow, rgb: u32, items: &[Item]) -> Vec<Item> {
    let to = see_through(rgb, s.alpha as f32 / 100_000.0);
    let mut out = items.to_vec();
    for i in &mut out {
        match i {
            Item::Rect { color, .. }
            | Item::Line { color, .. }
            | Item::Glyphs { color, .. }
            | Item::Path { color, .. } => *color = to,
            _ => {}
        }
    }
    out
}

/// An outline in dashes, as pieces to stroke; the whole outline when the
/// pattern is solid or unknown.
pub(crate) fn dashes(path: &[PathCmd], name: &str, width: f32) -> Vec<PathCmd> {
    // In line widths, as the file format defines the presets.
    let pattern: &[f32] = match name {
        "dot" | "sysDot" => &[1.0, if name == "dot" { 3.0 } else { 1.0 }],
        "dash" => &[4.0, 3.0],
        "sysDash" => &[3.0, 1.0],
        "lgDash" => &[8.0, 3.0],
        "dashDot" => &[4.0, 3.0, 1.0, 3.0],
        "sysDashDot" => &[3.0, 1.0, 1.0, 1.0],
        "lgDashDot" => &[8.0, 3.0, 1.0, 3.0],
        "sysDashDotDot" => &[3.0, 1.0, 1.0, 1.0, 1.0, 1.0],
        "lgDashDotDot" => &[8.0, 3.0, 1.0, 3.0, 1.0, 3.0],
        _ => return path.to_vec(),
    };
    let mut points = flatten(path);
    if matches!(path.last(), Some(PathCmd::Close)) && !points.is_empty() {
        points.push(points[0]);
    }
    let total: f32 = points
        .windows(2)
        .map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y))
        .sum();
    let unit = width.max(0.75);
    // A very long thin outline stays solid rather than thousands of pieces.
    if total / (pattern.iter().sum::<f32>() * unit) > 2_000.0 {
        return path.to_vec();
    }
    let mut out = Vec::new();
    let (mut k, mut left, mut on) = (0, pattern[0] * unit, true);
    if let Some(p) = points.first() {
        out.push(PathCmd::MoveTo(*p));
    }
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = (b.x - a.x).hypot(b.y - a.y);
        let at = |s: f32| Point::new(a.x + (b.x - a.x) * s / len, a.y + (b.y - a.y) * s / len);
        let mut done = 0.0;
        while len - done > left {
            done += left;
            out.push(if on {
                PathCmd::LineTo(at(done))
            } else {
                PathCmd::MoveTo(at(done))
            });
            on = !on;
            k = (k + 1) % pattern.len();
            left = pattern[k] * unit;
        }
        left -= len - done;
        if on && len > done {
            out.push(PathCmd::LineTo(b));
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
        ((0..n).map(cross).sum::<f32>() / 2.0).abs()
    }

    #[test]
    fn clipping_keeps_the_right_part() {
        let square = [p(0.0, 0.0), p(10.0, 0.0), p(10.0, 10.0), p(0.0, 10.0)];
        // x >= 4 leaves 6 by 10.
        assert_eq!(area(&clip(&square, 1.0, 0.0, 4.0)), 60.0);
        // The triangle x + y >= 10 is half of it.
        assert_eq!(area(&clip(&square, 1.0, 1.0, 10.0)), 50.0);
        assert!(clip(&square, 1.0, 0.0, 11.0).is_empty());
        let inner = flatten(&geom::rect(Rect::new(5.0, 5.0, 20.0, 20.0)));
        assert_eq!(area(&clip_convex(&square, &inner)), 25.0);
    }

    #[test]
    fn an_ellipse_flattens_and_slices_to_its_area() {
        // pi / 4 * 100 * 60 = 4712.4.
        let e = geom::ellipse(Rect::new(10.0, 10.0, 100.0, 60.0));
        assert!((area(&flatten(&e)) - 4712.4).abs() < 30.0);
        let cut: f32 = slabs(&e).iter().map(|r| r.w * r.h).sum();
        assert!((cut - 4712.4).abs() < 40.0, "{cut}");
        // Straight sides need one box.
        assert_eq!(slabs(&geom::rect(Rect::new(0.0, 0.0, 50.0, 90.0))).len(), 1);
    }

    #[test]
    fn dashes_leave_gaps_of_the_named_size() {
        // A 100 px line, 2 px wide: dash 8, gap 6. Pieces start at 0, 14,
        // ... 98, eight of them.
        let line = [PathCmd::MoveTo(p(0.0, 0.0)), PathCmd::LineTo(p(100.0, 0.0))];
        let d = dashes(&line, "dash", 2.0);
        let starts: Vec<f32> = d
            .iter()
            .filter_map(|c| match c {
                PathCmd::MoveTo(q) => Some(q.x),
                _ => None,
            })
            .collect();
        assert_eq!(starts, [0.0, 14.0, 28.0, 42.0, 56.0, 70.0, 84.0, 98.0]);
        assert_eq!(d[1], PathCmd::LineTo(p(8.0, 0.0)));
        assert_eq!(d.last(), Some(&PathCmd::LineTo(p(100.0, 0.0))));
        assert_eq!(dashes(&line, "solid", 2.0), line);
    }
}
