//! Transitions that move only what is on a slide: the background behind it
//! stays and fades into the next one. Everything is a flat sheet in space,
//! seen with an angle of 60 degrees.
//!
//! The numbers are PowerPoint's, measured in a video of each transition.
//! Lengths are in widths of the slide, angles in degrees.

use std::f32::consts::PI;

use ed_render::Rect;

use crate::morph::way;
use crate::transitions::{Key, Of, Piece};

/// From the eye to the slide: half a width is seen under 30 degrees.
const EYE: f32 = 0.866_025_4;
/// Pieces a turned sheet is cut into, and one that leans.
const STRIPS: usize = 320;
const CELLS: (usize, usize) = (64, 36);
/// A drum with five sides: the angle between two, and half of it.
const SIDE: f32 = 72.0;

/// The content of a slide, or half of it, somewhere in space.
#[derive(Clone, Copy, Debug)]
pub struct Sheet {
    pub of: Of,
    /// How it is turned: an axis as long as the angle.
    turn: [f32; 3],
    /// Where its middle is; the last one is how far away.
    at: [f32; 3],
    /// Which part of the slide it is, in fractions.
    pub part: Rect,
    pub alpha: f32,
    pub shade: f32,
    /// Height of the slide.
    high: f32,
}

const ALL: Rect = Rect {
    x: 0.0,
    y: 0.0,
    w: 1.0,
    h: 1.0,
};

fn smooth(k: f32) -> f32 {
    k * k * (3.0 - 2.0 * k)
}

/// Whether a transition leaves the background where it is.
pub fn keeps_ground(key: &str) -> bool {
    let key = Key::new(key);
    match key.name {
        "pan" | "ferris" | "conveyor" | "window" | "flythrough" => true,
        "prism" => matches!(key.get("isContent"), Some("1" | "true")),
        _ => false,
    }
}

/// Where the points of the slide go: three rows that take `(u, v, 1)`, in
/// fractions of the slide, to `(x w, y w, w)` on the screen.
type Map = [[f32; 3]; 3];

impl Sheet {
    fn new(of: Of, high: f32) -> Sheet {
        Sheet {
            of,
            turn: [0.0; 3],
            at: [0.0; 3],
            part: ALL,
            alpha: 1.0,
            shade: 0.0,
            high,
        }
    }

    pub fn map(&self) -> Map {
        let angle = self.turn.iter().map(|v| v * v).sum::<f32>().sqrt();
        let axis = self.turn.map(|v| v / angle.max(1e-6));
        let (sin, cos) = angle.to_radians().sin_cos();
        let [x, y, z] = axis;
        let c = 1.0 - cos;
        // Where a step to the right and one down lead.
        let right = [x * x * c + cos, x * y * c + z * sin, x * z * c - y * sin];
        let down = [x * y * c - z * sin, y * y * c + cos, y * z * c + x * sin];
        let row = |f: &dyn Fn(&[f32; 3]) -> f32| {
            let (u, v) = (f(&right), f(&down) * self.high);
            [u, v, f(&self.at) - (u + v) / 2.0]
        };
        let mut depth = row(&|p| p[2]);
        depth[2] += EYE;
        let (across, along) = (row(&|p| p[0]), row(&|p| p[1]));
        [
            std::array::from_fn(|i| across[i] * EYE + depth[i] / 2.0),
            std::array::from_fn(|i| along[i] * EYE / self.high + depth[i] / 2.0),
            depth,
        ]
    }

    /// Where a point of the slide is on the screen, both in fractions;
    /// `None` when it is beside or behind the eye.
    pub fn place(map: &Map, u: f32, v: f32) -> Option<(f32, f32)> {
        let row = |r: &[f32; 3]| r[0] * u + r[1] * v + r[2];
        let w = row(&map[2]);
        (w > 0.05).then(|| (row(&map[0]) / w, row(&map[1]) / w))
    }

    /// Not seen from behind.
    fn faces_us(&self) -> bool {
        let map = self.map();
        let at = |u: f32, v: f32| Sheet::place(&map, u, v);
        let (Some(a), Some(b), Some(c)) = (at(0.5, 0.5), at(0.51, 0.5), at(0.5, 0.51)) else {
            return true;
        };
        (b.0 - a.0) * (c.1 - a.1) > (b.1 - a.1) * (c.0 - a.0)
    }

