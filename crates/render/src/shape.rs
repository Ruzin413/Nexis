//! Outlines of the preset shapes of Office files, by the name the files give
//! them, for slides, documents and sheets.

use crate::{PathCmd, Point, Rect, rect_path};

/// Bezier handle length for a quarter circle.
const KAPPA: f32 = 0.552_284_8;

fn p(x: f32, y: f32) -> Point {
    Point::new(x, y)
}

fn add_polygon(v: &mut Vec<PathCmd>, points: impl IntoIterator<Item = Point>) {
    for (i, q) in points.into_iter().enumerate() {
        v.push(if i == 0 {
            PathCmd::MoveTo(q)
        } else {
            PathCmd::LineTo(q)
        });
    }
    v.push(PathCmd::Close);
}

fn polygon(points: &[Point]) -> Vec<PathCmd> {
    let mut v = Vec::with_capacity(points.len() + 1);
    add_polygon(&mut v, points.iter().copied());
    v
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

/// A box with corners of radius `rad`, at most half the shorter side.
pub fn rounded(r: Rect, rad: f32) -> Vec<PathCmd> {
    corners(r, [rad; 4], true)
}

/// A box with its corners (from the top left, clockwise) rounded or cut off.
fn corners(r: Rect, size: [f32; 4], round: bool) -> Vec<PathCmd> {
    let most = r.w.min(r.h).max(0.0) / 2.0;
    let [a, b, c, d] = size.map(|s| s.clamp(0.0, most));
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
    let mut v = vec![PathCmd::MoveTo(p(x0 + a, y0))];
    // Each corner: where it starts, the corner itself, where it ends.
    let mut turn = |from: Point, at: Point, to: Point, size: f32| {
        v.push(PathCmd::LineTo(from));
        if size <= 0.0 {
            return;
        }
        let near = |q: Point| p(q.x + (at.x - q.x) * KAPPA, q.y + (at.y - q.y) * KAPPA);
        v.push(match round {
            true => PathCmd::CubicTo(near(from), near(to), to),
            false => PathCmd::LineTo(to),
        });
    };
    turn(p(x1 - b, y0), p(x1, y0), p(x1, y0 + b), b);
    turn(p(x1, y1 - c), p(x1, y1), p(x1 - c, y1), c);
    turn(p(x0 + d, y1), p(x0, y1), p(x0, y1 - d), d);
    turn(p(x0, y0 + a), p(x0, y0), p(x0 + a, y0), a);
    v.push(PathCmd::Close);
    v
}

/// Goes on from `at` along an ellipse with these radii, from the angle
/// `start` by `sweep`, in degrees clockwise from the right, and returns
/// where it ends.
fn arc(v: &mut Vec<PathCmd>, at: Point, rx: f32, ry: f32, start: f32, sweep: f32) -> Point {
    let on = |deg: f32| {
        let (s, c) = deg.to_radians().sin_cos();
        (rx * c, ry * s)
    };
    let (sx, sy) = on(start);
    let c = p(at.x - sx, at.y - sy);
    let n = (sweep.abs() / 90.0).ceil().max(1.0);
    let step = sweep / n;
    let k = 4.0 / 3.0 * (step.to_radians() / 4.0).tan();
    let mut end = at;
    for i in 0..n as usize {
        let (a, b) = (start + step * i as f32, start + step * (i + 1) as f32);
        let ((ax, ay), (bx, by)) = (on(a), on(b));
        let ((dx, dy), (ex, ey)) = (on(a + 90.0), on(b + 90.0));
        end = p(c.x + bx, c.y + by);
        v.push(PathCmd::CubicTo(
            p(c.x + ax + dx * k, c.y + ay + dy * k),
            p(end.x - ex * k, end.y - ey * k),
            end,
        ));
    }
    end
}

/// Points at even angles from the top, every other one at `inner` of the
/// way from the centre when that is given.
fn star(c: Point, rx: f32, ry: f32, n: usize, inner: Option<f32>) -> Vec<PathCmd> {
    let all = if inner.is_some() { 2 * n } else { n };
    let points: Vec<Point> = (0..all)
        .map(|i| {
            let (s, cos) = (i as f32 * std::f32::consts::TAU / all as f32).sin_cos();
            let k = inner.filter(|_| i % 2 == 1).unwrap_or(1.0);
            p(c.x + rx * k * s, c.y - ry * k * cos)
        })
        .collect();
    polygon(&points)
}

/// The path drawn the other way round, to cut a hole.
fn reversed(path: Vec<PathCmd>) -> Vec<PathCmd> {
    let mut ends = Vec::new();
    for c in &path {
        match *c {
            PathCmd::MoveTo(q)
            | PathCmd::LineTo(q)
            | PathCmd::QuadTo(_, q)
            | PathCmd::CubicTo(_, _, q) => ends.push(q),
            PathCmd::Close => {}
        }
    }
    let mut out: Vec<PathCmd> = ends
        .last()
        .map(|q| PathCmd::MoveTo(*q))
        .into_iter()
        .collect();
    for (i, c) in path.iter().enumerate().skip(1).rev() {
        match *c {
            PathCmd::CubicTo(a, b, _) => out.push(PathCmd::CubicTo(b, a, ends[i - 1])),
            PathCmd::QuadTo(a, _) => out.push(PathCmd::QuadTo(a, ends[i - 1])),
            PathCmd::LineTo(_) => out.push(PathCmd::LineTo(ends[i - 1])),
            _ => {}
        }
    }
    out.push(PathCmd::Close);
    out
}

/// The preset `name` in `r`, and whether it is closed, so that it can be
/// filled. `adjust` has the values of its yellow handles as parts of 1, as
/// far as the file sets them. `None` for a preset not known here.
pub fn preset(name: &str, r: Rect, adjust: &[f32]) -> Option<(Vec<PathCmd>, bool)> {
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let c = p(cx, cy);
    let ss = r.w.min(r.h);
    let adj = |i: usize, default: f32| {
        let v = adjust.get(i).copied().unwrap_or(default);
        if v.is_finite() { v } else { default }
    };
    // Along the shorter side, at most `most` of it.
    let part = |i: usize, default: f32, most: f32| ss * adj(i, default).clamp(0.0, most);
    let at = |x: f32, y: f32| p(x0 + r.w * x, y0 + r.h * y);
    let all = |points: &[(f32, f32)]| {
        let points: Vec<Point> = points.iter().map(|q| at(q.0, q.1)).collect();
        polygon(&points)
    };
    let open = |cmds: Vec<PathCmd>| Some((cmds, false));
    let path = match name {
        "rect" | "flowChartProcess" | "actionButtonBlank" => rect_path(r),
        "ellipse" | "flowChartConnector" => ellipse(r),
        "roundRect" => rounded(r, part(0, 0.166_67, 0.5)),
        "flowChartAlternateProcess" => rounded(r, ss * 0.166_67),
        "flowChartTerminator" => rounded(r, ss * 0.5),
        "line" | "straightConnector1" => {
            return open(vec![PathCmd::MoveTo(p(x0, y0)), PathCmd::LineTo(p(x1, y1))]);
        }
        "bentConnector2" => {
            return open(vec![
                PathCmd::MoveTo(p(x0, y0)),
                PathCmd::LineTo(p(x1, y0)),
                PathCmd::LineTo(p(x1, y1)),
            ]);
        }
        "bentConnector3" => {
            let x = x0 + r.w * adj(0, 0.5);
            return open(vec![
                PathCmd::MoveTo(p(x0, y0)),
                PathCmd::LineTo(p(x, y0)),
                PathCmd::LineTo(p(x, y1)),
                PathCmd::LineTo(p(x1, y1)),
            ]);
        }
        "curvedConnector3" => {
            let x = x0 + r.w * adj(0, 0.5);
            return open(vec![
                PathCmd::MoveTo(p(x0, y0)),
                PathCmd::CubicTo(p((x0 + x) / 2.0, y0), p(x, y0 + r.h / 4.0), p(x, cy)),
                PathCmd::CubicTo(p(x, y1 - r.h / 4.0), p((x1 + x) / 2.0, y1), p(x1, y1)),
            ]);
        }
        "arc" => {
            let mut v = vec![PathCmd::MoveTo(p(cx, y0))];
            arc(&mut v, p(cx, y0), r.w / 2.0, r.h / 2.0, 270.0, 90.0);
            return open(v);
        }
        "leftBracket" | "rightBracket" => {
            let d = part(0, 0.083_33, 0.5).min(r.h / 2.0);
            let (far, near) = match name {
                "leftBracket" => (x0, x1),
                _ => (x1, x0),
            };
            let (a, b) = (near + (far - near) * KAPPA, d * (1.0 - KAPPA));
            return open(vec![
                PathCmd::MoveTo(p(near, y0)),
                PathCmd::CubicTo(p(a, y0), p(far, y0 + b), p(far, y0 + d)),
                PathCmd::LineTo(p(far, y1 - d)),
                PathCmd::CubicTo(p(far, y1 - b), p(a, y1), p(near, y1)),
            ]);
        }
        "leftBrace" | "rightBrace" => {
            let d = part(0, 0.083_33, 0.25);
            let mid = y0 + r.h * adj(1, 0.5).clamp(0.0, 1.0);
            let (tip, near) = match name {
                "leftBrace" => (x0, x1),
                _ => (x1, x0),
            };
            let quarter = |a: Point, b: Point, up: bool| {
                // One quarter leaves sideways, the next arrives sideways.
                let k = KAPPA;
                match up {
                    true => PathCmd::CubicTo(
                        p(a.x + (b.x - a.x) * k, a.y),
                        p(b.x, b.y + (a.y - b.y) * k),
                        b,
                    ),
                    false => PathCmd::CubicTo(
                        p(a.x, a.y + (b.y - a.y) * k),
                        p(b.x + (a.x - b.x) * k, b.y),
                        b,
                    ),
                }
            };
            let points = [
                p(near, y0),
                p(cx, y0 + d),
                p(cx, mid - d),
                p(tip, mid),
                p(cx, mid + d),
                p(cx, y1 - d),
                p(near, y1),
            ];
            return open(vec![
                PathCmd::MoveTo(points[0]),
                quarter(points[0], points[1], true),
                PathCmd::LineTo(points[2]),
                quarter(points[2], points[3], false),
                quarter(points[3], points[4], true),
                PathCmd::LineTo(points[5]),
                quarter(points[5], points[6], false),
            ]);
        }
        "triangle" | "flowChartExtract" => {
            let top = adj(0, 0.5).clamp(0.0, 1.0);
            let top = if name == "triangle" { top } else { 0.5 };
            all(&[(top, 0.0), (1.0, 1.0), (0.0, 1.0)])
        }
        "flowChartMerge" => all(&[(0.0, 0.0), (1.0, 0.0), (0.5, 1.0)]),
        "rtTriangle" => all(&[(0.0, 0.0), (1.0, 1.0), (0.0, 1.0)]),
        "diamond" | "flowChartDecision" => all(&[(0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5)]),
        "flowChartCollate" => all(&[(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]),
        "flowChartSort" => {
            let mut v = all(&[(0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5)]);
            v.extend([PathCmd::MoveTo(p(x0, cy)), PathCmd::LineTo(p(x1, cy))]);
            v
        }
        "parallelogram" => {
            let d = part(0, 0.25, r.w / ss.max(1e-3));
            polygon(&[p(x0 + d, y0), p(x1, y0), p(x1 - d, y1), p(x0, y1)])
        }
        "flowChartInputOutput" => all(&[(0.2, 0.0), (1.0, 0.0), (0.8, 1.0), (0.0, 1.0)]),
        "trapezoid" => {
            let d = part(0, 0.25, r.w / 2.0 / ss.max(1e-3));
            polygon(&[p(x0 + d, y0), p(x1 - d, y0), p(x1, y1), p(x0, y1)])
        }
        "flowChartManualOperation" => all(&[(0.0, 0.0), (1.0, 0.0), (0.8, 1.0), (0.2, 1.0)]),
        "flowChartManualInput" => all(&[(0.0, 0.2), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]),
        "flowChartPunchedCard" => {
            all(&[(0.2, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (0.0, 0.2)])
        }
        "flowChartOffpageConnector" => {
            all(&[(0.0, 0.0), (1.0, 0.0), (1.0, 0.8), (0.5, 1.0), (0.0, 0.8)])
        }
        "hexagon" | "flowChartPreparation" => {
            let d = match name {
                "hexagon" => part(0, 0.25, r.w / 2.0 / ss.max(1e-3)),
                _ => r.w * 0.2,
            };
            polygon(&[
                p(x0 + d, y0),
                p(x1 - d, y0),
                p(x1, cy),
                p(x1 - d, y1),
                p(x0 + d, y1),
                p(x0, cy),
            ])
        }
        "octagon" => corners(r, [part(0, 0.292_89, 0.5); 4], false),
        // The point of a regular one is higher than its middle.
        "pentagon" => star(
            p(cx, cy + r.h * 0.052_785),
            r.w * 0.525_73,
            r.h * 0.552_785,
            5,
            None,
        ),
        "star5" => star(
            p(cx, cy + r.h * 0.052_785),
            r.w * 0.525_73,
            r.h * 0.552_785,
            5,
            Some(2.0 * adj(0, 0.190_98).clamp(0.0, 0.5)),
        ),
        "star6" => {
            let inner = 2.0 * adj(0, 0.288_68).clamp(0.0, 0.5);
            star(c, r.w * 0.577_35, r.h / 2.0, 6, Some(inner))
        }
        "star4" | "star8" | "star12" | "star16" | "star24" | "star32" => {
            let n: usize = name[4..].parse().unwrap_or(8);
            let inner = 2.0 * adj(0, if n == 4 { 0.125 } else { 0.375 }).clamp(0.0, 0.5);
            star(c, r.w / 2.0, r.h / 2.0, n, Some(inner))
        }
        "homePlate" | "chevron" => {
            let d = part(0, 0.5, r.w / ss.max(1e-3));
            let mut v = vec![
                p(x0, y0),
                p(x1 - d, y0),
                p(x1, cy),
                p(x1 - d, y1),
                p(x0, y1),
            ];
            if name == "chevron" {
                v.push(p(x0 + d, cy));
            }
            polygon(&v)
        }
        "rightArrow" | "leftArrow" | "upArrow" | "downArrow" | "notchedRightArrow" => {
            let across = matches!(name, "upArrow" | "downArrow");
            let long = if across { r.h } else { r.w };
            let half = adj(0, 0.5).clamp(0.0, 1.0) / 2.0;
            let head = 1.0 - (part(1, 0.5, long / ss.max(1e-3)) / long.max(1e-3)).min(1.0);
            let notch = match name {
                "notchedRightArrow" => (1.0 - head) * half * 2.0,
                _ => 0.0,
            };
            // Pointing right; turned for the others.
            let mut points = vec![
                (0.0, 0.5 - half),
                (head, 0.5 - half),
                (head, 0.0),
                (1.0, 0.5),
                (head, 1.0),
                (head, 0.5 + half),
                (0.0, 0.5 + half),
            ];
            if notch > 0.0 {
                points.push((notch, 0.5));
            }
            for q in &mut points {
                *q = match name {
                    "leftArrow" => (1.0 - q.0, q.1),
                    "downArrow" => (q.1, q.0),
                    "upArrow" => (q.1, 1.0 - q.0),
                    _ => *q,
                };
            }
            all(&points)
        }
        "leftRightArrow" | "upDownArrow" => {
            let up = name == "upDownArrow";
            let long = if up { r.h } else { r.w };
            // The second handle comes first for the upright one.
            let half = adj(0, 0.5).clamp(0.0, 1.0) / 2.0;
            let head = (part(1, 0.5, long / 2.0 / ss.max(1e-3)) / long.max(1e-3)).min(0.5);
            let mut points = [
                (0.0, 0.5),
                (head, 0.0),
                (head, 0.5 - half),
                (1.0 - head, 0.5 - half),
                (1.0 - head, 0.0),
                (1.0, 0.5),
                (1.0 - head, 1.0),
                (1.0 - head, 0.5 + half),
                (head, 0.5 + half),
                (head, 1.0),
            ];
            if up {
                points = points.map(|q| (q.1, q.0));
            }
            all(&points)
        }
        "plus" | "mathPlus" => {
            let (dx, dy) = match name {
                "plus" => (
                    r.w / 2.0 - part(0, 0.25, 0.5),
                    r.h / 2.0 - part(0, 0.25, 0.5),
                ),
                _ => (part(0, 0.2352, 0.7349) / 2.0, part(0, 0.2352, 0.7349) / 2.0),
            };
            let (w, h) = match name {
                "plus" => (r.w / 2.0, r.h / 2.0),
                _ => (r.w * 0.367_45, r.h * 0.367_45),
            };
            polygon(&[
                p(cx - dx, cy - h),
                p(cx + dx, cy - h),
                p(cx + dx, cy - dy),
                p(cx + w, cy - dy),
                p(cx + w, cy + dy),
                p(cx + dx, cy + dy),
                p(cx + dx, cy + h),
                p(cx - dx, cy + h),
                p(cx - dx, cy + dy),
                p(cx - w, cy + dy),
                p(cx - w, cy - dy),
                p(cx - dx, cy - dy),
            ])
        }
        "mathMinus" => {
            let (w, h) = (r.w * 0.7349, r.h * adj(0, 0.2352).clamp(0.0, 1.0));
            rect_path(Rect::new(cx - w / 2.0, cy - h / 2.0, w, h))
        }
        "mathEqual" => {
            let (w, h) = (r.w * 0.7349, r.h * adj(0, 0.2352).clamp(0.0, 0.3674));
            let gap = r.h * adj(1, 0.1176).clamp(0.0, 1.0) / 2.0;
            let mut v = rect_path(Rect::new(cx - w / 2.0, cy - gap - h, w, h));
            v.extend(rect_path(Rect::new(cx - w / 2.0, cy + gap, w, h)));
            v
        }
        "mathMultiply" => {
            let half = part(0, 0.2352, 0.519_65) / 2.0;
            let len = r.w.hypot(r.h).max(1e-3);
            let reach = 0.519_65 * len / 2.0;
            // Two bars along the diagonals.
            let (ux, uy) = (r.w / len, r.h / len);
            // Where the edges of the bars meet, beside and above the centre.
            let (mx, my) = (half / uy.max(1e-3), half / ux.max(1e-3));
            let arm = |sx: f32, sy: f32| {
                let (ex, ey) = (cx + sx * ux * reach, cy + sy * uy * reach);
                let (nx, ny) = (-sy * uy * half, sx * ux * half);
                (p(ex + nx, ey + ny), p(ex - nx, ey - ny))
            };
            let (a, b, d, e) = (
                arm(1.0, -1.0),
                arm(1.0, 1.0),
                arm(-1.0, 1.0),
                arm(-1.0, -1.0),
            );
            polygon(&[
                a.0,
                p(cx + mx, cy),
                b.1,
                b.0,
                p(cx, cy + my),
                d.1,
                d.0,
                p(cx - mx, cy),
                e.1,
                e.0,
                p(cx, cy - my),
                a.1,
            ])
        }
        "snip1Rect" => corners(r, [0.0, part(0, 0.166_67, 0.5), 0.0, 0.0], false),
        "round1Rect" => corners(r, [0.0, part(0, 0.166_67, 0.5), 0.0, 0.0], true),
        "snip2SameRect" | "round2SameRect" => {
            let (a, b) = (part(0, 0.166_67, 0.5), part(1, 0.0, 0.5));
            corners(r, [a, a, b, b], name == "round2SameRect")
        }
        "snip2DiagRect" => {
            let (a, b) = (part(0, 0.0, 0.5), part(1, 0.166_67, 0.5));
            corners(r, [a, b, a, b], false)
        }
        "round2DiagRect" => {
            let (a, b) = (part(0, 0.166_67, 0.5), part(1, 0.0, 0.5));
            corners(r, [a, b, a, b], true)
        }
        "foldedCorner" => {
            let d = part(0, 0.166_67, 0.5);
            let mut v = polygon(&[
                p(x0, y0),
                p(x1, y0),
                p(x1, y1 - d),
                p(x1 - d, y1),
                p(x0, y1),
            ]);
            v.extend([
                PathCmd::MoveTo(p(x1 - d, y1)),
                PathCmd::LineTo(p(x1 - d * 0.8, y1 - d * 0.8)),
                PathCmd::LineTo(p(x1, y1 - d)),
            ]);
            v
        }
        "plaque" => {
            let d = part(0, 0.166_67, 0.5);
            let k = d * KAPPA;
            vec![
                PathCmd::MoveTo(p(x0, y0 + d)),
                PathCmd::CubicTo(p(x0 + k, y0 + d), p(x0 + d, y0 + k), p(x0 + d, y0)),
                PathCmd::LineTo(p(x1 - d, y0)),
                PathCmd::CubicTo(p(x1 - d, y0 + k), p(x1 - k, y0 + d), p(x1, y0 + d)),
                PathCmd::LineTo(p(x1, y1 - d)),
                PathCmd::CubicTo(p(x1 - k, y1 - d), p(x1 - d, y1 - k), p(x1 - d, y1)),
                PathCmd::LineTo(p(x0 + d, y1)),
                PathCmd::CubicTo(p(x0 + d, y1 - k), p(x0 + k, y1 - d), p(x0, y1 - d)),
                PathCmd::Close,
            ]
        }
        "frame" | "donut" => {
            let d = part(0, if name == "frame" { 0.125 } else { 0.25 }, 0.5);
            let hole = Rect::new(x0 + d, y0 + d, r.w - 2.0 * d, r.h - 2.0 * d);
            let form = |r| match name {
                "frame" => rect_path(r),
                _ => ellipse(r),
            };
            let mut v = form(r);
            v.extend(reversed(form(hole)));
            v
        }
        "bevel" => {
            let d = part(0, 0.125, 0.5);
            let mut v = rect_path(r);
            v.extend(rect_path(Rect::new(
                x0 + d,
                y0 + d,
                r.w - 2.0 * d,
                r.h - 2.0 * d,
            )));
            for (a, b) in [
                (p(x0, y0), p(x0 + d, y0 + d)),
                (p(x1, y0), p(x1 - d, y0 + d)),
                (p(x1, y1), p(x1 - d, y1 - d)),
                (p(x0, y1), p(x0 + d, y1 - d)),
            ] {
                v.extend([PathCmd::MoveTo(a), PathCmd::LineTo(b)]);
            }
            v
        }
        "flowChartPredefinedProcess" => {
            let mut v = rect_path(r);
            for x in [x0 + r.w / 8.0, x1 - r.w / 8.0] {
                v.extend([PathCmd::MoveTo(p(x, y0)), PathCmd::LineTo(p(x, y1))]);
            }
            v
        }
        "flowChartInternalStorage" => {
            let mut v = rect_path(r);
            let (x, y) = (x0 + r.w / 8.0, y0 + r.h / 8.0);
            v.extend([PathCmd::MoveTo(p(x, y0)), PathCmd::LineTo(p(x, y1))]);
            v.extend([PathCmd::MoveTo(p(x0, y)), PathCmd::LineTo(p(x1, y))]);
            v
        }
        "flowChartSummingJunction" | "flowChartOr" => {
            let mut v = ellipse(r);
            let (dx, dy) = (r.w / 2.0 * std::f32::consts::FRAC_1_SQRT_2, r.h / 2.0 * std::f32::consts::FRAC_1_SQRT_2);
            let lines = match name {
                "flowChartOr" => [(p(cx, y0), p(cx, y1)), (p(x0, cy), p(x1, cy))],
                _ => [
                    (p(cx - dx, cy - dy), p(cx + dx, cy + dy)),
                    (p(cx + dx, cy - dy), p(cx - dx, cy + dy)),
                ],
            };
            for (a, b) in lines {
                v.extend([PathCmd::MoveTo(a), PathCmd::LineTo(b)]);
            }
            v
        }
        "flowChartDocument" => vec![
            PathCmd::MoveTo(p(x0, y0)),
            PathCmd::LineTo(p(x1, y0)),
            PathCmd::LineTo(at(1.0, 0.802)),
            PathCmd::CubicTo(at(0.5, 0.802), at(0.5, 1.1), at(0.0, 0.934)),
            PathCmd::Close,
        ],
        "flowChartDelay" => {
            let mut v = vec![PathCmd::MoveTo(p(x0, y0)), PathCmd::LineTo(p(cx, y0))];
            arc(&mut v, p(cx, y0), r.w / 2.0, r.h / 2.0, 270.0, 180.0);
            v.extend([PathCmd::LineTo(p(x0, y1)), PathCmd::Close]);
            v
        }
        "can" | "flowChartMagneticDisk" => {
            let d = match name {
                "can" => part(0, 0.25, r.h / 2.0 / ss.max(1e-3)) / 2.0,
                _ => r.h / 6.0,
            };
            let rx = r.w / 2.0;
            let mut v = vec![PathCmd::MoveTo(p(x0, y0 + d))];
            arc(&mut v, p(x0, y0 + d), rx, d, 180.0, 180.0);
            v.push(PathCmd::LineTo(p(x1, y1 - d)));
            arc(&mut v, p(x1, y1 - d), rx, d, 0.0, 180.0);
            v.push(PathCmd::Close);
            // The rim in front.
            v.push(PathCmd::MoveTo(p(x1, y0 + d)));
            arc(&mut v, p(x1, y0 + d), rx, d, 0.0, 180.0);
            v
        }
        "cube" => {
            let d = part(0, 0.25, 1.0);
            let mut v = polygon(&[
                p(x0, y0 + d),
                p(x0 + d, y0),
                p(x1, y0),
                p(x1, y1 - d),
                p(x1 - d, y1),
                p(x0, y1),
            ]);
            v.extend([
                PathCmd::MoveTo(p(x0, y0 + d)),
                PathCmd::LineTo(p(x1 - d, y0 + d)),
                PathCmd::LineTo(p(x1 - d, y1)),
                PathCmd::MoveTo(p(x1 - d, y0 + d)),
                PathCmd::LineTo(p(x1, y0)),
            ]);
            v
        }
        "pie" | "chord" => {
            // From the first angle to the second, in degrees.
            let (a, b) = match name {
                "pie" => (0.0, 270.0),
                _ => (45.0, 270.0),
            };
            let (s, cos) = f32::to_radians(a).sin_cos();
            let from = p(cx + r.w / 2.0 * cos, cy + r.h / 2.0 * s);
            let mut v = vec![PathCmd::MoveTo(from)];
            arc(&mut v, from, r.w / 2.0, r.h / 2.0, a, b - a);
            if name == "pie" {
                v.push(PathCmd::LineTo(c));
            }
            v.push(PathCmd::Close);
            v
        }
        "moon" => {
            let inner = r.w * (1.0 - adj(0, 0.5).clamp(0.0, 0.875));
            let mut v = vec![PathCmd::MoveTo(p(x1, y1))];
            arc(&mut v, p(x1, y1), r.w, r.h / 2.0, 90.0, 180.0);
            arc(&mut v, p(x1, y0), inner, r.h / 2.0, 270.0, -180.0);
            v.push(PathCmd::Close);
            v
        }
        "sun" => {
            let k = adj(0, 0.25).clamp(0.125, 0.468_75);
            let mut v = ellipse(Rect::new(
                x0 + r.w * k,
                y0 + r.h * k,
                r.w * (1.0 - 2.0 * k),
                r.h * (1.0 - 2.0 * k),
            ));
            for i in 0..8 {
                let on = |deg: f32, reach: f32| {
                    let (s, c) = (deg + 45.0 * i as f32).to_radians().sin_cos();
                    p(cx + r.w * reach * c, cy + r.h * reach * s)
                };
                let base = (0.5 - k) * 1.17;
                add_polygon(&mut v, [on(0.0, 0.5), on(13.0, base), on(-13.0, base)]);
            }
            v
        }
        "heart" => {
            let up = p(cx, y0 + r.h / 4.0);
            let top = y0 - r.h / 3.0;
            let (a, b) = (r.w * 10.0 / 48.0, r.w * 49.0 / 48.0);
            vec![
                PathCmd::MoveTo(up),
                PathCmd::CubicTo(p(cx + a, top), p(cx + b, up.y), p(cx, y1)),
                PathCmd::CubicTo(p(cx - b, up.y), p(cx - a, top), up),
                PathCmd::Close,
            ]
        }
        "lightningBolt" => {
            let points = [
                (8472, 0),
                (12860, 6080),
                (11050, 6797),
                (16577, 12007),
                (14767, 12877),
                (21600, 21600),
                (10012, 14915),
                (12222, 13987),
                (5022, 9705),
                (7602, 8382),
                (0, 3890),
            ];
            all(&points.map(|(x, y)| (x as f32 / 21600.0, y as f32 / 21600.0)))
        }
        "smileyFace" => {
            let mut v = ellipse(r);
            for x in [0.345, 0.655] {
                let (w, h) = (r.w * 0.104, r.h * 0.104);
                let q = at(x, 0.35);
                v.extend(ellipse(Rect::new(q.x - w / 2.0, q.y - h / 2.0, w, h)));
            }
            let smile = 0.35 * adj(0, 0.046_53) / 0.046_53;
            v.extend([
                PathCmd::MoveTo(at(0.23, 0.7175)),
                PathCmd::CubicTo(
                    at(0.38, 0.7175 + smile * 0.45),
                    at(0.62, 0.7175 + smile * 0.45),
                    at(0.77, 0.7175),
                ),
            ]);
            v
        }
        "cloud" | "cloudCallout" => {
            // Radii and angles on a grid of 43200, as the format has them.
            const ARCS: [(f32, f32, f32, f32); 11] = [
                (6753.0, 9190.0, -11429249.0, 7426832.0),
                (5333.0, 7267.0, -8646143.0, 5396714.0),
                (4365.0, 5945.0, -8748475.0, 5983381.0),
                (4857.0, 6595.0, -7859164.0, 7034504.0),
                (5333.0, 7273.0, -4722533.0, 6541615.0),
                (6775.0, 9220.0, -2776035.0, 7816140.0),
                (5785.0, 7867.0, 37501.0, 6842000.0),
                (6752.0, 9215.0, 1347096.0, 6910353.0),
                (7720.0, 10543.0, 3974558.0, 4542661.0),
                (4360.0, 5918.0, -16496525.0, 8804134.0),
                (4345.0, 5945.0, -14809710.0, 9151131.0),
            ];
            let (sx, sy) = (r.w / 43200.0, r.h / 43200.0);
            let mut end = p(x0 + 3900.0 * sx, y0 + 14370.0 * sy);
            let mut v = vec![PathCmd::MoveTo(end)];
            for (rx, ry, start, sweep) in ARCS {
                // The format measures them on the ellipse as it is seen.
                end = arc(
                    &mut v,
                    end,
                    rx * sx,
                    ry * sy,
                    start / 60000.0,
                    sweep / 60000.0,
                );
            }
            v.push(PathCmd::Close);
            if name == "cloudCallout" {
                let tip = p(cx + r.w * adj(0, -0.208_33), cy + r.h * adj(1, 0.625));
                for (k, size) in [(0.0, 0.0417), (0.25, 0.0833), (0.55, 0.125)] {
                    let s = ss * size;
                    let to = p(
                        tip.x + (cx - tip.x) * k * 0.6,
                        tip.y + (cy - tip.y) * k * 0.6,
                    );
                    v.extend(ellipse(Rect::new(to.x - s / 2.0, to.y - s / 2.0, s, s)));
                }
            }
            v
        }
        "wedgeRectCallout" | "wedgeRoundRectCallout" => {
            let (ax, ay) = (adj(0, -0.208_33), adj(1, 0.625));
            let tip = p(cx + r.w * ax, cy + r.h * ay);
            // The side the tip is on, and the half of it nearer to the tip.
            let below = ay.abs() >= ax.abs();
            let near = |v: f32| if v < 0.0 { (2.0, 5.0) } else { (7.0, 10.0) };
            let rad = match name {
                "wedgeRectCallout" => 0.0,
                _ => part(2, 0.166_67, 0.5),
            };
            let (from, to) = near(if below { ax } else { ay });
            let mut v = corners(r, [rad; 4], true);
            let mut wedge = match below {
                true => {
                    let y = if ay < 0.0 { y0 } else { y1 };
                    [
                        p(x0 + r.w * to / 12.0, y),
                        tip,
                        p(x0 + r.w * from / 12.0, y),
                    ]
                }
                false => {
                    let x = if ax < 0.0 { x0 } else { x1 };
                    [
                        p(x, y0 + r.h * from / 12.0),
                        tip,
                        p(x, y0 + r.h * to / 12.0),
                    ]
                }
            };
            if (below && ay < 0.0) || (!below && ax < 0.0) {
                wedge.reverse();
            }
            // Into the side it belongs to: top, right, bottom or left.
            let side = match (below, ay < 0.0, ax < 0.0) {
                (true, true, _) => 0,
                (false, _, false) => 1,
                (true, false, _) => 2,
                (false, _, true) => 3,
            };
            let step = if rad > 0.0 { 2 } else { 1 };
            let points = wedge.map(PathCmd::LineTo);
            v.splice(1 + side * step..1 + side * step, points);
            v
        }
        "wedgeEllipseCallout" => {
            let tip = p(cx + r.w * adj(0, -0.208_33), cy + r.h * adj(1, 0.625));
            let (rx, ry) = (r.w / 2.0, r.h / 2.0);
            let angle = ((tip.y - cy) * rx).atan2((tip.x - cx) * ry).to_degrees();
            let (s, cos) = (angle + 11.0).to_radians().sin_cos();
            let from = p(cx + rx * cos, cy + ry * s);
            let mut v = vec![PathCmd::MoveTo(from)];
            arc(&mut v, from, rx, ry, angle + 11.0, 338.0);
            v.extend([PathCmd::LineTo(tip), PathCmd::Close]);
            v
        }
        _ => return None,
    };
    Some((path, true))
}

/// The part of the box of a preset that its text is in.
pub fn text_area(name: &str, r: Rect, adjust: &[f32]) -> Rect {
    let ss = r.w.min(r.h);
    let first = |default: f32| adjust.first().copied().unwrap_or(default);
    let inside = |l: f32, t: f32, right: f32, b: f32| {
        Rect::new(
            r.x + r.w * l,
            r.y + r.h * t,
            r.w * (right - l),
            r.h * (b - t),
        )
    };
    let by = |d: f32| Rect::new(r.x + d, r.y + d, r.w - 2.0 * d, r.h - 2.0 * d);
    // What a quarter circle leaves of its corner.
    const ROUND: f32 = 0.292_89;
    match name {
        "ellipse"
        | "flowChartConnector"
        | "wedgeEllipseCallout"
        | "donut"
        | "smileyFace"
        | "flowChartSummingJunction"
        | "flowChartOr" => {
            let d = ROUND / 2.0;
            inside(d, d, 1.0 - d, 1.0 - d)
        }
        "roundRect" => by(ss * first(0.166_67).clamp(0.0, 0.5) * ROUND),
        "flowChartAlternateProcess" | "wedgeRoundRectCallout" => by(ss * 0.166_67 * ROUND),
        "triangle" => inside(0.25, 0.5, 0.75, 1.0),
        "rtTriangle" => inside(1.0 / 12.0, 7.0 / 12.0, 7.0 / 12.0, 11.0 / 12.0),
        "diamond" | "flowChartDecision" => inside(0.25, 0.25, 0.75, 0.75),
        "cloud" | "cloudCallout" => inside(0.069, 0.169, 0.733, 0.802),
        "heart" => inside(1.0 / 6.0, 0.25, 5.0 / 6.0, 2.0 / 3.0),
        "frame" => by(ss * first(0.125).clamp(0.0, 0.5)),
        "bevel" => by(ss * first(0.125).clamp(0.0, 0.5)),
        "octagon" => by(ss * first(ROUND).clamp(0.0, 0.5) / 2.0),
        "can" | "cube" => {
            let d = ss * first(0.25).clamp(0.0, 1.0);
            let right = if name == "cube" { d } else { 0.0 };
            Rect::new(r.x, r.y + d, r.w - right, r.h - d)
        }
        "star5" => inside(0.309, 0.382, 0.691, 0.764),
        "pentagon" => inside(0.191, 0.236, 0.809, 1.0),
        "rightArrow" | "leftArrow" | "leftRightArrow" => {
            let half = first(0.5).clamp(0.0, 1.0) / 2.0;
            inside(0.0, 0.5 - half, 1.0, 0.5 + half)
        }
        "upArrow" | "downArrow" | "upDownArrow" => {
            let half = first(0.5).clamp(0.0, 1.0) / 2.0;
            inside(0.5 - half, 0.0, 0.5 + half, 1.0)
        }
        "foldedCorner" => {
            let d = ss * first(0.166_67).clamp(0.0, 0.5);
            Rect::new(r.x, r.y, r.w, r.h - d)
        }
        "plus" => {
            let d = first(0.25).clamp(0.0, 0.5) * ss;
            let (x, y) = if r.w > r.h { (0.0, d) } else { (d, 0.0) };
            Rect::new(r.x + x, r.y + y, r.w - 2.0 * x, r.h - 2.0 * y)
        }
        _ => r,
    }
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

    fn close(a: Point, b: Point) -> bool {
        (a.x - b.x).abs() < 0.01 && (a.y - b.y).abs() < 0.01
    }

    const KNOWN: &[&str] = &[
        "rect",
        "roundRect",
        "ellipse",
        "line",
        "straightConnector1",
        "bentConnector2",
        "bentConnector3",
        "curvedConnector3",
        "arc",
        "leftBracket",
        "rightBracket",
        "leftBrace",
        "rightBrace",
        "triangle",
        "rtTriangle",
        "diamond",
        "parallelogram",
        "trapezoid",
        "hexagon",
        "octagon",
        "pentagon",
        "star4",
        "star5",
        "star6",
        "star8",
        "star12",
        "star16",
        "star24",
        "star32",
        "homePlate",
        "chevron",
        "rightArrow",
        "leftArrow",
        "upArrow",
        "downArrow",
        "notchedRightArrow",
        "leftRightArrow",
        "upDownArrow",
        "plus",
        "mathPlus",
        "mathMinus",
        "mathEqual",
        "mathMultiply",
        "snip1Rect",
        "snip2SameRect",
        "snip2DiagRect",
        "round1Rect",
        "round2SameRect",
        "round2DiagRect",
        "foldedCorner",
        "plaque",
        "frame",
        "donut",
        "bevel",
        "can",
        "cube",
        "pie",
        "chord",
        "moon",
        "sun",
        "heart",
        "lightningBolt",
        "smileyFace",
        "cloud",
        "flowChartProcess",
        "flowChartAlternateProcess",
        "flowChartDecision",
        "flowChartInputOutput",
        "flowChartPredefinedProcess",
        "flowChartInternalStorage",
        "flowChartDocument",
        "flowChartTerminator",
        "flowChartPreparation",
        "flowChartManualInput",
        "flowChartManualOperation",
        "flowChartConnector",
        "flowChartOffpageConnector",
        "flowChartPunchedCard",
        "flowChartSummingJunction",
        "flowChartOr",
        "flowChartCollate",
        "flowChartSort",
        "flowChartExtract",
        "flowChartMerge",
        "flowChartDelay",
        "flowChartMagneticDisk",
    ];

    #[test]
    fn presets_fill_their_box_and_do_not_leave_it() {
        let r = Rect::new(10.0, 20.0, 120.0, 80.0);
        for name in KNOWN {
            let (path, _) = preset(name, r, &[]).unwrap_or_else(|| panic!("{name}"));
            for q in ends(&path) {
                let near = Rect::new(r.x - 1.5, r.y - 1.5, r.w + 3.0, r.h + 3.0);
                assert!(near.contains(q), "{name}: {q:?}");
            }
            if name.starts_with("math") || ["arc", "heart", "chord"].contains(name) {
                continue;
            }
            let b = path_bounds(&path).unwrap();
            assert!(b.w > r.w * 0.95 && b.h > r.h * 0.85, "{name}: {b:?}");
        }
        assert!(preset("noSuchShape", r, &[]).is_none());
        // Callouts have a tip outside, below the left part.
        for name in [
            "wedgeRectCallout",
            "wedgeRoundRectCallout",
            "wedgeEllipseCallout",
        ] {
            let (path, _) = preset(name, r, &[]).unwrap();
            let tip = p(10.0 + 120.0 * 0.291_67, 20.0 + 80.0 * 1.125);
            assert!(ends(&path).iter().any(|q| close(*q, tip)), "{name}");
        }
    }

    #[test]
    fn outlines_are_where_the_format_says() {
        let r = Rect::new(0.0, 0.0, 100.0, 100.0);
        let points = |name: &str, adj: &[f32]| ends(&preset(name, r, adj).unwrap().0);
        // The head of an arrow is half the shorter side, its shaft half the
        // height.
        assert_eq!(
            points("rightArrow", &[]),
            [
                p(0.0, 25.0),
                p(50.0, 25.0),
                p(50.0, 0.0),
                p(100.0, 50.0),
                p(50.0, 100.0),
                p(50.0, 75.0),
                p(0.0, 75.0)
            ]
        );
        assert_eq!(points("upArrow", &[])[3], p(50.0, 0.0));
        // A regular star: its points lie on a pentagon that fills the box.
        let star = points("star5", &[]);
        for (i, want) in [
            (0, p(50.0, 0.0)),
            (2, p(100.0, 38.197)),
            (4, p(80.902, 100.0)),
        ] {
            assert!(close(star[i], want), "{:?} is not {want:?}", star[i]);
        }
        // Its inner corners are where the sides cross.
        assert!(close(star[1], p(61.803, 38.197)), "{:?}", star[1]);
        // A handle dragged to the end makes a round end.
        let round = points("roundRect", &[0.5]);
        assert_eq!(round[0], p(50.0, 0.0));
        let mut square = points("rect", &[]);
        square.push(p(0.0, 0.0));
        assert_eq!(points("roundRect", &[0.0]), square);
    }

    #[test]
    fn the_cloud_closes() {
        let (path, _) = preset("cloud", Rect::new(0.0, 0.0, 432.0, 432.0), &[]).unwrap();
        let ends = ends(&path);
        let (a, b) = (ends[0], ends[ends.len() - 1]);
        assert!((a.x - b.x).hypot(a.y - b.y) < 6.0, "{a:?} {b:?}");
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
    fn a_hole_is_drawn_the_other_way_round() {
        let cut = reversed(rect_path(Rect::new(0.0, 0.0, 10.0, 5.0)));
        assert_eq!(
            ends(&cut),
            [p(0.0, 5.0), p(10.0, 5.0), p(10.0, 0.0), p(0.0, 0.0)]
        );
        assert_eq!(cut.last(), Some(&PathCmd::Close));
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
