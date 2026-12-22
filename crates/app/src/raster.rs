//! Antialiased coverage rasteriser for glyph outlines, and the image encoding
//! GPUI accepts for them.
//!
//! Exact area coverage per pixel: each edge adds its signed area to an
//! accumulation row, and a running sum gives the coverage. Overlapping contours
//! with the same direction stay filled (non-zero), as fonts expect.

use ed_render::{PathCmd, Point};

/// Larger glyph images are refused rather than allocated.
pub const MAX_SIDE: u32 = 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Mask {
    /// Device pixel of the mask's top-left corner, relative to the outline's origin.
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    /// One byte per pixel, rows top to bottom.
    pub alpha: Vec<u8>,
}

/// Rasterise an outline given in device pixels, moved by `(dx, dy)` first.
/// `None` for an empty, non-finite or oversized outline.
pub fn rasterize(cmds: &[PathCmd], dx: f32, dy: f32) -> Option<Mask> {
    let lines = flatten(cmds, dx, dy);
    let (mut min, mut max) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
    for &(a, b) in &lines {
        for p in [a, b] {
            if !p.x.is_finite() || !p.y.is_finite() {
                return None;
            }
            min = (min.0.min(p.x), min.1.min(p.y));
            max = (max.0.max(p.x), max.1.max(p.y));
        }
    }
    if lines.is_empty() {
        return None;
    }
    let (left, top) = (min.0.floor(), min.1.floor());
    let (w, h) = (max.0.ceil() - left, max.1.ceil() - top);
    if !(1.0..=MAX_SIDE as f32).contains(&w) || !(1.0..=MAX_SIDE as f32).contains(&h) {
        return None;
    }
    let (w, h) = (w as usize, h as usize);
    let stride = w + 2;
    let mut acc = vec![0f32; stride * h];
    for (a, b) in lines {
        let a = Point {
            x: a.x - left,
            y: a.y - top,
        };
        let b = Point {
            x: b.x - left,
            y: b.y - top,
        };
        add_line(&mut acc, stride, h, a, b);
    }
    let mut alpha = Vec::with_capacity(w * h);
    for row in acc.chunks_exact(stride) {
        let mut sum = 0.0;
        for &a in &row[..w] {
            sum += a;
            alpha.push((sum.abs().min(1.0) * 255.0 + 0.5) as u8);
        }
    }
    Some(Mask {
        left: left as i32,
        top: top as i32,
        width: w as u32,
        height: h as u32,
        alpha,
    })
}

fn flatten(cmds: &[PathCmd], dx: f32, dy: f32) -> Vec<(Point, Point)> {
    let moved = cmds.iter().map(|cmd| {
        cmd.map(|p| Point {
            x: p.x + dx,
            y: p.y + dy,
        })
    });
    let mut lines = Vec::new();
    for line in polylines(moved) {
        lines.extend(line.points.windows(2).map(|w| (w[0], w[1])));
        if let (Some(&first), Some(&last)) = (line.points.first(), line.points.last())
            && first != last
        {
            lines.push((last, first));
        }
    }
    lines
}

/// One subpath with its curves turned into straight pieces.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Polyline {
    pub points: Vec<Point>,
    pub closed: bool,
}

/// The subpaths of an outline in device pixels.
pub fn polylines(cmds: impl IntoIterator<Item = PathCmd>) -> Vec<Polyline> {
    let mut lines = Vec::new();
    let mut now = Polyline::default();
    let mut start = Point::default();
    for cmd in cmds {
        let cur = now.points.last().copied().unwrap_or(start);
        if now.points.is_empty() && !matches!(cmd, PathCmd::MoveTo(_) | PathCmd::Close) {
            now.points.push(start);
        }
        match cmd {
            PathCmd::MoveTo(p) => {
                if now.points.len() > 1 {
                    lines.push(std::mem::take(&mut now));
                }
                now.points.clear();
                now.points.push(p);
                start = p;
            }
            PathCmd::LineTo(p) => now.points.push(p),
            PathCmd::QuadTo(c, p) => {
                let dev = len(cur.x - 2.0 * c.x + p.x, cur.y - 2.0 * c.y + p.y);
                let n = segments(dev * 1.25);
                now.points.extend((1..=n).map(|i| {
                    let t = i as f32 / n as f32;
                    let u = 1.0 - t;
                    Point {
                        x: u * u * cur.x + 2.0 * u * t * c.x + t * t * p.x,
                        y: u * u * cur.y + 2.0 * u * t * c.y + t * t * p.y,
                    }
                }));
            }
            PathCmd::CubicTo(c1, c2, p) => {
                let dev = len(cur.x - 2.0 * c1.x + c2.x, cur.y - 2.0 * c1.y + c2.y)
                    .max(len(c1.x - 2.0 * c2.x + p.x, c1.y - 2.0 * c2.y + p.y));
                let n = segments(dev * 7.5);
                now.points.extend((1..=n).map(|i| {
                    let t = i as f32 / n as f32;
                    let u = 1.0 - t;
                    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                    Point {
                        x: a * cur.x + b * c1.x + c * c2.x + d * p.x,
                        y: a * cur.y + b * c1.y + c * c2.y + d * p.y,
                    }
                }));
            }
            PathCmd::Close => {
                if now.points.len() > 1 {
                    now.closed = true;
                    lines.push(std::mem::take(&mut now));
                }
                now.points.clear();
            }
        }
    }
    if now.points.len() > 1 {
        lines.push(now);
    }
    lines
}