    fn pieces(&self, out: &mut Vec<Piece>) {
        if self.alpha <= 0.0 {
            return;
        }
        let [x, y, z] = self.turn.map(|v| v != 0.0);
        let (across, down) = match (x || z, y || z) {
            (false, false) => (1, 1),
            (false, true) => (STRIPS, 1),
            (true, false) => (1, STRIPS),
            (true, true) => CELLS,
        };
        let first = out.len();
        let map = self.map();
        let (w, h) = (self.part.w / across as f32, self.part.h / down as f32);
        for j in 0..down {
            let v = self.part.y + j as f32 * h;
            for i in 0..across {
                let u = self.part.x + i as f32 * w;
                let (mu, mv) = (u + w / 2.0, v + h / 2.0);
                let at = |u: f32, v: f32| Sheet::place(&map, u, v);
                let (Some(l), Some(r), Some(t), Some(b)) =
                    (at(u, mv), at(u + w, mv), at(mu, v), at(mu, v + h))
                else {
                    continue;
                };
                let to = Rect::new(l.0, t.1, r.0 - l.0, b.1 - t.1);
                let seen = to.x < 1.0 && to.y < 1.0 && r.0 > 0.0 && b.1 > 0.0;
                // Seen from behind there is nothing.
                if !seen || to.w <= 0.0 || to.h <= 0.0 {
                    continue;
                }
                out.push(Piece {
                    of: self.of,
                    from: Rect::new(u, v, w, h),
                    to,
                    alpha: self.alpha,
                    shade: 0.0,
                });
            }
        }
        if self.shade > 0.0 {
            // The background behind it does not get darker.
            let dark = if self.of == Of::Old {
                Of::OldDark
            } else {
                Of::NewDark
            };
            let own = out[first..].to_vec();
            out.extend(own.into_iter().map(|p| Piece {
                of: dark,
                alpha: self.alpha * self.shade,
                ..p
            }));
        }
    }
}

/// Every twentieth of the time from the beginning, how the old slide leaves
/// on a Ferris wheel to the left: its turn, then its place.
const LEAVES: [[f32; 6]; 13] = [
    [0.0; 6],
    [-0.5, 0.1, 0.1, 0.001, 0.006, -0.006],
    [-2.0, 0.3, 0.3, 0.003, 0.024, -0.025],
    [-5.2, 0.7, 0.6, 0.008, 0.052, -0.055],
    [-8.6, 1.0, 1.1, 0.014, 0.090, -0.098],
    [-12.6, 1.4, 1.7, 0.022, 0.135, -0.150],
    [-16.6, 1.9, 2.3, 0.031, 0.184, -0.211],
    [-20.0, 2.3, 3.0, 0.042, 0.234, -0.279],
    [-22.9, 2.5, 3.6, 0.052, 0.282, -0.355],
    [-25.5, 2.5, 4.2, 0.064, 0.323, -0.438],
    [-27.7, 2.3, 4.6, 0.076, 0.353, -0.528],
    [-29.4, 2.1, 5.0, 0.088, 0.380, -0.620],
    [-31.0, 1.9, 5.4, 0.100, 0.405, -0.720],
];

/// The same backwards from the end: how the new one arrives.
const ARRIVES: [[f32; 6]; 13] = [
    [0.0; 6],
    [0.1, -0.5, -0.4, -0.004, -0.010, 0.017],
    [1.5, -2.1, -1.4, -0.017, -0.038, 0.065],
    [2.9, -4.7, -3.2, -0.041, -0.084, 0.142],
    [5.4, -8.1, -5.3, -0.078, -0.148, 0.233],
    [8.7, -12.2, -7.8, -0.127, -0.225, 0.329],
    [11.9, -16.8, -10.5, -0.190, -0.314, 0.418],
    [15.9, -21.5, -13.3, -0.261, -0.410, 0.488],
    [20.7, -26.2, -15.6, -0.332, -0.508, 0.527],
    [24.0, -31.8, -18.1, -0.408, -0.610, 0.553],
    [26.0, -39.3, -21.1, -0.488, -0.712, 0.567],
    [26.5, -48.0, -24.4, -0.570, -0.810, 0.575],
    [27.0, -57.0, -28.0, -0.650, -0.900, 0.580],
];

