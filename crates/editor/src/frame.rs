//! Working with a frame on a page or slide: its handles, and what dragging
//! them does. Plain functions over [`Transform`]s, in EMU, so they are
//! tested without a window.

use ed_model::doc::Emu;
use ed_model::slides::{Crop, Transform};
use ed_render::{Affine, Point, Rect};

/// At 96 pixels per inch.
const EMU_PER_PX: f32 = 9525.0;

fn px(v: Emu) -> f32 {
    v as f32 / EMU_PER_PX
}

pub(crate) fn emu(v: f32) -> Emu {
    (v * EMU_PER_PX).round() as Emu
}

/// A grip on a selected shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
    Rotate,
    /// The ends of a line.
    Start,
    End,
}

/// Where a shape's grips are, pixels: the unturned box's edges and
/// corners turned with the shape, and the rotation grip above the top.
pub fn handles(
    frame: Rect,
    degrees: f32,
    flip_h: bool,
    flip_v: bool,
    line: bool,
) -> Vec<(Handle, Point)> {
    let c = Point::new(frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
    let turn = Affine::rotation(c, degrees, flip_h, flip_v);
    let (x0, y0, x1, y1) = (frame.x, frame.y, frame.x + frame.w, frame.y + frame.h);
    if line {
        return vec![
            (Handle::Start, turn.apply(Point::new(x0, y0))),
            (Handle::End, turn.apply(Point::new(x1, y1))),
        ];
    }
    let upright = Affine::rotation(c, degrees, false, false);
    vec![
        (Handle::NW, turn.apply(Point::new(x0, y0))),
        (Handle::N, turn.apply(Point::new(c.x, y0))),
        (Handle::NE, turn.apply(Point::new(x1, y0))),
        (Handle::E, turn.apply(Point::new(x1, c.y))),
        (Handle::SE, turn.apply(Point::new(x1, y1))),
        (Handle::S, turn.apply(Point::new(c.x, y1))),
        (Handle::SW, turn.apply(Point::new(x0, y1))),
        (Handle::W, turn.apply(Point::new(x0, c.y))),
        (Handle::Rotate, upright.apply(Point::new(c.x, y0 - 22.0))),
    ]
}

/// `t` after dragging `handle` by `(dx, dy)` pixels. The opposite
/// side or corner stays where it is, even on a turned shape; `keep_ratio`
/// (Shift) keeps the proportions at corners.
pub fn resize(t: Transform, handle: Handle, dx: f32, dy: f32, keep_ratio: bool) -> Transform {
    let (x, y, w, h) = (px(t.x), px(t.y), px(t.width), px(t.height));
    if matches!(handle, Handle::Start | Handle::End) {
        return move_line_end(t, handle, dx, dy);
    }
    // The drag in the shape's own unturned, unmirrored axes.
    let a = -(t.rotation as f32 / 60_000.0).to_radians();
    let (sin, cos) = a.sin_cos();
    let mut lx = dx * cos - dy * sin;
    let mut ly = dx * sin + dy * cos;
    if t.flip_h {
        lx = -lx;
    }
    if t.flip_v {
        ly = -ly;
    }
    // Box edges relative to the centre.
    let (mut l, mut r, mut tp, mut b) = (-w / 2.0, w / 2.0, -h / 2.0, h / 2.0);
    use Handle::*;
    match handle {
        W | NW | SW => l += lx,
        E | NE | SE => r += lx,
        _ => {}
    }
    match handle {
        N | NW | NE => tp += ly,
        S | SW | SE => b += ly,
        _ => {}
    }
    let corner = matches!(handle, NW | NE | SW | SE);
    if keep_ratio && corner && w > 0.0 && h > 0.0 {
        let s = ((r - l) / w).abs().max(((b - tp) / h).abs());
        let (nw, nh) = (w * s, h * s);
        match handle {
            NW | SW => l = r - nw.copysign(r - l),
            _ => r = l + nw.copysign(r - l),
        }
        match handle {
            NW | NE => tp = b - nh.copysign(b - tp),
            _ => b = tp + nh.copysign(b - tp),
        }
    }
    let (nl, nr) = (l.min(r), l.max(r));
    let (nt, nb) = (tp.min(b), tp.max(b));
    // The new centre, back in slide axes.
    let (mut cx, mut cy) = ((nl + nr) / 2.0, (nt + nb) / 2.0);
    if t.flip_h {
        cx = -cx;
    }
    if t.flip_v {
        cy = -cy;
    }
    let a = (t.rotation as f32 / 60_000.0).to_radians();
    let (sin, cos) = a.sin_cos();
    let (sx, sy) = (cx * cos - cy * sin, cx * sin + cy * cos);
    let (center_x, center_y) = (x + w / 2.0 + sx, y + h / 2.0 + sy);
    let (nw, nh) = (nr - nl, nb - nt);
    Transform {
        x: emu(center_x - nw / 2.0),
        y: emu(center_y - nh / 2.0),
        width: emu(nw).max(0),
        height: emu(nh).max(0),
        // Dragging an edge past the other mirrors the shape.
        flip_h: t.flip_h ^ (r < l),
        flip_v: t.flip_v ^ (b < tp),
        ..t
    }
}

/// A line with one end dragged.
fn move_line_end(t: Transform, handle: Handle, dx: f32, dy: f32) -> Transform {
    let (x0, y0, x1, y1) = (
        px(t.x),
        px(t.y),
        px(t.x) + px(t.width),
        px(t.y) + px(t.height),
    );
    // The line runs between opposite corners, which the flips choose.
    let (mut sx, mut ex) = if t.flip_h { (x1, x0) } else { (x0, x1) };
    let (mut sy, mut ey) = if t.flip_v { (y1, y0) } else { (y0, y1) };
    if handle == Handle::Start {
        sx += dx;
        sy += dy;
    } else {
        ex += dx;
        ey += dy;
    }
    Transform {
        x: emu(sx.min(ex)),
        y: emu(sy.min(ey)),
        width: emu((ex - sx).abs()),
        height: emu((ey - sy).abs()),
        rotation: 0,
        flip_h: ex < sx,
        flip_v: ey < sy,
    }
}

/// The rotation that points the rotation grip of `t` at `p` (slide
/// pixels), in 60,000ths of a degree; `snap` (Shift) rounds to 15°.
pub fn rotation_towards(t: Transform, p: Point, snap: bool) -> i32 {
    let c = Point::new(px(t.x) + px(t.width) / 2.0, px(t.y) + px(t.height) / 2.0);
    // Straight up is 0°, clockwise.
    let mut deg = (p.x - c.x).atan2(c.y - p.y).to_degrees();
    if snap {
        deg = (deg / 15.0).round() * 15.0;
    }
    (deg.rem_euclid(360.0) * 60_000.0).round() as i32 % 21_600_000
}

/// Where a box moving by `(dx, dy)` snaps: to the slide's centre lines and
/// to other boxes' edges and centres, when within `tol`. Returns the
/// adjusted move and the guide lines to draw, pixels.
pub fn snap(
    moving: Rect,
    dx: f32,
    dy: f32,
    others: &[Rect],
    slide: (f32, f32),
    tol: f32,
) -> (f32, f32, Vec<(Point, Point)>) {
    let m = Rect::new(moving.x + dx, moving.y + dy, moving.w, moving.h);
    let xs_moving = [m.x, m.x + m.w / 2.0, m.x + m.w];
    let ys_moving = [m.y, m.y + m.h / 2.0, m.y + m.h];
    let mut xs = vec![slide.0 / 2.0];
    let mut ys = vec![slide.1 / 2.0];
    for o in others {
        xs.extend([o.x, o.x + o.w / 2.0, o.x + o.w]);
        ys.extend([o.y, o.y + o.h / 2.0, o.y + o.h]);
    }
    let best = |mine: &[f32; 3], lines: &[f32]| -> Option<(f32, f32)> {
        let mut found: Option<(f32, f32)> = None;
        for &a in mine {
            for &l in lines {
                let d = l - a;
                if d.abs() <= tol && found.is_none_or(|(fd, _)| d.abs() < fd.abs()) {
                    found = Some((d, l));
                }
            }
        }
        found
    };
    let mut guides = Vec::new();
    let (mut ox, mut oy) = (dx, dy);
    if let Some((d, l)) = best(&xs_moving, &xs) {
        ox += d;
        guides.push((Point::new(l, 0.0), Point::new(l, slide.1)));
    }
    if let Some((d, l)) = best(&ys_moving, &ys) {
        oy += d;
        guides.push((Point::new(0.0, l), Point::new(slide.0, l)));
    }
    (ox, oy, guides)
}

/// A crop handle of a picture dragged by `(dx, dy)` pixels: its new
/// box and crop. The picture itself stays where it is, and the box does not
/// leave it.
pub fn crop_to(from: Transform, crop: Crop, handle: Handle, dx: f32, dy: f32) -> (Transform, Crop) {
    use Handle as H;
    // The whole picture's size, from the part that shows.
    let part = |a: i32, b: i32| ((100_000 - a - b) as f64 / 100_000.0).max(0.001);
    let whole_w = from.width as f64 / part(crop.left, crop.right);
    let whole_h = from.height as f64 / part(crop.top, crop.bottom);
    if whole_w <= 0.0 || whole_h <= 0.0 {
        return (from, crop);
    }
    let to = resize(from, handle, dx, dy, false);
    // Dragged past the other side: as if to it.
    let gone = |flipped: bool, size: i64| if flipped { 0 } else { size };
    let width = gone(to.flip_h != from.flip_h, to.width);
    let height = gone(to.flip_v != from.flip_v, to.height);
    let cut = |size: i64, was: i64, whole: f64| ((was - size) as f64 / whole * 100_000.0) as i32;
    // At least a hundredth of the picture stays.
    let side = |old: i32, other: i32, cut: i32| (old + cut).clamp(old.min(0), 99_000 - other);
    let mut new = crop;
    let x = cut(width, from.width, whole_w);
    let y = cut(height, from.height, whole_h);
    match handle {
        H::W | H::NW | H::SW => new.left = side(crop.left, crop.right, x),
        H::E | H::NE | H::SE => new.right = side(crop.right, crop.left, x),
        _ => {}
    }
    match handle {
        H::N | H::NW | H::NE => new.top = side(crop.top, crop.bottom, y),
        H::S | H::SW | H::SE => new.bottom = side(crop.bottom, crop.top, y),
        _ => {}
    }
    // The box again, from the crop that was allowed.
    let len = |whole: f64, a: i32, b: i32| whole * part(a, b);
    let dw = len(whole_w, new.left, new.right) - from.width as f64;
    let dh = len(whole_h, new.top, new.bottom) - from.height as f64;
    let px = |v: f64| v as f32 / EMU_PER_PX;
    let lx = if new.left != crop.left {
        -px(dw)
    } else {
        px(dw)
    };
    let ly = if new.top != crop.top { -px(dh) } else { px(dh) };
    // `resize` takes the drag in the slide's axes.
    let lx = if from.flip_h { -lx } else { lx };
    let ly = if from.flip_v { -ly } else { ly };
    let (sin, cos) = (from.rotation as f32 / 60_000.0).to_radians().sin_cos();
    let to = resize(
        from,
        handle,
        lx * cos - ly * sin,
        lx * sin + ly * cos,
        false,
    );
    (to, new)
}