fn len(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}

/// Segment count for a curve whose flattening error is `k / n²` pixels at
/// tolerance 0.1.
fn segments(k: f32) -> usize {
    if !k.is_finite() {
        return 1;
    }
    (k.sqrt().ceil() as usize).clamp(1, 64)
}

fn add(acc: &mut [f32], base: usize, stride: usize, x: i64, v: f32) {
    if x >= 0 && (x as usize) < stride {
        acc[base + x as usize] += v;
    }
}

/// Adds the signed area to the right of a line to `acc`, `h` rows of
/// `stride` cells. Points are inside `[0, stride - 2] × [0, h]`.
pub fn add_line(acc: &mut [f32], stride: usize, h: usize, p0: Point, p1: Point) {
    if p0.y == p1.y {
        return;
    }
    let (dir, p0, p1) = if p0.y < p1.y {
        (1.0, p0, p1)
    } else {
        (-1.0, p1, p0)
    };
    let dxdy = (p1.x - p0.x) / (p1.y - p0.y);
    let y_start = p0.y.max(0.0);
    let mut x = p0.x + (y_start - p0.y) * dxdy;
    let rows = y_start.floor() as usize..(p1.y.ceil().max(0.0) as usize).min(h);
    for y in rows {
        let dy = ((y + 1) as f32).min(p1.y) - (y as f32).max(p0.y);
        if dy <= 0.0 {
            continue;
        }
        let x_next = x + dxdy * dy;
        let d = dy * dir;
        let (x0, x1) = if x < x_next { (x, x_next) } else { (x_next, x) };
        let base = y * stride;
        let x0_floor = x0.floor();
        let x0i = x0_floor as i64;
        let x1_ceil = x1.ceil();
        let x1i = x1_ceil as i64;
        if x1i <= x0i + 1 {
            let mid = 0.5 * (x + x_next) - x0_floor;
            add(acc, base, stride, x0i, d - d * mid);
            add(acc, base, stride, x0i + 1, d * mid);
        } else {
            let s = 1.0 / (x1 - x0);
            let f0 = x0 - x0_floor;
            let a0 = 0.5 * s * (1.0 - f0) * (1.0 - f0);
            let f1 = x1 - x1_ceil + 1.0;
            let am = 0.5 * s * f1 * f1;
            add(acc, base, stride, x0i, d * a0);
            if x1i == x0i + 2 {
                add(acc, base, stride, x0i + 1, d * (1.0 - a0 - am));
            } else {
                let a1 = s * (1.5 - f0);
                add(acc, base, stride, x0i + 1, d * (a1 - a0));
                for xi in x0i + 2..x1i - 1 {
                    add(acc, base, stride, xi, d * s);
                }
                let a2 = a1 + (x1i - x0i - 3) as f32 * s;
                add(acc, base, stride, x1i - 1, d * (1.0 - a2 - am));
            }
            add(acc, base, stride, x1i, d * am);
        }
        x = x_next;
    }
}