/// How the new slide of Fly Through springs back at its end.
const SPRINGS: [(f32, f32); 7] = [
    (0.775, 0.020),
    (0.8, -0.018),
    (0.825, -0.026),
    (0.85, -0.024),
    (0.9, 0.006),
    (0.95, 0.008),
    (1.0, 0.0),
];

fn from_table(table: &[[f32; 6]; 13], k: f32) -> Option<[f32; 6]> {
    let at = k.max(0.0) * 20.0;
    let i = at as usize;
    let (a, b) = (table.get(i)?, table.get(i + 1)?);
    let t = at - i as f32;
    Some(std::array::from_fn(|n| a[n] + (b[n] - a[n]) * t))
}

/// How far the new slide of Fly Through still is away.
fn arriving(k: f32, bounce: bool) -> f32 {
    const FAR: f32 = 1.04;
    if !bounce {
        return FAR
            * match k < 0.5 {
                true => 1.0 - 2.0 * k * k,
                false => 2.0 * (1.0 - k) * (1.0 - k),
            };
    }
    if k < SPRINGS[0].0 {
        return FAR * (1.0 - 1.63 * k * k);
    }
    let i = SPRINGS.partition_point(|s| s.0 <= k);
    let (a, b) = (SPRINGS[i - 1], SPRINGS[i.min(SPRINGS.len() - 1)]);
    let t = (k - a.0) / (b.0 - a.0).max(1e-6);
    a.1 + (b.1 - a.1) * t.min(1.0)
}

