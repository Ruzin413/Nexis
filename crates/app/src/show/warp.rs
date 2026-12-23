//! A slide's content leaning in space, drawn anew for each frame: what the
//! graphics card cannot do with a picture here.

use std::cell::Cell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ed_render::Rect;
use gpui::RenderImage;

use crate::canvas::{Area, Canvas};

type Map = [[f32; 3]; 3];

/// More threads than this do not make it faster.
const THREADS: usize = 8;
/// A frame has 16 ms for everything. When this takes longer than the second
/// it gets fewer pixels, when it is quicker than the first more again.
const TIME: [Duration; 2] = [Duration::from_millis(4), Duration::from_millis(8)];
/// The fewest pixels along a side, of those there are.
const LEAST: f32 = 0.5;

/// The content of a slide, to be shown leaning.
pub struct Leaning {
    canvas: Canvas,
    /// The part of the slide with something on it, in fractions.
    used: Rect,
    share: Cell<f32>,
}

impl Leaning {
    pub fn new(canvas: Canvas) -> Leaning {
        let (w, h) = (canvas.area.width, canvas.area.height);
        let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
        for (y, line) in canvas.pixels.chunks(w.max(1)).enumerate() {
            let Some(first) = line.iter().position(|p| p[3] > 0) else {
                continue;
            };
            let last = line.iter().rposition(|p| p[3] > 0).unwrap_or(first);
            (left, right) = (left.min(first), right.max(last + 1));
            (top, bottom) = (top.min(y), y + 1);
        }
        let (fw, fh) = (w.max(1) as f32, h.max(1) as f32);
        let used = Rect::new(
            left as f32 / fw,
            top as f32 / fh,
            right.saturating_sub(left) as f32 / fw,
            bottom.saturating_sub(top) as f32 / fh,
        );
        Leaning {
            canvas,
            used,
            share: Cell::new(1.0),
        }
    }

    /// The part of the screen it can be on, in pixels.
    fn area(&self, map: &Map, size: (usize, usize)) -> Option<Area> {
        let u = self.used;
        let whole = Area {
            left: 0,
            top: 0,
            width: size.0,
            height: size.1,
        };
        if u.w <= 0.0 || u.h <= 0.0 {
            return None;
        }
        let ends = [
            (u.x, u.y),
            (u.x + u.w, u.y),
            (u.x, u.y + u.h),
            (u.x + u.w, u.y + u.h),
        ];
        let mut around: Option<[f32; 4]> = None;
        for (x, y) in ends {
            // One that reaches behind the eye can be anywhere.
            let Some((x, y)) = ed_slides::content::Sheet::place(map, x, y) else {
                return Some(whole);
            };
            let [a, b, c, d] = around.unwrap_or([x, y, x, y]);
            around = Some([a.min(x), b.min(y), c.max(x), d.max(y)]);
        }
        let [a, b, c, d] = around?;
        let (w, h) = (size.0 as f32, size.1 as f32);
        let r = Rect::new(
            a * w - 1.0,
            b * h - 1.0,
            (c - a) * w + 2.0,
            (d - b) * h + 2.0,
        );
        Area::around(r).overlap(&whole)
    }

    /// It as `map` puts it, in stripes, each with its place in fractions of
    /// the screen.
    pub fn at(&self, map: &Map) -> Vec<(Arc<RenderImage>, Rect)> {
        let start = Instant::now();
        let own = self.canvas.area;
        let share = self.share.get();
        let side = |v: usize| ((v as f32 * share).round() as usize).max(1);
        let size = (side(own.width), side(own.height));
        let Some(area) = self.area(map, size) else {
            return Vec::new();
        };
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(THREADS));
        let rows = area.height.div_ceil(threads).max(1);
        let (w, h) = (size.0 as f32, size.1 as f32);
        // The threads share only the picture.
        let canvas = &self.canvas;
        let stripe = |top: usize| {
            let part = Area {
                top: area.top + top as i32,
                height: rows.min(area.height - top),
                ..area
            };
            let c = warped(canvas, map, size, part);
            if c.pixels.iter().all(|p| p[3] == 0) {
                return None;
            }
            let place = Rect::new(
                part.left as f32 / w,
                part.top as f32 / h,
                part.width as f32 / w,
                part.height as f32 / h,
            );
            Some((c.image()?, place))
        };
        let stripe = &stripe;
        let out = std::thread::scope(|scope| {
            let all: Vec<_> = (0..area.height)
                .step_by(rows)
                .map(|top| scope.spawn(move || stripe(top)))
                .collect();
            all.into_iter()
                .filter_map(|t| t.join().ok().flatten())
                .collect()
        });
        let took = start.elapsed();
        if took > TIME[1] {
            self.share.set((share * 0.85).max(LEAST));
        } else if took < TIME[0] {
            self.share.set((share * 1.1).min(1.0));
        }
        out
    }
}

/// The map that leads back; `None` for a sheet seen from its edge.
fn inverse(m: &Map) -> Option<Map> {
    let m = m.map(|r| r.map(f64::from));
    let minor = |a: usize, b: usize, c: usize, d: usize| m[a][c] * m[b][d] - m[a][d] * m[b][c];
    let whole =
        m[0][0] * minor(1, 2, 1, 2) - m[0][1] * minor(1, 2, 0, 2) + m[0][2] * minor(1, 2, 0, 1);
    if !whole.is_finite() || whole.abs() < 1e-9 {
        return None;
    }
    let rows = [
        [minor(1, 2, 1, 2), -minor(0, 2, 1, 2), minor(0, 1, 1, 2)],
        [-minor(1, 2, 0, 2), minor(0, 2, 0, 2), -minor(0, 1, 0, 2)],
        [minor(1, 2, 0, 1), -minor(0, 2, 0, 1), minor(0, 1, 0, 1)],
    ];
    Some(rows.map(|r| r.map(|v| (v / whole) as f32)))
}

