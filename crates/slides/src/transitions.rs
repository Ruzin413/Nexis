//! How one slide gives way to the next: every transition as pieces of the
//! two slides' pictures at a moment. Only pictures are moved, so a frame
//! costs the same whatever is on the slides.
//!
//! A transition goes by its name in the file with its settings, such as
//! `split dir=out orient=vert`.

use ed_render::Rect;

/// What a piece shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Of {
    Old,
    New,
    /// 0xRRGGBB.
    Color(u32),
}

/// A part of a slide's picture at some place of the screen. Both boxes are
/// in fractions, of the slide and of the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub of: Of,
    pub from: Rect,
    pub to: Rect,
    pub alpha: f32,
    /// How dark it is, 0 to 1, as when it is turned from the light.
    pub shade: f32,
}

const ALL: Rect = Rect {
    x: 0.0,
    y: 0.0,
    w: 1.0,
    h: 1.0,
};
/// Steps of a soft edge. Every step is painted apart.
const LEVELS: f32 = 8.0;
const COLUMNS: usize = 96;
/// Of an edge that goes straight over the slide.
const BARS: usize = 320;

fn whole(of: Of) -> Piece {
    part(of, ALL)
}

/// This part of the slide where it is.
fn part(of: Of, r: Rect) -> Piece {
    Piece {
        of,
        from: r,
        to: r,
        alpha: 1.0,
        shade: 0.0,
    }
}

fn at(of: Of, x: f32, y: f32, scale: f32, alpha: f32) -> Piece {
    let half = scale / 2.0;
    Piece {
        to: Rect::new(0.5 + x - half, 0.5 + y - half, scale, scale),
        alpha,
        ..whole(of)
    }
}

/// `k` where `from` is 0 and `to` is 1.
fn span(k: f32, from: f32, to: f32) -> f32 {
    ((k - from) / (to - from)).clamp(0.0, 1.0)
}

/// Slow at both ends.
fn smooth(k: f32) -> f32 {
    k * k * (3.0 - 2.0 * k)
}

/// Quick at first, then settling.
fn settle(k: f32) -> f32 {
    1.0 - (1.0 - k).powi(3)
}

/// The same number from 0 to 1 for the same cell, without a pattern.
fn random(x: usize, y: usize) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h >> 8) as f32 / 16_777_216.0
}

/// A name with its settings, read from the text it is kept as.
#[derive(Clone, Debug, PartialEq)]
pub struct Key<'a> {
    pub name: &'a str,
    settings: Vec<(&'a str, &'a str)>,
}

impl<'a> Key<'a> {
    pub fn new(key: &'a str) -> Key<'a> {
        let mut words = key.split_ascii_whitespace();
        Key {
            name: words.next().unwrap_or_default(),
            settings: words.filter_map(|w| w.split_once('=')).collect(),
        }
    }

    pub fn get(&self, name: &str) -> Option<&'a str> {
        self.settings.iter().find(|s| s.0 == name).map(|s| s.1)
    }

    fn is(&self, name: &str) -> bool {
        matches!(self.get(name), Some("1" | "true"))
    }

    fn vertical(&self, setting: &str) -> bool {
        self.get(setting) == Some("vert")
    }

    /// Which way things go: right and down count up.
    fn way(&self) -> (f32, f32) {
        let d = self.get("dir").unwrap_or("l");
        let x = if d.contains('l') {
            -1.0
        } else if d.contains('r') {
            1.0
        } else {
            0.0
        };
        let y = if d.contains('u') {
            -1.0
        } else if d.contains('d') {
            1.0
        } else {
            0.0
        };
        (x, y)
    }
}

/// The new slide shows where `mask` says, from 0 to 1, over the old one.
/// `mask` gets a place in fractions of the screen.
fn masked(across: usize, down: usize, mask: impl Fn(f32, f32) -> f32) -> Vec<Piece> {
    // Bars are few enough for an edge without steps to be seen.
    let steps = if across.min(down) == 1 { 32.0 } else { LEVELS };
    let mut levels: Vec<Vec<Piece>> = vec![Vec::new(); steps as usize + 1];
    let (w, h) = (1.0 / across as f32, 1.0 / down as f32);
    for y in 0..down {
        let level = |x: usize| {
            let v = mask((x as f32 + 0.5) * w, (y as f32 + 0.5) * h);
            (v.clamp(0.0, 1.0) * steps).round() as usize
        };
        let mut x = 0;
        while x < across {
            let (start, now) = (x, level(x));
            while x < across && level(x) == now {
                x += 1;
            }
            if now > 0 {
                let r = Rect::new(start as f32 * w, y as f32 * h, (x - start) as f32 * w, h);
                let last = levels[now].iter_mut().rev().find(|p| p.to.x == r.x);
                match last {
                    // One box for rows that are alike.
                    Some(p) if p.to.w == r.w && (p.to.y + p.to.h - r.y).abs() < h * 0.01 => {
                        p.to.h = r.y + r.h - p.to.y;
                        p.from = p.to;
                    }
                    _ => levels[now].push(Piece {
                        alpha: now as f32 / steps,
                        ..part(Of::New, r)
                    }),
                }
            }
        }
    }
    let mut out = vec![whole(Of::Old)];
    out.extend(levels.into_iter().flatten());
    out
}

