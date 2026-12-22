//! Outlines and boxes that everything drawn can need. The preset shapes of
//! Office files are in `ed-shapes`.

use crate::{PathCmd, Point, Rect};

/// Bezier handle length for a quarter circle.
const KAPPA: f32 = 0.552_284_8;

fn p(x: f32, y: f32) -> Point {
    Point::new(x, y)
}

pub fn ellipse(r: Rect) -> Vec<PathCmd> {
    let (cx, cy, rx, ry) = (r.x + r.w / 2.0, r.y + r.h / 2.0, r.w / 2.0, r.h / 2.0);
    let (kx, ky) = (rx * KAPPA, ry * KAPPA);
    vec![
        PathCmd::MoveTo(p(cx + rx, cy)),
        PathCmd::CubicTo(p(cx + rx, cy + ky), p(cx + kx, cy + ry), p(cx, cy + ry)),
        PathCmd::CubicTo(p(cx - kx, cy + ry), p(cx - rx, cy + ky), p(cx - rx, cy)),
        PathCmd::CubicTo(p(cx - rx, cy - ky), p(cx - kx, cy - ry), p(cx, cy - ry)),
        PathCmd::CubicTo(p(cx + kx, cy - ry), p(cx + rx, cy - ky), p(cx + rx, cy)),
        PathCmd::Close,
    ]
}

/// A box with round corners of the radius `rad`, or as round as there is
/// room for.
pub fn rounded(r: Rect, rad: f32) -> Vec<PathCmd> {
    let rad = rad.clamp(0.0, r.w.min(r.h).max(0.0) / 2.0);
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
    let mut v = vec![PathCmd::MoveTo(p(x0 + rad, y0))];
    // Each corner: where it starts, the corner itself, where it ends.
    let mut turn = |from: Point, at: Point, to: Point| {
        v.push(PathCmd::LineTo(from));
        if rad > 0.0 {
            let near = |q: Point| p(q.x + (at.x - q.x) * KAPPA, q.y + (at.y - q.y) * KAPPA);
            v.push(PathCmd::CubicTo(near(from), near(to), to));
        }
    };
    turn(p(x1 - rad, y0), p(x1, y0), p(x1, y0 + rad));
    turn(p(x1, y1 - rad), p(x1, y1), p(x1 - rad, y1));
    turn(p(x0 + rad, y1), p(x0, y1), p(x0, y1 - rad));
    turn(p(x0, y0 + rad), p(x0, y0), p(x0 + rad, y0));
    v.push(PathCmd::Close);
    v
}

/// Where the whole picture goes so that the part left between `cut` (left,
/// top, right and bottom, as parts of its size) fills `frame`.
pub fn uncropped(frame: Rect, cut: [f32; 4]) -> Rect {
    let [l, t, r, b] = cut;
    let w = frame.w / (1.0 - l - r).max(0.001);
    let h = frame.h / (1.0 - t - b).max(0.001);
    Rect::new(frame.x - l * w, frame.y - t * h, w, h)
}

/// The upright box around `r` turned by `degrees` about its centre.
pub fn turned_bounds(r: Rect, degrees: f32) -> Rect {
    let (s, c) = degrees.to_radians().sin_cos();
    let w = (r.w * c).abs() + (r.h * s).abs();
    let h = (r.w * s).abs() + (r.h * c).abs();
    Rect::new(r.x + (r.w - w) / 2.0, r.y + (r.h - h) / 2.0, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path_bounds;

    fn ends(path: &[PathCmd]) -> Vec<Point> {
        path.iter()
            .filter_map(|c| match c {
                PathCmd::MoveTo(q) | PathCmd::LineTo(q) => Some(*q),
                PathCmd::QuadTo(_, q) | PathCmd::CubicTo(_, _, q) => Some(*q),
                PathCmd::Close => None,
            })
            .collect()
    }

    #[test]
    fn corners_are_as_round_as_there_is_room_for() {
        let r = Rect::new(0.0, 0.0, 100.0, 40.0);
        let path = rounded(r, 500.0);
        assert_eq!(
            ends(&path)[..3],
            [p(20.0, 0.0), p(80.0, 0.0), p(100.0, 20.0)]
        );
        assert_eq!(path_bounds(&path), Some(r));
        let square = ends(&rounded(r, 0.0));
        assert_eq!(
            square,
            [
                p(0.0, 0.0),
                p(100.0, 0.0),
                p(100.0, 40.0),
                p(0.0, 40.0),
                p(0.0, 0.0)
            ]
        );
    }

    #[test]
    fn an_ellipse_passes_through_the_box_midpoints() {
        assert_eq!(
            ends(&ellipse(Rect::new(0.0, 0.0, 40.0, 20.0))),
            [
                p(40.0, 10.0),
                p(20.0, 20.0),
                p(0.0, 10.0),
                p(20.0, 0.0),
                p(40.0, 10.0)
            ]
        );
    }

    #[test]
    fn crops_and_turns() {
        // A quarter cut off at the left and a half at the bottom.
        let whole = uncropped(Rect::new(10.0, 10.0, 75.0, 50.0), [0.25, 0.0, 0.0, 0.5]);
        assert_eq!(whole, Rect::new(-15.0, 10.0, 100.0, 100.0));
        let b = turned_bounds(Rect::new(0.0, 0.0, 100.0, 40.0), 90.0);
        assert!((b.x - 30.0).abs() < 1e-3 && (b.y + 30.0).abs() < 1e-3);
        assert!((b.w - 40.0).abs() < 1e-3 && (b.h - 100.0).abs() < 1e-3);
    }
}
