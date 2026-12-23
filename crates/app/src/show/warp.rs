//! A slide's content leaning in space, drawn anew for each frame: what the
//! graphics card cannot do with a picture here.

use crate::canvas::{Area, Canvas};

/// More threads than this do not make it faster.
const THREADS: usize = 4;

/// The map that leads back; `None` for a sheet seen from its edge.
fn inverse(m: &[[f32; 3]; 3]) -> Option<[[f32; 3]; 3]> {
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
/// pixels. The map takes fractions of the slide to fractions of the screen.
pub fn warped(from: &Canvas, map: &[[f32; 3]; 3], size: (usize, usize)) -> Canvas {
    let area = Area {
        left: 0,
        top: 0,
        width: size.0,
        height: size.1,
    };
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
    let row = |y: usize, line: &mut [[u8; 4]]| {
        let v = (y as f32 + 0.5) / size.1 as f32;
        // Along a line of the screen all three go up evenly.
        let start = back.map(|r| r[1] * v + r[2]);
        for (x, pixel) in line.iter_mut().enumerate() {
            let u = (x as f32 + 0.5) / size.0 as f32;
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
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(THREADS));
    let rows = size.1.div_ceil(threads);
    std::thread::scope(|scope| {
        for (n, part) in out.pixels.chunks_mut(rows * size.0).enumerate() {
            let row = &row;
            scope.spawn(move || {
                for (y, line) in part.chunks_mut(size.0).enumerate() {
                    row(n * rows + y, line);
                }
            });
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(warped(&four(), &same, (2, 2)).pixels, four().pixels);
    }

    #[test]
    fn a_quarter_turn_and_a_move() {
        // The top left corner goes to the top right one.
        let turn = [[0.0, -1.0, 1.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let [a, b, c, d] = four().pixels[..] else {
            panic!()
        };
        assert_eq!(warped(&four(), &turn, (2, 2)).pixels, [c, a, d, b]);
        // Half a slide to the right.
        let right = [[1.0, 0.0, 0.5], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let none = [0; 4];
        assert_eq!(warped(&four(), &right, (2, 2)).pixels, [none, a, none, c]);
    }

    #[test]
    fn nothing_strange_does_harm() {
        let flat = [[1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        assert!(
            warped(&four(), &flat, (3, 2))
                .pixels
                .iter()
                .all(|p| p[3] == 0)
        );
        let wild = [[f32::NAN; 3]; 3];
        assert!(
            warped(&four(), &wild, (3, 2))
                .pixels
                .iter()
                .all(|p| p[3] == 0)
        );
        assert_eq!(warped(&four(), &flat, (0, 0)).pixels.len(), 0);
    }
}