/// A soft edge that has moved `k` of the way over places from 0 to 1.
fn edge(place: f32, k: f32, soft: f32) -> f32 {
    (k * (1.0 + soft) - place) / soft
}

/// A slide standing in space, turned about an upright line (or, `lying`,
/// about a level one).
struct Plane {
    of: Of,
    /// The part of the slide.
    from: (f32, f32),
    /// The place of its two ends: along the screen, middle 0, and behind it.
    ends: [(f32, f32); 2],
    lying: bool,
    shade: f32,
    alpha: f32,
}

/// How far the eye is from the screen, in its widths.
const EYE: f32 = 1.6;

impl Plane {
    fn new(of: Of, ends: [(f32, f32); 2], lying: bool) -> Plane {
        // The more it is turned the darker it is.
        let (dx, dz) = (ends[1].0 - ends[0].0, ends[1].1 - ends[0].1);
        let turned = dz.abs() / dx.hypot(dz).max(1e-6);
        Plane {
            of,
            from: (0.0, 1.0),
            ends,
            lying,
            shade: turned * 0.45,
            alpha: 1.0,
        }
    }

    fn depth(&self) -> f32 {
        (self.ends[0].1 + self.ends[1].1) / 2.0
    }

    fn pieces(&self, out: &mut Vec<Piece>) {
        let [(xa, za), (xb, zb)] = self.ends;
        let near = |z: f32| EYE / (EYE + z).max(0.05);
        let place = |k: f32| {
            let (x, z) = (xa + (xb - xa) * k, za + (zb - za) * k);
            (0.5 + x * near(z), near(z))
        };
        let (from, long) = (self.from.0, self.from.1 - self.from.0);
        for i in 0..COLUMNS {
            let (k0, k1) = (i as f32 / COLUMNS as f32, (i + 1) as f32 / COLUMNS as f32);
            let ((x0, s0), (x1, s1)) = (place(k0), place(k1));
            // Seen from behind there is nothing.
            if x1 <= x0 || x1 < 0.0 || x0 > 1.0 {
                continue;
            }
            let s = (s0 + s1) / 2.0;
            let (from, to) = (
                Rect::new(from + long * k0, 0.0, long * (k1 - k0), 1.0),
                Rect::new(x0, 0.5 - s / 2.0, x1 - x0, s),
            );
            let turn = |r: Rect| Rect::new(r.y, r.x, r.h, r.w);
            out.push(Piece {
                of: self.of,
                from: if self.lying { turn(from) } else { from },
                to: if self.lying { turn(to) } else { to },
                alpha: self.alpha,
                shade: self.shade,
            });
        }
    }
}

/// Planes with the farthest first.
fn space(mut planes: Vec<Plane>) -> Vec<Piece> {
    planes.sort_by(|a, b| b.depth().total_cmp(&a.depth()));
    let mut out = Vec::new();
    for p in &planes {
        p.pieces(&mut out);
    }
    out
}

/// A cube turning, or a room seen from inside.
fn cube(key: &Key, k: f32) -> Vec<Piece> {
    let (x, y) = key.way();
    let lying = y != 0.0;
    let way = if lying { y } else { x };
    let inside = key.is("isInverted");
    let angle = smooth(k) * std::f32::consts::FRAC_PI_2;
    let face = |of: Of, a: f32| {
        // The middle of the cube is half a side behind the screen.
        let (sin, cos) = a.sin_cos();
        let d = if inside { 0.5 } else { -0.5 };
        let middle = (-d * sin, d * cos + if inside { -0.5 } else { 0.5 });
        let half = (cos * 0.5, sin * 0.5);
        Plane::new(
            of,
            [
                (middle.0 - half.0, middle.1 - half.1),
                (middle.0 + half.0, middle.1 + half.1),
            ],
            lying,
        )
    };
    let quarter = std::f32::consts::FRAC_PI_2;
    let turn = if inside { -way } else { way };
    space(vec![
        face(Of::Old, turn * angle),
        face(Of::New, turn * (angle - quarter)),
    ])
}