/// `from`, a picture of the slide, as `map` puts it on a screen of `size`
/// pixels; only the `area` of that. The map takes fractions of the slide to
/// fractions of the screen.
pub fn warped(from: &Canvas, map: &Map, size: (usize, usize), area: Area) -> Canvas {
    let mut out = Canvas::new(area, ed_render::Color(0));
    let (wide, high) = (from.area.width, from.area.height);
    let Some(back) = inverse(map).filter(|_| wide > 0 && high > 0 && size.0 > 0 && size.1 > 0)
    else {
        return out;
    };
    let dot = |x: i32, y: i32| -> [u8; 4] {
        if x < 0 || y < 0 || x as usize >= wide || y as usize >= high {
            return [0; 4];
        }
        from.pixels[y as usize * wide + x as usize]
    };
    let row = |y: i32, line: &mut [[u8; 4]]| {
        let v = (y as f32 + 0.5) / size.1 as f32;
        // Along a line of the screen all three go up evenly.
        let start = back.map(|r| r[1] * v + r[2]);
        for (x, pixel) in line.iter_mut().enumerate() {
            let u = ((x as i32 + area.left) as f32 + 0.5) / size.0 as f32;
            let [a, b, w] = std::array::from_fn(|i| start[i] + back[i][0] * u);
            if w <= 0.0 {
                continue;
            }
            let (px, py) = (a / w * wide as f32 - 0.5, b / w * high as f32 - 0.5);
            if !(px > -1.0 && py > -1.0 && px < wide as f32 && py < high as f32) {
                continue;
            }
            let (i, j) = (px.floor(), py.floor());
            let (p, q) = (((px - i) * 256.0) as u32, ((py - j) * 256.0) as u32);
            let (i, j) = (i as i32, j as i32);
            let around = [dot(i, j), dot(i + 1, j), dot(i, j + 1), dot(i + 1, j + 1)];
            // Most of a slide is empty, or one color.
            if around[0] == around[1] && around[0] == around[2] && around[0] == around[3] {
                *pixel = around[0];
                continue;
            }
            let parts = [(256 - p) * (256 - q), p * (256 - q), (256 - p) * q, p * q];
            *pixel = std::array::from_fn(|n| {
                let sum: u32 = around
                    .iter()
                    .zip(parts)
                    .map(|(d, part)| u32::from(d[n]) * part)
                    .sum();
                ((sum + 32_768) >> 16) as u8
            });
        }
    };
    if area.width > 0 {
        for (y, line) in out.pixels.chunks_mut(area.width).enumerate() {
            row(y as i32 + area.top, line);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole(from: &Canvas, map: &Map, size: (usize, usize)) -> Canvas {
        let area = Area {
            left: 0,
            top: 0,
            width: size.0,
            height: size.1,
        };
        warped(from, map, size, area)
    }

    fn four() -> Canvas {
        let area = Area {
            left: 0,
            top: 0,
            width: 2,
            height: 2,
        };
        let mut c = Canvas::new(area, ed_render::Color(0));
        c.pixels = vec![
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 0, 255, 255],
            [9, 9, 9, 255],
        ];
        c
    }

    #[test]
    fn a_slide_in_its_place_stays_as_it_is() {
        let same = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        assert_eq!(whole(&four(), &same, (2, 2)).pixels, four().pixels);
    }

    #[test]
    fn a_quarter_turn_and_a_move() {
        // The top left corner goes to the top right one.
        let turn = [[0.0, -1.0, 1.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let [a, b, c, d] = four().pixels[..] else {
            panic!()
        };
        assert_eq!(whole(&four(), &turn, (2, 2)).pixels, [c, a, d, b]);
        // Half a slide to the right.
        let right = [[1.0, 0.0, 0.5], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let none = [0; 4];
        assert_eq!(whole(&four(), &right, (2, 2)).pixels, [none, a, none, c]);
    }

    #[test]
    fn nothing_strange_does_harm() {
        let flat = [[1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        assert!(
            whole(&four(), &flat, (3, 2))
                .pixels
                .iter()
                .all(|p| p[3] == 0)
        );
        let wild = [[f32::NAN; 3]; 3];
        assert!(
            whole(&four(), &wild, (3, 2))
                .pixels
                .iter()
                .all(|p| p[3] == 0)
        );
        assert_eq!(whole(&four(), &flat, (0, 0)).pixels.len(), 0);
    }

    #[test]
    fn stripes_are_where_the_whole_picture_is() {
        let area = Area {
            left: 0,
            top: 0,
            width: 200,
            height: 100,
        };
        let mut c = Canvas::new(area, ed_render::Color(0));
        // A box from (50, 40) to (150, 60).
        for y in 40..60 {
            c.pixels[y * 200 + 50..y * 200 + 150].fill([0, 0, 255, 255]);
        }
        let one = Leaning::new(c);
        assert_eq!(one.used, Rect::new(0.25, 0.4, 0.5, 0.2));
        // Half a screen down: only the upper half can still be seen.
        let down = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.5], [0.0, 0.0, 1.0]];
        let all = one.at(&down);
        assert!(!all.is_empty());
        let top = all.iter().map(|s| s.1.y).fold(1.0, f32::min);
        let bottom = all.iter().map(|s| s.1.y + s.1.h).fold(0.0, f32::max);
        assert!(
            (top - 0.9).abs() < 0.03 && (bottom - 1.0).abs() < 1e-3,
            "{top} {bottom}"
        );
        // Next to the screen there is nothing.
        let away = [[1.0, 0.0, 2.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        assert!(one.at(&away).is_empty());
    }
}
