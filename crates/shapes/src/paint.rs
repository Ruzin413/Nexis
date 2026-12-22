//! Painting shapes: gradients, shadows, and lines with dashes and heads.
//!
//! Gradients that follow a rectangle or the shape's own outline are cut into
//! rings of one colour each. A shadow's soft edge is a few see-through
//! copies of the outline, each a little smaller.

use ed_render::shape::rounded;
use ed_render::{
    Blend, Color, Gradient, GradientLine, Item, Layer, PathCmd, Point, Rect, rect_path,
};

use crate::{Dash, Fill, LineEnd, Outline, dashes, with_ends};

/// Straight pieces per curve segment.
const FLAT: usize = 10;
const MAX_BANDS: usize = 64;
/// Rings reach this far into the next one, so no gap shows between them.
const OVERLAP: f32 = 0.75;
const SHADOW_LAYERS: usize = 6;

/// 0xRRGGBB with an opacity from 0 to 1.
pub fn see_through(rgb: u32, alpha: f32) -> Color {
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    Color(((rgb & 0xFF_FFFF) << 8) | a)
}

impl Fill {
    /// The grey that lies over a part, and how much of it.
    fn over(self) -> Option<(f32, f32)> {
        match self {
            Fill::None | Fill::Normal => None,
            Fill::Lighten => Some((255.0, 0.4)),
            Fill::LightenLess => Some((255.0, 0.2)),
            Fill::Darken => Some((0.0, 0.4)),
            Fill::DarkenLess => Some((0.0, 0.2)),
        }
    }

    /// What a part of a shape with the colour `rgb` is filled with.
    pub fn shade(self, rgb: u32) -> u32 {
        let Some((to, k)) = self.over() else {
            return rgb;
        };
        [16, 8, 0].into_iter().fold(0, |out, at| {
            let v = ((rgb >> at) & 255) as f32;
            out | ((v + (to - v) * k).round() as u32) << at
        })
    }
}

impl Outline {
    /// What is drawn over a part that is filled with a gradient or a picture
    /// to make it lighter or darker.
    pub fn veil(&self) -> Option<Item> {
        let (to, k) = self.fill.over()?;
        let grey = if to > 0.0 { 0xFF_FFFF } else { 0 };
        Some(Item::Path {
            cmds: self.cmds.clone(),
            color: see_through(grey, k),
            stroke: None,
        })
    }
}

/// The line along `path` with its dashes and heads.
pub fn stroke(
    path: &[PathCmd],
    color: Color,
    width: f32,
    dash: Dash,
    [start, end]: [LineEnd; 2],
    out: &mut Vec<Item>,
) {
    let mut ended = with_ends(path, width, start, end);
    if dash != Dash::Solid {
        ended.line = dashes(&ended.line, dash.pattern(), width.max(0.75), false);
    }
    out.push(Item::Path {
        cmds: ended.line,
        color,
        stroke: Some(width),
    });
    out.extend(ended.heads.into_iter().map(|cmds| Item::Path {
        cmds,
        color,
        stroke: None,
    }));
}

/// The way a gradient goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    /// In degrees, clockwise from left to right.
    Linear(f32),
    /// Circles, rectangles or the shape's own outline, growing from the
    /// middle.
    Circle,
    Rectangle,
    Outline,
}