/// One slide's back is the next one.
fn flip(key: &Key, k: f32) -> Vec<Piece> {
    let (x, _) = key.way();
    let angle = smooth(k) * std::f32::consts::PI * if x > 0.0 { 1.0 } else { -1.0 };
    let (of, a) = if k < 0.5 {
        (Of::Old, angle)
    } else {
        (Of::New, angle - std::f32::consts::PI * angle.signum())
    };
    let (sin, cos) = a.sin_cos();
    let back = 0.5 * (a.sin().abs());
    space(vec![Plane::new(
        of,
        [
            (-cos * 0.5, back - sin * 0.5),
            (cos * 0.5, back + sin * 0.5),
        ],
        false,
    )])
}

/// Beside each other, and seen from the side while they pass.
fn passing(key: &Key, k: f32, gap: f32, tilt: f32, far: f32) -> Vec<Piece> {
    let (x, _) = key.way();
    let k = smooth(k);
    let mid = (k * std::f32::consts::PI).sin();
    let one = |of: Of, at: f32| {
        let angle = tilt * mid * x;
        let (sin, cos) = angle.sin_cos();
        let z = far * mid;
        Plane::new(
            of,
            [
                (at - cos * 0.5, z - sin * 0.5),
                (at + cos * 0.5, z + sin * 0.5),
            ],
            false,
        )
    };
    let step = 1.0 + gap;
    space(vec![
        one(Of::Old, x * k * step),
        one(Of::New, x * (k - 1.0) * step),
    ])
}

/// The old slide opens like two doors onto the new one, or the new one
/// closes over it.
fn doors(key: &Key, k: f32, opening: bool) -> Vec<Piece> {
    let lying = !key.vertical("dir");
    let k = smooth(k);
    let (of, open) = if opening {
        (Of::Old, k)
    } else {
        (Of::New, 1.0 - k)
    };
    let angle = open * std::f32::consts::FRAC_PI_2;
    let (sin, cos) = angle.sin_cos();
    let half = |from: (f32, f32), side: f32| {
        let hinge = 0.5 * side;
        // Towards the one who looks.
        let free = (hinge - side * cos * 0.5, -sin * 0.5);
        let ends = if side < 0.0 {
            [(hinge, 0.0), free]
        } else {
            [free, (hinge, 0.0)]
        };
        Plane {
            from,
            ..Plane::new(of, ends, lying)
        }
    };
    let mut out = if opening {
        let mut p = at(Of::New, 0.0, 0.0, 0.7 + 0.3 * k, 1.0);
        p.shade = 0.5 * (1.0 - k);
        vec![p]
    } else {
        let mut p = whole(Of::Old);
        p.shade = 0.5 * k;
        vec![p]
    };
    out.extend(space(vec![half((0.0, 0.5), -1.0), half((0.5, 1.0), 1.0)]));
    out
}

/// The slide in a grid, every cell with its own way to go. `cell` gets the
/// middle of the cell and a random number, and gives how far it has moved,
/// its size and its alpha.
fn shattered(
    of: Of,
    (across, down): (usize, usize),
    cell: impl Fn(f32, f32, f32) -> ((f32, f32), (f32, f32), f32),
) -> Vec<Piece> {
    let (w, h) = (1.0 / across as f32, 1.0 / down as f32);
    let mut out = Vec::new();
    for y in 0..down {
        for x in 0..across {
            let (cx, cy) = ((x as f32 + 0.5) * w, (y as f32 + 0.5) * h);
            let ((dx, dy), (sx, sy), alpha) = cell(cx, cy, random(x, y));
            let alpha = (alpha.clamp(0.0, 1.0) * LEVELS).round() / LEVELS;
            if alpha <= 0.0 || sx <= 0.0 || sy <= 0.0 {
                continue;
            }
            out.push(Piece {
                of,
                from: Rect::new(x as f32 * w, y as f32 * h, w, h),
                to: Rect::new(
                    cx + dx - w * sx / 2.0,
                    cy + dy - h * sy / 2.0,
                    w * sx,
                    h * sy,
                ),
                alpha,
                shade: 0.0,
            });
        }
    }
    // Those that show alike are painted together.
    out.sort_by(|a, b| a.alpha.total_cmp(&b.alpha));
    out
}