/// The mask as a PAM image (netpbm P7) in one colour, the alpha channel
/// carrying the coverage. `rgba` is 0xRRGGBBAA.
pub fn encode_pam(mask: &Mask, rgba: u32) -> Vec<u8> {
    let [r, g, b, a] = rgba.to_be_bytes();
    let header = format!(
        "P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n",
        mask.width, mask.height
    );
    let mut out = Vec::with_capacity(header.len() + mask.alpha.len() * 4);
    out.extend_from_slice(header.as_bytes());
    for &c in &mask.alpha {
        out.extend_from_slice(&[r, g, b, ((c as u32 * a as u32 + 127) / 255) as u8]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(x: f32, y: f32) -> Point {
        Point { x, y }
    }

    fn poly(points: &[(f32, f32)]) -> Vec<PathCmd> {
        let mut v = vec![PathCmd::MoveTo(pt(points[0].0, points[0].1))];
        v.extend(points[1..].iter().map(|&(x, y)| PathCmd::LineTo(pt(x, y))));
        v.push(PathCmd::Close);
        v
    }

    #[test]
    fn whole_pixel_square_is_opaque() {
        let m = rasterize(
            &poly(&[(1.0, 1.0), (3.0, 1.0), (3.0, 3.0), (1.0, 3.0)]),
            0.0,
            0.0,
        )
        .unwrap();
        assert_eq!((m.left, m.top, m.width, m.height), (1, 1, 2, 2));
        assert_eq!(m.alpha, vec![255; 4]);
    }

    #[test]
    fn half_pixel_offset_gives_half_coverage() {
        let unit = poly(&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]);
        let m = rasterize(&unit, 0.5, 0.0).unwrap();
        assert_eq!((m.left, m.top, m.width, m.height), (0, 0, 2, 1));
        assert_eq!(m.alpha, vec![128, 128]);
        let m = rasterize(&unit, 0.0, 0.25).unwrap();
        assert_eq!((m.width, m.height), (1, 2));
        assert_eq!(m.alpha, vec![191, 64]);
    }

    #[test]
    fn triangle_area_per_pixel() {
        // x + y <= 2: one full pixel, two halves, one empty.
        let m = rasterize(&poly(&[(0.0, 0.0), (2.0, 0.0), (0.0, 2.0)]), 0.0, 0.0).unwrap();
        assert_eq!(m.alpha, vec![255, 128, 128, 0]);
        // Same triangle wound the other way.
        let m = rasterize(&poly(&[(0.0, 0.0), (0.0, 2.0), (2.0, 0.0)]), 0.0, 0.0).unwrap();
        assert_eq!(m.alpha, vec![255, 128, 128, 0]);
    }

    #[test]
    fn shallow_edge_spanning_many_pixels() {
        // Below the line from (0,1) to (8,0): coverage of column i is the
        // trapezoid area (i + 0.5) / 8.
        let m = rasterize(&poly(&[(0.0, 1.0), (8.0, 0.0), (8.0, 1.0)]), 0.0, 0.0).unwrap();
        let want: Vec<u8> = (0..8)
            .map(|i| (((i as f32 + 0.5) / 8.0) * 255.0 + 0.5) as u8)
            .collect();
        assert_eq!(m.alpha, want);
    }

    #[test]
    fn overlapping_same_direction_contours_stay_filled() {
        let mut cmds = poly(&[(0.0, 0.0), (2.0, 0.0), (2.0, 1.0), (0.0, 1.0)]);
        cmds.extend(poly(&[(1.0, 0.0), (3.0, 0.0), (3.0, 1.0), (1.0, 1.0)]));
        let m = rasterize(&cmds, 0.0, 0.0).unwrap();
        assert_eq!(m.alpha, vec![255, 255, 255]);
    }

    #[test]
    fn opposite_contour_cuts_a_hole() {
        let mut cmds = poly(&[(0.0, 0.0), (3.0, 0.0), (3.0, 3.0), (0.0, 3.0)]);
        cmds.extend(poly(&[(1.0, 1.0), (1.0, 2.0), (2.0, 2.0), (2.0, 1.0)]));
        let m = rasterize(&cmds, 0.0, 0.0).unwrap();
        assert_eq!(m.alpha, vec![255, 255, 255, 255, 0, 255, 255, 255, 255]);
    }

    #[test]
    fn curved_circle_has_area_pi_r_squared() {
        // Eight quadratic arcs, control points on the tangent lines.
        let r = 20.0f32;
        let k = (std::f32::consts::PI / 8.0).tan();
        let mut cmds = vec![PathCmd::MoveTo(pt(r, 0.0))];
        for i in 0..8 {
            let a0 = i as f32 * std::f32::consts::FRAC_PI_4;
            let a1 = a0 + std::f32::consts::FRAC_PI_4;
            let (c, s) = (a0.cos() - k * a0.sin(), a0.sin() + k * a0.cos());
            cmds.push(PathCmd::QuadTo(
                pt(r * c, r * s),
                pt(r * a1.cos(), r * a1.sin()),
            ));
        }
        cmds.push(PathCmd::Close);
        let m = rasterize(&cmds, 0.0, 0.0).unwrap();
        assert!((-21..=-20).contains(&m.left) && (-21..=-20).contains(&m.top));
        assert!((40..=42).contains(&m.width) && (40..=42).contains(&m.height));
        let area: f32 = m.alpha.iter().map(|&a| a as f32 / 255.0).sum();
        let want = std::f32::consts::PI * r * r;
        assert!(
            (area - want).abs() / want < 0.01,
            "area {area}, want {want}"
        );
        // Centre filled, corner empty.
        let centre = (-m.top) as usize * m.width as usize + (-m.left) as usize;
        assert_eq!(m.alpha[centre], 255);
        assert_eq!(m.alpha[0], 0);
    }

    #[test]
    fn cubic_square_with_straight_controls() {
        let cmds = vec![
            PathCmd::MoveTo(pt(0.0, 0.0)),
            PathCmd::CubicTo(pt(1.0, 0.0), pt(3.0, 0.0), pt(4.0, 0.0)),
            PathCmd::LineTo(pt(4.0, 2.0)),
            PathCmd::LineTo(pt(0.0, 2.0)),
            PathCmd::Close,
        ];
        let m = rasterize(&cmds, 0.0, 0.0).unwrap();
        assert_eq!(m.alpha, vec![255; 8]);
    }

    #[test]
    fn unclosed_contours_are_closed() {
        let cmds = vec![
            PathCmd::MoveTo(pt(0.0, 0.0)),
            PathCmd::LineTo(pt(1.0, 0.0)),
            PathCmd::LineTo(pt(1.0, 1.0)),
            PathCmd::LineTo(pt(0.0, 1.0)),
        ];
        assert_eq!(rasterize(&cmds, 0.0, 0.0).unwrap().alpha, vec![255]);
    }

    #[test]
    fn refuses_empty_nonfinite_and_huge() {
        assert_eq!(rasterize(&[], 0.0, 0.0), None);
        assert_eq!(rasterize(&poly(&[(0.0, 0.0), (5.0, 0.0)]), 0.0, 0.0), None);
        assert_eq!(
            rasterize(&poly(&[(0.0, 0.0), (f32::NAN, 1.0), (1.0, 1.0)]), 0.0, 0.0),
            None
        );
        assert_eq!(
            rasterize(&poly(&[(0.0, 0.0), (5000.0, 0.0), (0.0, 3.0)]), 0.0, 0.0),
            None
        );
    }

    #[test]
    fn random_outlines_never_panic_and_stay_bounded() {
        let mut seed = 0x2545_f491_u32;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed % 20_000) as f32 / 100.0 - 100.0
        };
        for _ in 0..500 {
            let n = (next().abs() as usize) % 12;
            let mut cmds = Vec::new();
            for _ in 0..n {
                let p = pt(next(), next());
                cmds.push(match (next().abs() as usize) % 5 {
                    0 => PathCmd::MoveTo(p),
                    1 => PathCmd::LineTo(p),
                    2 => PathCmd::QuadTo(pt(next(), next()), p),
                    3 => PathCmd::CubicTo(pt(next(), next()), pt(next(), next()), p),
                    _ => PathCmd::Close,
                });
            }
            if let Some(m) = rasterize(&cmds, next() / 50.0, next() / 50.0) {
                assert_eq!(m.alpha.len(), (m.width * m.height) as usize);
                assert!(m.width <= MAX_SIDE && m.height <= MAX_SIDE);
            }
        }
    }

    #[test]
    fn pam_bytes() {
        let m = Mask {
            left: 0,
            top: 0,
            width: 2,
            height: 1,
            alpha: vec![255, 128],
        };
        let out = encode_pam(&m, 0x10_20_30_ff);
        let header = b"P7\nWIDTH 2\nHEIGHT 1\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n";
        assert_eq!(&out[..header.len()], header);
        assert_eq!(
            &out[header.len()..],
            &[0x10, 0x20, 0x30, 255, 0x10, 0x20, 0x30, 128]
        );
        // Colour alpha scales coverage.
        let out = encode_pam(&m, 0x00_00_00_80);
        assert_eq!(&out[header.len()..], &[0, 0, 0, 128, 0, 0, 0, 64]);
    }
}
