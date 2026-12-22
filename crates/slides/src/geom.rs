//! Outlines of preset shapes in a box. Presets not listed here are drawn
//! as their box.

use ed_model::slides::Geometry;
use ed_render::{PathCmd, Point, Rect};

/// Bezier handle length for a quarter circle.
const KAPPA: f32 = 0.552_284_8;

fn p(x: f32, y: f32) -> Point {
    Point::new(x, y)
}

fn polygon(points: &[Point]) -> Vec<PathCmd> {
    let mut v = Vec::with_capacity(points.len() + 1);
    for (i, q) in points.iter().enumerate() {
        v.push(if i == 0 {
            PathCmd::MoveTo(*q)
        } else {
            PathCmd::LineTo(*q)
        });
    }
    v.push(PathCmd::Close);
    v
}

pub fn rect(r: Rect) -> Vec<PathCmd> {
    polygon(&[
        p(r.x, r.y),
        p(r.x + r.w, r.y),
        p(r.x + r.w, r.y + r.h),
        p(r.x, r.y + r.h),
    ])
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

/// PowerPoint's default corner: a sixth of the shorter side.
pub fn round_rect(r: Rect) -> Vec<PathCmd> {
    rounded(r, r.w.min(r.h) * 0.166_67)
}

/// A box with corners of radius `rad`, at most half the shorter side.
pub fn rounded(r: Rect, rad: f32) -> Vec<PathCmd> {
    let rad = rad.clamp(0.0, r.w.min(r.h).max(0.0) / 2.0);
    let k = rad * (1.0 - KAPPA);
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
    vec![
        PathCmd::MoveTo(p(x0 + rad, y0)),
        PathCmd::LineTo(p(x1 - rad, y0)),
        PathCmd::CubicTo(p(x1 - k, y0), p(x1, y0 + k), p(x1, y0 + rad)),
        PathCmd::LineTo(p(x1, y1 - rad)),
        PathCmd::CubicTo(p(x1, y1 - k), p(x1 - k, y1), p(x1 - rad, y1)),
        PathCmd::LineTo(p(x0 + rad, y1)),
        PathCmd::CubicTo(p(x0 + k, y1), p(x0, y1 - k), p(x0, y1 - rad)),
        PathCmd::LineTo(p(x0, y0 + rad)),
        PathCmd::CubicTo(p(x0, y0 + k), p(x0 + k, y0), p(x0 + rad, y0)),
        PathCmd::Close,
    ]
}

/// The outline of `g` in `r`, and whether it is closed (can be filled).
pub fn outline(g: &Geometry, r: Rect) -> (Vec<PathCmd>, bool) {
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let path = match g {
        Geometry::Ellipse => ellipse(r),
        Geometry::RoundRect => round_rect(r),
        Geometry::Line => {
            return (
                vec![PathCmd::MoveTo(p(x0, y0)), PathCmd::LineTo(p(x1, y1))],
                false,
            );
        }
        Geometry::Preset(name) => match name.as_str() {
            "triangle" => polygon(&[p(cx, y0), p(x1, y1), p(x0, y1)]),
            "rtTriangle" => polygon(&[p(x0, y0), p(x1, y1), p(x0, y1)]),
            "diamond" | "flowChartDecision" => {
                polygon(&[p(cx, y0), p(x1, cy), p(cx, y1), p(x0, cy)])
            }
            "parallelogram" => {
                let d = r.w.min(r.h) * 0.25;
                polygon(&[p(x0 + d, y0), p(x1, y0), p(x1 - d, y1), p(x0, y1)])
            }
            "trapezoid" => {
                let d = r.w.min(r.h) * 0.25;
                polygon(&[p(x0 + d, y0), p(x1 - d, y0), p(x1, y1), p(x0, y1)])
            }
            "hexagon" => {
                let d = r.w.min(r.h) * 0.25;
                polygon(&[
                    p(x0 + d, y0),
                    p(x1 - d, y0),
                    p(x1, cy),
                    p(x1 - d, y1),
                    p(x0 + d, y1),
                    p(x0, cy),
                ])
            }
            "pentagon" | "homePlate" => {
                let d = r.w.min(r.h) * 0.5;
                polygon(&[
                    p(x0, y0),
                    p(x1 - d, y0),
                    p(x1, cy),
                    p(x1 - d, y1),
                    p(x0, y1),
                ])
            }
            "chevron" => {
                let d = r.w.min(r.h) * 0.5;
                polygon(&[
                    p(x0, y0),
                    p(x1 - d, y0),
                    p(x1, cy),
                    p(x1 - d, y1),
                    p(x0, y1),
                    p(x0 + d, cy),
                ])
            }
            "rightArrow" => {
                let head = r.w.min(r.h) * 0.5;
                let (t, b) = (y0 + r.h * 0.25, y0 + r.h * 0.75);
                polygon(&[
                    p(x0, t),
                    p(x1 - head, t),
                    p(x1 - head, y0),
                    p(x1, cy),
                    p(x1 - head, y1),
                    p(x1 - head, b),
                    p(x0, b),
                ])
            }
            "leftArrow" => {
                let head = r.w.min(r.h) * 0.5;
                let (t, b) = (y0 + r.h * 0.25, y0 + r.h * 0.75);
                polygon(&[
                    p(x1, t),
                    p(x0 + head, t),
                    p(x0 + head, y0),
                    p(x0, cy),
                    p(x0 + head, y1),
                    p(x0 + head, b),
                    p(x1, b),
                ])
            }
            "plus" | "mathPlus" => {
                let d = r.w.min(r.h) * 0.25;
                polygon(&[
                    p(x0 + d, y0),
                    p(x1 - d, y0),
                    p(x1 - d, y0 + d),
                    p(x1, y0 + d),
                    p(x1, y1 - d),
                    p(x1 - d, y1 - d),
                    p(x1 - d, y1),
                    p(x0 + d, y1),
                    p(x0 + d, y1 - d),
                    p(x0, y1 - d),
                    p(x0, y0 + d),
                    p(x0 + d, y0 + d),
                ])
            }
            "flowChartTerminator" => round_rect(r),
            "flowChartConnector" => ellipse(r),
            _ => rect(r),
        },
        Geometry::Rect | Geometry::Custom => rect(r),
    };
    (path, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ellipse_passes_through_the_box_midpoints() {
        let path = ellipse(Rect::new(0.0, 0.0, 40.0, 20.0));
        let ends: Vec<Point> = path
            .iter()
            .filter_map(|c| match c {
                PathCmd::MoveTo(q) => Some(*q),
                PathCmd::CubicTo(_, _, q) => Some(*q),
                _ => None,
            })
            .collect();
        assert_eq!(
            ends,
            vec![
                p(40.0, 10.0),
                p(20.0, 20.0),
                p(0.0, 10.0),
                p(20.0, 0.0),
                p(40.0, 10.0)
            ]
        );
    }

    #[test]
    fn lines_are_open_and_others_closed() {
        let r = Rect::new(10.0, 10.0, 100.0, 50.0);
        let (path, closed) = outline(&Geometry::Line, r);
        assert!(!closed);
        assert_eq!(
            path,
            vec![
                PathCmd::MoveTo(p(10.0, 10.0)),
                PathCmd::LineTo(p(110.0, 60.0))
            ]
        );
        let (tri, closed) = outline(&Geometry::Preset("triangle".into()), r);
        assert!(closed);
        assert_eq!(tri[0], PathCmd::MoveTo(p(60.0, 10.0)));
        // An unknown preset is its box.
        assert_eq!(outline(&Geometry::Preset("cloud".into()), r).0, rect(r));
    }
}