/// The old slide's columns drawn together as cloth is, from the middle or
/// to one side.
fn cloth(k: f32, halves: bool, to: f32) -> Vec<Piece> {
    let mut out = vec![whole(Of::New)];
    let k = smooth(k);
    let folds = 7.0;
    for i in 0..COLUMNS {
        let (u, w) = (i as f32 / COLUMNS as f32, 1.0 / COLUMNS as f32);
        let place = |u: f32| {
            let left = if halves { u < 0.5 } else { to < 0.0 };
            // What is left of the cloth goes off the screen at last.
            let gather = 1.0 - k * 1.15;
            if left {
                u * gather.max(0.0) - (k - 0.87).max(0.0)
            } else {
                1.0 - (1.0 - u) * gather.max(0.0) + (k - 0.87).max(0.0)
            }
        };
        let (x0, x1) = (place(u), place(u + w * 0.999));
        let wave = (u * folds * std::f32::consts::TAU).sin();
        out.push(Piece {
            of: Of::Old,
            from: Rect::new(u, 0.0, w, 1.0),
            to: Rect::new(x0, 0.0, (x1 - x0).max(0.0) + 0.0005, 1.0 + 0.02 * k * wave),
            alpha: 1.0,
            shade: (k * 3.0).min(1.0) * 0.35 * (0.5 + 0.5 * wave),
        });
    }
    out
}

/// A page turned over from one side: what is turned shows its back.
fn page(key: &Key, k: f32, double: bool) -> Vec<Piece> {
    // From the right unless the slide is mirrored.
    let mirrored = key.is("invX");
    let k = smooth(k);
    let mut out = vec![whole(Of::New)];
    // The fold goes from the right edge to beyond the left one.
    let fold = 1.0 - k * if double { 1.0 } else { 1.12 };
    let back = ((1.0 - fold) * 0.5).min(0.22);
    let turn = |r: Rect| match mirrored {
        true => Rect::new(1.0 - r.x - r.w, r.y, r.w, r.h),
        false => r,
    };
    if fold > 0.0 {
        out.push(part(Of::Old, turn(Rect::new(0.0, 0.0, fold, 1.0))));
    }
    const STEPS: usize = 24;
    for i in 0..STEPS {
        let (a, w) = (i as f32 / STEPS as f32, 1.0 / STEPS as f32);
        // The shadow on the page below, then the rolled back of the page.
        out.push(Piece {
            alpha: (0.35 * (1.0 - a) * (1.0 - k * k) * LEVELS).round() / LEVELS,
            from: ALL,
            ..part(
                Of::Color(0),
                turn(Rect::new(fold + a * back * 0.6, 0.0, w * back * 0.6, 1.0)),
            )
        });
    }
    for i in 0..STEPS {
        let (a, w) = (i as f32 / STEPS as f32, 1.0 / STEPS as f32);
        let light = (a * std::f32::consts::PI).sin();
        out.push(Piece {
            shade: 0.45 - 0.4 * light,
            from: ALL,
            ..part(
                Of::Color(0xF4F4F4),
                turn(Rect::new(fold - a * back - w * back, 0.0, w * back, 1.0)),
            )
        });
    }
    out
}

fn through(color: u32, k: f32, at: f32) -> Vec<Piece> {
    let over = |of: Of, alpha: f32| {
        Piece {
            alpha,
            ..whole(Of::Color(color))
        }
        .on(of)
    };
    if k < at {
        over(Of::Old, k / at)
    } else {
        over(Of::New, 1.0 - (k - at) / (1.0 - at))
    }
}

impl Piece {
    fn on(self, below: Of) -> Vec<Piece> {
        vec![whole(below), self]
    }
}