#[derive(Clone, Copy)]
struct Stop {
    at: f32,
    rgb: [f32; 3],
    alpha: f32,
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

/// Fills the outline `path`, whose box is `frame`, with colours from `stops`:
/// a place from 0 to 1 and the colour there.
pub fn gradient(
    colors: &[(f32, Color)],
    way: Way,
    path: &[PathCmd],
    frame: Rect,
    out: &mut Vec<Item>,
) {
    if colors.is_empty() || frame.w <= 0.0 || frame.h <= 0.0 {
        return;
    }
    let mut colors = colors.to_vec();
    colors.sort_by(|a, b| a.0.total_cmp(&b.0));
    let c = Point::new(frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
    let line = match way {
        Way::Linear(degrees) => {
            let (sin, cos) = degrees.to_radians().sin_cos();
            // As long as the box is in that direction.
            let half = ((frame.w * cos).abs() + (frame.h * sin).abs()) / 2.0;
            Some(GradientLine::Linear {
                from: Point::new(c.x - cos * half, c.y - sin * half),
                to: Point::new(c.x + cos * half, c.y + sin * half),
            })
        }
        // The circle that reaches the corners.
        Way::Circle => Some(GradientLine::Radial {
            from: c,
            from_radius: 0.0,
            to: c,
            to_radius: frame.w.hypot(frame.h) / 2.0,
        }),
        Way::Rectangle | Way::Outline => None,
    };
    if let Some(line) = line {
        out.push(Item::Gradient {
            cmds: path.to_vec(),
            gradient: Gradient::new(line, colors),
        });
        return;
    }
    let stops: Vec<Stop> = colors
        .iter()
        .map(|(at, Color(c))| Stop {
            at: *at,
            rgb: [c >> 24, (c >> 16) & 255, (c >> 8) & 255].map(|v| v as f32),
            alpha: (c & 255) as f32 / 255.0,
        })
        .collect();
    let solid = stops.iter().all(|s| s.alpha >= 1.0);
    let overlap = if solid { OVERLAP } else { 0.0 };
    // From the centre out: ring `i` is the shape within region `i + 1` but
    // not within region `i`.
    // An outline of several loops, such as a ring, cuts out what is drawn
    // for its box.
    let moves = |c: &&PathCmd| matches!(c, PathCmd::MoveTo(_));
    let clipped = path.iter().filter(moves).count() > 1;
    let poly = match clipped {
        true => flatten(&rect_path(frame)),
        false => flatten(path),
    };
    let mut rings = Vec::new();
    let n = band_count(&stops, frame.w.min(frame.h) / 2.0);
    let region = |t: f32| -> Vec<Point> {
        if t <= 0.0 {
            return Vec::new();
        }
        if t >= 1.0 {
            return poly.clone();
        }
        if way == Way::Outline {
            let grow = |q: &Point| Point::new(c.x + (q.x - c.x) * t, c.y + (q.y - c.y) * t);
            return poly.iter().map(grow).collect();
        }
        let (w, h) = (frame.w * t, frame.h * t);
        let around = rect_path(Rect::new(c.x - w / 2.0, c.y - h / 2.0, w, h));
        clip_convex(&poly, &flatten(&around))
    };
    let shrink = overlap / (frame.w.min(frame.h) / 2.0).max(1.0);
    for i in 0..n {
        let (t0, t1) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
        let color = color_at(&stops, (t0 + t1) / 2.0);
        push_ring(&region(t1), &region(t0 - shrink), color, &mut rings);
    }
    if clipped {
        out.push(Item::Layer(Layer {
            clip: Some(path.to_vec()),
            alpha: 1.0,
            blend: Blend::default(),
            items: rings,
        }));
    } else {
        out.append(&mut rings);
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

/// The outline as straight pieces.
fn flatten(path: &[PathCmd]) -> Vec<Point> {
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

/// The shadow of a filled outline whose box is `frame`, not yet moved to
/// where it falls. `boxed` says that the outline is the box itself.
pub fn shadow(
    rgb: u32,
    alpha: f32,
    blur: f32,
    path: &[PathCmd],
    frame: Rect,
    boxed: bool,
) -> Vec<Item> {
    let blur = blur.max(0.0);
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
            rounded(r, grow + blur / 2.0)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f32, y: f32) -> Point {
        Point::new(x, y)
    }

    #[test]
    fn parts_are_lighter_and_darker() {
        assert_eq!(Fill::Normal.shade(0x40_80FF), 0x40_80FF);
        // 40 % of the way to black, and to white.
        assert_eq!(Fill::Darken.shade(0x64_00C8), 0x3C_0078);
        assert_eq!(Fill::Lighten.shade(0x00_37FF), 0x66_87FF);
    }

    #[test]
    fn a_linear_gradient_crosses_the_box() {
        let frame = Rect::new(10.0, 20.0, 100.0, 40.0);
        let ends = |way| {
            let mut out = Vec::new();
            let colors = [(0.0, Color(0xFF)), (1.0, Color(0xFFFF_FFFF))];
            gradient(&colors, way, &rect_path(frame), frame, &mut out);
            match &out[..] {
                [Item::Gradient { gradient, .. }] => gradient.line,
                other => panic!("{other:?}"),
            }
        };
        let GradientLine::Linear { from, to } = ends(Way::Linear(90.0)) else {
            panic!()
        };
        assert!((from.x - 60.0).abs() < 1e-3 && (from.y - 20.0).abs() < 1e-3);
        assert!((to.x - 60.0).abs() < 1e-3 && (to.y - 60.0).abs() < 1e-3);
        assert!(matches!(
            ends(Way::Circle),
            GradientLine::Radial { to_radius, .. } if (to_radius - 53.85).abs() < 0.01
        ));
    }

    #[test]
    fn rings_cover_the_box_once() {
        let frame = Rect::new(0.0, 0.0, 90.0, 60.0);
        let mut out = Vec::new();
        // See-through, so rings must not reach into each other.
        let colors = [(0.0, Color(0x80)), (1.0, Color(0xFFFF_FF80))];
        gradient(&colors, Way::Rectangle, &rect_path(frame), frame, &mut out);
        let area = |cmds: &[PathCmd]| {
            let points = flatten(cmds);
            let cross = |i: usize| {
                let (a, b) = (points[i], points[(i + 1) % points.len()]);
                a.x * b.y - b.x * a.y
            };
            (0..points.len()).map(cross).sum::<f32>() / 2.0
        };
        let all = out.iter().map(|i| match i {
            Item::Path { cmds, .. } => {
                // Each loop on its own: the hole turns the other way.
                let loops = cmds.split_inclusive(|c| *c == PathCmd::Close);
                loops.map(area).sum::<f32>().abs()
            }
            other => panic!("{other:?}"),
        });
        assert!((all.sum::<f32>() - 5400.0).abs() < 1.0);
    }

    #[test]
    fn a_soft_shadow_reaches_half_its_blur_out() {
        let frame = Rect::new(100.0, 100.0, 50.0, 50.0);
        let s = shadow(0, 0.4, 10.0, &rect_path(frame), frame, true);
        let Item::Path { cmds, color, .. } = &s[0] else {
            panic!()
        };
        let b = ed_render::path_bounds(cmds).unwrap();
        assert!((b.x - 95.0).abs() < 1e-3 && (b.w - 60.0).abs() < 1e-3);
        assert!(color.0 & 255 < 30);
        // All copies together are as dark as asked.
        let left = s.iter().map(|i| match i {
            Item::Path { color, .. } => 1.0 - (color.0 & 255) as f32 / 255.0,
            _ => 1.0,
        });
        assert!((left.product::<f32>() - 0.6).abs() < 0.02);
    }

    #[test]
    fn dashes_and_heads_come_with_the_line() {
        let line = [PathCmd::MoveTo(p(0.0, 0.0)), PathCmd::LineTo(p(100.0, 0.0))];
        let mut out = Vec::new();
        let arrow = LineEnd {
            kind: crate::EndKind::Triangle,
            ..LineEnd::default()
        };
        stroke(
            &line,
            Color(0xFF),
            2.0,
            Dash::Dash,
            [LineEnd::default(), arrow],
            &mut out,
        );
        assert_eq!(out.len(), 2);
        let Item::Path { cmds, stroke, .. } = &out[0] else {
            panic!()
        };
        assert_eq!(*stroke, Some(2.0));
        // 8 long, then a gap of 6.
        assert_eq!(cmds[1], PathCmd::LineTo(p(8.0, 0.0)));
        assert!(matches!(cmds[2], PathCmd::MoveTo(q) if (q.x - 14.0).abs() < 1e-3));
    }
}