/// The two slides on their way, the farther one first.
pub fn sheets(key: &str, k: f32, ratio: f32) -> Vec<Sheet> {
    let key = Key::new(key);
    let high = 1.0 / ratio;
    let (x, y) = match key.get("dir").unwrap_or("l") {
        "r" => (1.0, 0.0),
        "u" => (0.0, -1.0),
        "d" => (0.0, 1.0),
        _ => (-1.0, 0.0),
    };
    let lying = y != 0.0;
    let to = x + y;
    let extent = if lying { high } else { 1.0 };
    let (old, new) = (Sheet::new(Of::Old, high), Sheet::new(Of::New, high));
    // A sheet moved along the way and turned about the axis across it.
    let along = |s: Sheet, far: f32, angle: f32, away: f32| match lying {
        false => Sheet {
            turn: [0.0, angle, 0.0],
            at: [far, 0.0, away],
            ..s
        },
        true => Sheet {
            turn: [-angle, 0.0, 0.0],
            at: [0.0, far, away],
            ..s
        },
    };
    let mut all = match key.name {
        "pan" => {
            let p = way(k);
            vec![
                along(old, to * p * extent, 0.0, 0.0),
                along(new, to * (p - 1.0) * extent, 0.0, 0.0),
            ]
        }
        "ferris" => {
            let one = |s: Sheet, table: &[[f32; 6]; 13], k: f32| {
                let [a, b, c, x, y, z] = from_table(table, k)?;
                let m = -to;
                Some(Sheet {
                    turn: [a, b * m, c * m],
                    at: [x * m, y, z],
                    ..s
                })
            };
            let both = [one(old, &LEAVES, k), one(new, &ARRIVES, 1.0 - k)];
            both.into_iter().flatten().collect()
        }
        "conveyor" => {
            const TILT: f32 = 15.3;
            // First they turn aside, then the belt runs, then they turn back.
            let t = (k.min(1.0 - k) / 0.325).clamp(0.0, 1.0);
            let runs = ((k - 1.0 / 3.0) * 3.0).clamp(0.0, 1.0);
            let far = 1.096 * (1.0 - (runs * PI).cos()) / 2.0;
            let (sin, cos) = TILT.to_radians().sin_cos();
            // Beside each other they keep apart while they turn.
            let apart = 0.277 * (1.0 - t);
            let (first, second) = if k < 0.5 { (0.0, apart) } else { (apart, 0.0) };
            let one = |s: Sheet, by: f32| {
                let away = 0.117 * t - by * sin;
                along(s, to * (-0.028 * t * t - by * cos), -to * TILT * t, away)
            };
            vec![one(old, -far - first), one(new, 1.096 - far + second)]
        }
        "prism" => {
            let inside = matches!(key.get("isInverted"), Some("1" | "true"));
            let done = smooth(k);
            let radius = extent / 2.0 / (SIDE / 2.0).to_radians().tan();
            let back = (k * PI).sin().powi(2);
            let one = |s: Sheet, sides: f32| {
                let angle = sides * SIDE;
                let (sin, cos) = angle.to_radians().sin_cos();
                let (turn, far, away) = match inside {
                    false => (
                        angle,
                        radius * sin,
                        radius * (1.0 - cos) + 0.167 * extent * back,
                    ),
                    true => {
                        let far = radius * sin + 0.057 * extent * sides;
                        let most = if lying { 0.379 * high } else { 0.525 };
                        (-angle, far, most * back - radius * (1.0 - cos))
                    }
                };
                Sheet {
                    shade: ((angle.abs() - 45.0) * 0.0149).clamp(0.0, 1.0),
                    ..along(s, to * far, -to * turn, away)
                }
            };
            vec![one(old, done), one(new, done - 1.0)]
        }
        "window" => {
            let upright = key.get("dir") == Some("vert");
            let angle = (206.0 * k * k).min(90.0);
            let (sin, cos) = angle.to_radians().sin_cos();
            let near = -2.08 * k * k;
            let half = |side: f32| {
                let long = if upright { 0.5 } else { high / 2.0 };
                // It hangs at the edge of the slide.
                let (far, away) = (side * long * (1.0 - cos), near + long * sin);
                let first = if side < 0.0 { 0.0 } else { 0.5 };
                Sheet {
                    alpha: (1.0 - 2.4 * k * k).max(0.0),
                    ..match upright {
                        true => Sheet {
                            turn: [0.0, side * angle, 0.0],
                            at: [far, 0.0, away],
                            part: Rect::new(first, 0.0, 0.5, 1.0),
                            ..old
                        },
                        false => Sheet {
                            turn: [-side * angle, 0.0, 0.0],
                            at: [0.0, far, away],
                            part: Rect::new(0.0, first, 1.0, 0.5),
                            ..old
                        },
                    }
                }
            };
            let new = Sheet {
                at: [0.0, 0.0, (1.04 * (1.0 - 2.0 * k * k)).max(0.0)],
                alpha: k,
                ..new
            };
            return vec![new, half(-1.0), half(1.0)];
        }
        "flythrough" => {
            let bounce = matches!(key.get("hasBounce"), Some("1" | "true"));
            let into = if key.get("dir") == Some("out") {
                -1.0
            } else {
                1.0
            };
            let gone = match (bounce, k < 0.5) {
                (true, _) => 1.7 * k * k,
                (false, true) => 2.08 * k * k,
                (false, false) => 1.04 * (1.0 - 2.0 * (1.0 - k) * (1.0 - k)),
            };
            let fades = if bounce { 1.96 } else { 2.4 };
            vec![
                Sheet {
                    at: [0.0, 0.0, -into * gone],
                    alpha: (1.0 - fades * k * k).max(0.0),
                    ..old
                },
                Sheet {
                    at: [0.0, 0.0, into * arriving(k, bounce)],
                    alpha: k,
                    ..new
                },
            ]
        }
        _ => Vec::new(),
    };
    all.retain(Sheet::faces_us);
    all.sort_by(|a, b| b.at[2].total_cmp(&a.at[2]));
    all
}

/// The backgrounds at `k` of the time.
pub fn grounds(key: &str, k: f32) -> Vec<Piece> {
    let whole = |of: Of, alpha: f32| Piece {
        of,
        from: ALL,
        to: ALL,
        alpha,
        shade: 0.0,
    };
    let mixed = match Key::new(key).name {
        "pan" => way(k),
        _ => smooth(k),
    };
    vec![whole(Of::OldGround, 1.0), whole(Of::NewGround, mixed)]
}

pub(crate) fn pieces(key: &str, k: f32, ratio: f32) -> Vec<Piece> {
    let mut out = grounds(key, k);
    for s in sheets(key, k, ratio) {
        s.pieces(&mut out);
    }
    out
}

#[cfg(test)]
#[path = "content_tests.rs"]
mod tests;