/// The slides `k` of the way from the old one to the new one, back to
/// front, over black. `ratio` is the slide's width over its height, and
/// `chance` is a number of the slide, for a transition chosen by chance.
pub fn pieces(key: &str, k: f32, ratio: f32, chance: u64) -> Vec<Piece> {
    let key = Key::new(key);
    let k = k.clamp(0.0, 1.0);
    let ratio = ratio.clamp(0.1, 10.0);
    let (x, y) = key.way();
    let out_ = key.get("dir") != Some("in");
    // Rows so that cells are about square.
    let rows = |across: usize| ((across as f32 / ratio).round() as usize).clamp(4, 200);
    // From the middle, with the corners at 1.
    let far = |u: f32, v: f32| {
        let (dx, dy) = ((u - 0.5) * ratio, v - 0.5);
        dx.hypot(dy) / (ratio / 2.0).hypot(0.5)
    };
    // Clockwise from the top, 0 to 1.
    let clock = |u: f32, v: f32| {
        let a = ((u - 0.5) * ratio).atan2(0.5 - v) / std::f32::consts::TAU;
        a.rem_euclid(1.0)
    };
    let turned = |v: f32| if out_ { v } else { 1.0 - v };
    match key.name {
        "cut" if key.is("thruBlk") => match k {
            k if k < 0.34 => vec![whole(Of::Old)],
            k if k < 0.67 => vec![whole(Of::Color(0))],
            _ => vec![whole(Of::New)],
        },
        "cut" => vec![whole(if k < 0.5 { Of::Old } else { Of::New })],
        "fade" if key.is("thruBlk") => through(0, k, 0.5),
        "flash" => through(0xFFFFFF, k, 0.25),
        "push" | "pan" => {
            let k = if key.name == "pan" {
                smooth(k)
            } else {
                settle(k)
            };
            vec![
                at(Of::Old, x * k, y * k, 1.0, 1.0),
                at(Of::New, x * (k - 1.0), y * (k - 1.0), 1.0, 1.0),
            ]
        }
        "cover" => {
            let left = 1.0 - settle(k);
            let mut old = whole(Of::Old);
            old.shade = 0.3 * (1.0 - left);
            vec![old, at(Of::New, -x * left, -y * left, 1.0, 1.0)]
        }
        "pull" => {
            let gone = k * k;
            let mut new = whole(Of::New);
            new.shade = 0.3 * (1.0 - gone);
            vec![new, at(Of::Old, x * gone, y * gone, 1.0, 1.0)]
        }
        "wipe" => masked(
            if x == 0.0 { 1 } else { BARS },
            if y == 0.0 { 1 } else { BARS },
            |u, v| {
                let place = match (x, y) {
                    (x, _) if x > 0.0 => u,
                    (x, _) if x < 0.0 => 1.0 - u,
                    (_, y) if y > 0.0 => v,
                    _ => 1.0 - v,
                };
                edge(place, k, 0.12)
            },
        ),
        "strips" => masked(COLUMNS, rows(COLUMNS), |u, v| {
            let a = if x > 0.0 { u } else { 1.0 - u };
            let b = if y > 0.0 { v } else { 1.0 - v };
            edge((a + b) / 2.0, k, 0.08)
        }),
        "split" => {
            let upright = key.vertical("orient");
            masked(
                if upright { COLUMNS } else { 1 },
                if upright { 1 } else { COLUMNS },
                |u, v| {
                    let place = ((if upright { u } else { v }) - 0.5).abs() * 2.0;
                    edge(turned(place), k, 0.06)
                },
            )
        }
        "reveal" => {
            let black = key.is("thruBlk");
            let way = if key.get("dir") == Some("r") {
                1.0
            } else {
                -1.0
            };
            let (gone, here) = if black {
                (span(k, 0.0, 0.5), span(k, 0.5, 1.0))
            } else {
                (span(k, 0.0, 0.7), span(k, 0.3, 1.0))
            };
            vec![
                at(Of::Old, way * 0.06 * gone, 0.0, 1.0, 1.0 - gone),
                at(Of::New, way * 0.06 * (settle(here) - 1.0), 0.0, 1.0, here),
            ]
        }
        "randomBar" => {
            let upright = key.vertical("dir");
            let (a, b) = if upright { (120, 1) } else { (1, 80) };
            masked(a, b, |u, v| {
                let n = ((u * a as f32) as usize, (v * b as f32) as usize);
                edge(random(n.0, n.1), k, 0.15)
            })
        }
        "dissolve" => masked(64, rows(64), |u, v| {
            let n = ((u * 64.0) as usize, (v * rows(64) as f32) as usize);
            edge(random(n.0, n.1), k, 0.15)
        }),
        "circle" => masked(160, rows(160), |u, v| edge(turned(far(u, v)), k, 0.05)),
        "diamond" => masked(160, rows(160), |u, v| {
            let place = (u - 0.5).abs() + (v - 0.5).abs();
            edge(turned(place), k, 0.05)
        }),
        "plus" => masked(COLUMNS, rows(COLUMNS), |u, v| {
            let place = (u - 0.5).abs().min((v - 0.5).abs()) * 2.0;
            edge(turned(place), k, 0.04)
        }),
        "zoom" => masked(COLUMNS, COLUMNS, |u, v| {
            let place = (u - 0.5).abs().max((v - 0.5).abs()) * 2.0;
            edge(turned(place), k, 0.05)
        }),
        "checker" => {
            let down = key.vertical("dir");
            let (a, b) = if down { (8, 6 * 12) } else { (8 * 12, 6) };
            masked(a, b, |u, v| {
                let (cx, cy) = ((u * 8.0) as usize, (v * 6.0) as usize);
                let within = if down {
                    (v * 6.0).fract()
                } else {
                    (u * 8.0).fract()
                };
                let late = if (cx + cy) % 2 == 0 { 0.0 } else { 1.0 };
                edge((within + late) / 2.0, k, 0.05)
            })
        }
        "blinds" => {
            let upright = key.vertical("dir");
            let (a, b) = if upright { (8 * 16, 1) } else { (1, 6 * 16) };
            masked(a, b, |u, v| {
                let within = if upright { u * 8.0 } else { v * 6.0 };
                edge(within.fract(), k, 0.1)
            })
        }
        "wheel" | "wheelReverse" => {
            let spokes = key.get("spokes").and_then(|s| s.parse::<f32>().ok());
            let spokes = spokes.unwrap_or(4.0).clamp(1.0, 32.0).round();
            let back = key.name == "wheelReverse";
            masked(160, rows(160), |u, v| {
                let a = if back { 1.0 - clock(u, v) } else { clock(u, v) };
                edge((a * spokes).fract(), k, 0.03)
            })
        }
        "wedge" => masked(160, rows(160), |u, v| {
            let a = clock(u, v);
            edge(a.min(1.0 - a) * 2.0, k, 0.03)
        }),
        "comb" => {
            let upright = key.vertical("dir");
            let teeth = 10;
            let k = smooth(k);
            let mut out = Vec::new();
            for i in 0..teeth {
                let (a, w) = (i as f32 / teeth as f32, 1.0 / teeth as f32);
                let way = if i % 2 == 0 { 1.0 } else { -1.0 };
                let mut add = |of: Of, by: f32| {
                    let mut p = match upright {
                        true => part(of, Rect::new(a, 0.0, w, 1.0)),
                        false => part(of, Rect::new(0.0, a, 1.0, w)),
                    };
                    if upright {
                        p.to.y += by;
                    } else {
                        p.to.x += by;
                    }
                    out.push(p);
                };
                add(Of::Old, way * k);
                add(Of::New, way * (k - 1.0));
            }
            out
        }
        "newsflash" => {
            let s = settle(k);
            vec![whole(Of::Old), at(Of::New, 0.0, 0.0, s.max(0.001), 1.0)]
        }
        "prism" => cube(&key, k),
        "flip" => flip(&key, k),
        "switch" => {
            let way = if x > 0.0 { 1.0 } else { -1.0 };
            let k = smooth(k);
            let mid = (k * std::f32::consts::PI).sin();
            let one = |of: Of, side: f32, z: f32| {
                let at = side * mid * 0.55;
                Plane::new(of, [(at - 0.5, z), (at + 0.5, z)], false)
            };
            space(vec![
                one(Of::Old, way, k * 0.9),
                one(Of::New, -way, (1.0 - k) * 0.9),
            ])
        }
        "gallery" => passing(&key, k, 0.12, 0.5, 0.35),
        "conveyor" => passing(&key, k, 0.05, -0.35, 0.2),
        "ferris" => {
            let way = if x > 0.0 { 1.0 } else { -1.0 };
            let k = smooth(k);
            let one = |of: Of, a: f32| {
                let (sin, cos) = (a * std::f32::consts::FRAC_PI_2).sin_cos();
                at(of, way * sin * 1.1, (1.0 - cos) * 0.9, 1.0, 1.0)
            };
            vec![one(Of::Old, k), one(Of::New, k - 1.0)]
        }
        "doors" => doors(&key, k, true),
        "window" => doors(&key, k, false),
        "warp" | "flythrough" => {
            let into = match key.name {
                "warp" => key.get("dir") == Some("in"),
                _ => key.get("dir") != Some("out"),
            };
            let (gone, here) = (span(k, 0.0, 0.6), span(k, 0.3, 1.0));
            let bounce = if key.is("hasBounce") {
                0.05 * (here * std::f32::consts::PI).sin()
            } else {
                0.0
            };
            let (old, new) = if into {
                (1.0 + 0.8 * gone * gone, 0.5 + 0.5 * settle(here) + bounce)
            } else {
                (1.0 - 0.5 * gone * gone, 1.8 - 0.8 * settle(here) - bounce)
            };
            vec![
                at(Of::Old, 0.0, 0.0, old, 1.0 - gone),
                at(Of::New, 0.0, 0.0, new, here),
            ]
        }
        "vortex" => {
            let mut out = vec![Piece {
                alpha: span(k, 0.35, 1.0),
                ..whole(Of::New)
            }];
            out.extend(shattered(Of::Old, (28, rows(28)), |u, v, r| {
                // Drawn into the middle, those near it first.
                let t = span(k, 0.35 * far(u, v), 0.5 + 0.35 * far(u, v)).powi(2);
                let a = t * (3.0 + r);
                let (dx, dy) = ((u - 0.5) * ratio, v - 0.5);
                let (sin, cos) = a.sin_cos();
                let (nx, ny) = (dx * cos - dy * sin, dx * sin + dy * cos);
                let to = ((nx * (1.0 - t) - dx) / ratio, ny * (1.0 - t) - dy);
                (to, (1.0 - 0.8 * t, 1.0 - 0.8 * t), 1.0 - t)
            }));
            out
        }
        "shred" => {
            let strips = key.get("pattern") != Some("rectangle");
            let out_ = key.get("dir") == Some("out");
            let grid = if strips { (24, 1) } else { (12, rows(12)) };
            let one = |of: Of, t: f32| {
                shattered(of, grid, move |u, v, r| {
                    let t = t * (0.7 + 0.3 * r);
                    let s = if out_ { 1.0 + 1.2 * t } else { 1.0 - 0.8 * t };
                    let apart = if out_ { 1.5 * t } else { -0.6 * t };
                    (
                        ((u - 0.5) * apart, (v - 0.5) * apart),
                        (s, s),
                        1.0 - t * 1.4,
                    )
                })
            };
            if k < 0.5 {
                one(Of::Old, smooth(k * 2.0))
            } else {
                one(Of::New, smooth(2.0 - 2.0 * k))
            }
        }
        "ripple" => {
            let from = match key.get("dir") {
                Some("lu") => (0.0, 0.0),
                Some("ru") => (1.0, 0.0),
                Some("ld") => (0.0, 1.0),
                Some("rd") => (1.0, 1.0),
                _ => (0.5, 0.5),
            };
            let corner = from != (0.5, 0.5);
            let long = ratio.hypot(1.0) * if corner { 1.0 } else { 0.5 };
            let way = |u: f32, v: f32| ((u - from.0) * ratio).hypot(v - from.1) / long;
            let grid = (48, rows(48));
            let mut out = shattered(Of::Old, grid, |_, _, _| ((0.0, 0.0), (1.02, 1.02), 1.0));
            out.extend(shattered(Of::New, grid, |u, v, _| {
                // The new slide comes with the wave, which lifts it.
                let d = way(u, v);
                let here = edge(d, k, 0.35);
                let lift = 0.03 * (here.clamp(0.0, 1.0) * std::f32::consts::PI).sin();
                let to = ((u - from.0) * lift, (v - from.1) * lift);
                (to, (1.02 + lift * 4.0, 1.02 + lift * 4.0), here)
            }));
            out
        }
        "honeycomb" | "glitter" => {
            let grid = (30, rows(30));
            let mut out = vec![whole(Of::Old)];
            out.extend(shattered(Of::New, grid, |u, v, r| {
                let place = match (key.name, x, y) {
                    ("honeycomb", ..) => far(u, v),
                    (_, x, _) if x < 0.0 => 1.0 - u,
                    (_, x, _) if x > 0.0 => u,
                    (_, _, y) if y < 0.0 => 1.0 - v,
                    _ => v,
                };
                let here = edge(place * 0.6 + r * 0.4, k, 0.35).clamp(0.0, 1.0);
                // Every cell turns around once as it comes.
                let turned = (here * std::f32::consts::PI * 1.5).cos().abs();
                let size = if here >= 1.0 { 1.0 } else { turned.max(0.05) };
                (
                    (0.0, 0.0),
                    (size, if here >= 1.0 { 1.0 } else { here }),
                    here * 2.0,
                )
            }));
            out
        }
        "prstTrans" => preset(&key, k, ratio),
        "random" => {
            const SOME: [&str; 8] = [
                "push dir=u",
                "wipe dir=l",
                "split orient=vert dir=out",
                "circle",
                "prism dir=l",
                "blinds dir=vert",
                "cover dir=l",
                "gallery dir=l",
            ];
            pieces(SOME[(chance % SOME.len() as u64) as usize], k, ratio, 0)
        }
        // Among them those not known.
        _ => vec![
            whole(Of::Old),
            Piece {
                alpha: k,
                ..whole(Of::New)
            },
        ],
    }
}

/// The transitions of the 2013 file format, which have a name of their own.
fn preset(key: &Key, k: f32, ratio: f32) -> Vec<Piece> {
    let side = if key.is("invX") { -1.0 } else { 1.0 };
    let rows = |across: usize| ((across as f32 / ratio).round() as usize).clamp(4, 200);
    match key.get("prst").unwrap_or_default() {
        "fallOver" => {
            // It stands on its lower edge and falls away from us.
            let angle = k * k * std::f32::consts::FRAC_PI_2;
            let (sin, cos) = angle.sin_cos();
            let mut out = vec![whole(Of::New)];
            out.extend(space(vec![Plane {
                alpha: 1.0 - span(k, 0.8, 1.0),
                ..Plane::new(Of::Old, [(0.5 - cos, sin), (0.5, 0.0)], true)
            }]));
            out
        }
        "curtains" => cloth(k, true, 0.0),
        "drape" => cloth(k, false, -side),
        "wind" => {
            let mut out = vec![whole(Of::New)];
            for i in 0..COLUMNS {
                let (u, w) = (i as f32 / COLUMNS as f32, 1.0 / COLUMNS as f32);
                let wave = ((u * 2.0 - k * 2.5) * std::f32::consts::TAU).sin() * k.min(0.3);
                let gone = k * k * 1.3;
                out.push(Piece {
                    of: Of::Old,
                    from: Rect::new(u, 0.0, w, 1.0),
                    to: Rect::new(u - side * gone, 0.12 * wave, w * 1.02, 1.0),
                    alpha: 1.0,
                    shade: (0.6 * wave).max(0.0),
                });
            }
            out
        }
        "fracture" | "prestige" => {
            let mut out = vec![whole(Of::New)];
            out.extend(shattered(Of::Old, (14, rows(14)), |u, v, r| {
                let t = span(k, 0.35 * r, 0.65 + 0.35 * r);
                let fall = t * t * (1.2 - 0.3 * v);
                (
                    ((u - 0.5) * 0.5 * t, fall),
                    (1.0 - 0.3 * t, 1.0 - 0.3 * t),
                    1.6 - 1.6 * t,
                )
            }));
            out
        }
        "crush" => {
            let s = 1.0 - smooth(span(k, 0.0, 0.8));
            let mut old = at(Of::Old, 0.0, 0.0, s.max(0.001), 1.0);
            old.shade = 0.4 * (1.0 - s);
            old.alpha = 1.0 - span(k, 0.7, 1.0);
            vec![whole(Of::New), old]
        }
        "airplane" | "origami" => {
            let small = 1.0 - 0.8 * smooth(span(k, 0.0, 0.5));
            let away = span(k, 0.4, 1.0).powi(2) * 1.4;
            vec![
                whole(Of::New),
                at(Of::Old, side * away, -0.5 * away, small, 1.0),
            ]
        }
        "pageCurlDouble" => page(key, k, true),
        "pageCurlSingle" | "peelOff" => page(key, k, false),
        _ => vec![
            whole(Of::Old),
            Piece {
                alpha: k,
                ..whole(Of::New)
            },
        ],
    }
}

/// What the middle of a small picture's cells shows half way: 0xRRGGBB for
/// `across` times `down` cells, row by row.
pub fn picture(key: &str, (across, down): (usize, usize), old: u32, new: u32) -> Vec<u32> {
    let ratio = across as f32 / down.max(1) as f32;
    let all = pieces(key, 0.45, ratio, 0);
    let mix = |a: u32, b: u32, k: f32| {
        let part = |shift: u32| {
            let of = |c: u32| ((c >> shift) & 255) as f32;
            ((of(a) + (of(b) - of(a)) * k).round() as u32) << shift
        };
        part(16) | part(8) | part(0)
    };
    let mut cells = vec![0x202020; across * down];
    for p in &all {
        let color = match p.of {
            Of::Old => old,
            Of::New => new,
            Of::Color(c) => c,
        };
        let color = mix(color, 0, p.shade);
        // The cells whose middle is inside.
        let cells_in = |from: f32, long: f32, n: usize| {
            let first = (from * n as f32 - 0.5).ceil().max(0.0) as usize;
            let end = ((from + long) * n as f32 - 0.5).ceil().max(0.0) as usize;
            first.min(n)..end.min(n)
        };
        for y in cells_in(p.to.y, p.to.h, down) {
            for x in cells_in(p.to.x, p.to.w, across) {
                let c = &mut cells[y * across + x];
                *c = mix(*c, color, p.alpha);
            }
        }
    }
    cells
}

#[cfg(test)]
#[path = "transitions_tests.rs"]
mod tests;
