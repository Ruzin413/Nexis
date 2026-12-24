//! The building blocks of decorations. Each draws itself into its box `at`,
//! in its `color` or `colors`:
//!
//! - `rect` (`corner`, `turn`, `gradient`), `circle` (`hole` from 0 to 1),
//!   `outline` (`width`, `dash`, `corner`), `line`, `shape` (`form`: a preset
//!   of PowerPoint, `adjust`, `turn`), `area` (`points` in percent of the box)
//! - `glow`: a cloud of light that fades out (`strength`)
//! - `bars`: `count` columns that grow from `low`
//! - `tiles`: squares of `size` with quarters of circles (`seed`)
//! - `waves`: one for each color (`count` across, `depth`)
//! - `dots`: `step` apart, from `small` to `large` along `way`
//! - `rings`: `count` thin circles; `rays`: `count` beams
//! - `track`: a line with round corners through `stops`, with `stations`
//! - `garland`: `count` swags of flowers of `size`, with leaves
//! - `rosette`: a flower with rings of `petals`
//! - `braid`: a border of woven waves (`depth`, `step`, `strands`)
//! - `corners`: an ornament of `size` in each corner of the box
//! - `wreath`: `count` leaves of `size` on a ring
//! - `seal`: with ribbons; `confetti`: `count` small forms (`seed`)
//! - `icons`: `names` at `places` (left, top, size)
//! - `letters`: `text` of `size`; `picture`: a landscape (`scene`)

use std::collections::BTreeMap;
use std::f64::consts::PI;

use super::colors::{Spec, c};
use super::draw::{Align, Anchor, Box4, Draw, Fill, Line, Paint, Pen, Words, polar};
use super::recipe::{Back, Decor};

/// Of small forms in one ornament; a recipe cannot ask for more.
const MOST: usize = 2500;

fn within(v: Option<f64>, usual: f64, least: f64, most: f64) -> f64 {
    let v = v.filter(|v| v.is_finite()).unwrap_or(usual);
    v.clamp(least, most)
}

fn count(v: Option<f64>, usual: usize, most: usize) -> usize {
    within(v, usual as f64, 1.0, most as f64) as usize
}

/// Numbers that look like chance and are the same every time.
struct Pick(u64);

impl Pick {
    fn new(seed: Option<f64>, usual: f64) -> Pick {
        Pick(within(seed, usual, 0.0, 1e6) as u64 * 7919 + 1)
    }

    fn number(&mut self, below: usize) -> usize {
        self.0 = (self.0 * 1_103_515_245 + 12_345) & 0x7FFF_FFFF;
        (self.0 >> 12) as usize % below.max(1)
    }

    fn share(&mut self) -> f64 {
        self.number(1000) as f64 / 1000.0
    }
}

/// The colors of an ornament that names none.
pub(super) fn usual(kind: &str) -> &'static [&'static str] {
    match kind {
        "line" | "icons" => &["text"],
        "rays" => &["accent1@20"],
        "tiles" => &["accent1", "accent2", "accent3", "back2"],
        "garland" => &["accent2", "accent3"],
        "rosette" => &["accent1", "accent2"],
        "seal" => &["accent1", "back", "accent2"],
        "confetti" => &["accent1", "accent2", "accent3"],
        _ => &["accent1"],
    }
}

fn colors(i: &Decor) -> Vec<Spec> {
    if !i.colors.is_empty() {
        i.colors.iter().map(|v| c(v)).collect()
    } else if !i.color.is_empty() {
        vec![c(&i.color)]
    } else {
        usual(&i.kind).iter().map(|v| c(v)).collect()
    }
}

pub(super) fn fill(back: &Back) -> Fill {
    match back {
        Back::One(color) => Fill::One(c(color)),
        Back::Two { from, to, angle } => Fill::Along(*angle, vec![(0, c(from)), (100, c(to))]),
    }
}

fn dash(name: &str) -> Option<&'static str> {
    ["dash", "sysDash", "lgDash", "sysDot", "dot"]
        .into_iter()
        .find(|d| *d == name)
}

/// Whether there is a building block of this name.
pub fn is_known(kind: &str) -> bool {
    KINDS.contains(&kind)
}

/// All building blocks.
pub const KINDS: [&str; 24] = [
    "rect", "outline", "circle", "glow", "line", "shape", "area", "bars", "tiles", "waves", "dots",
    "rings", "rays", "track", "garland", "rosette", "braid", "corners", "seal", "wreath",
    "confetti", "icons", "letters", "picture",
];

pub(super) fn draw(d: &mut Draw, i: &Decor) {
    let (width, height) = d.style.size;
    let [x, y, w, h] = i.at.unwrap_or([0.0, 0.0, width, height]);
    let sane = |v: f64, usual: f64| if v.is_finite() { v } else { usual };
    // A little outside of the slide is fine.
    let at = (
        sane(x, 0.0).clamp(-2.0 * width, 2.0 * width),
        sane(y, 0.0).clamp(-2.0 * height, 2.0 * height),
        sane(w, width).clamp(0.0, 3.0 * width),
        sane(h, height).clamp(0.0, 3.0 * height),
    );
    let line_kind = matches!(i.kind.as_str(), "line" | "track" | "icons" | "letters");
    if !line_kind && (at.2 < 1.0 || at.3 < 1.0) {
        return;
    }
    match i.kind.as_str() {
        "rect" => rect(d, i, at),
        "outline" => outline(d, i, at),
        "circle" => circle(d, i, at),
        "glow" => glow(d, i, at),
        "line" => {
            let line = Line {
                dash: dash(&i.dash),
                ..Line::new(colors(i)[0], within(i.width, 2.0, 0.25, 60.0))
            };
            d.line((at.0, at.1), (at.0 + at.2, at.1 + at.3), line);
        }
        "shape" => shape(d, i, at),
        "area" => area(d, i, at),
        "bars" => bars(d, i, at),
        "tiles" => tiles(d, i, at),
        "waves" => waves(d, i, at),
        "dots" => dots(d, i, at),
        "rings" => rings(d, i, at),
        "rays" => rays(d, i, at),
        "track" => track(d, i),
        "garland" => garland(d, i, at),
        "rosette" => rosette(d, i, at),
        "braid" => braid(d, i, at),
        "corners" => corners(d, i, at),
        "seal" => seal(d, i, at),
        "wreath" => wreath(d, i, at),
        "confetti" => confetti(d, i, at),
        "icons" => {
            let all = colors(i);
            let weight = within(i.weight, 1.6, 0.5, 4.0);
            for (k, (name, p)) in i.names.iter().zip(&i.places).take(60).enumerate() {
                let size = p[2].clamp(8.0, height);
                let (x, y) = (p[0] + size / 2.0, p[1] + size / 2.0);
                d.icon(name, x, y, size, all[k % all.len()], weight);
            }
        }
        "letters" => {
            let size = within(i.size, 200.0, 8.0, 600.0);
            let words = Words {
                head: true,
                align: Align::of(&i.align),
                anchor: Anchor::Middle,
                wrap: false,
                name: "Ornament",
                ..Words::new(&i.text, size, colors(i)[0])
            };
            d.text(at, words);
        }
        "picture" => {
            let scene = count(i.scene.map(|s| s + 1.0), 1, 3) - 1;
            scenery(d, at, scene, 0.0, &BTreeMap::new());
        }
        // One nobody knows is left out.
        _ => {}
    }
}

fn rect(d: &mut Draw, i: &Decor, at: Box4) {
    let paint = i
        .gradient
        .as_ref()
        .map_or_else(|| Fill::One(colors(i)[0]), fill);
    let turn = within(i.turn, 0.0, -360.0, 360.0);
    let p = Paint {
        turn,
        ..Paint::fill(paint, "Rectangle")
    };
    d.rect(at, within(i.corner, 0.0, 0.0, 400.0), p);
}

fn outline(d: &mut Draw, i: &Decor, at: Box4) {
    let line = Line {
        dash: dash(&i.dash),
        ..Line::new(colors(i)[0], within(i.width, 2.0, 0.25, 80.0))
    };
    let p = Paint {
        line: Some(line),
        name: "Border",
        ..Paint::default()
    };
    d.rect(at, within(i.corner, 0.0, 0.0, 400.0), p);
}

fn circle(d: &mut Draw, i: &Decor, at: Box4) {
    let color = colors(i)[0];
    let (x, y, w, _) = at;
    match i.hole {
        Some(hole) => {
            let r = w / 2.0;
            let mut pen = Pen::default();
            pen.ring(r, r, r, false)
                .ring(r, r, r * within(Some(hole), 0.6, 0.05, 0.98), true);
            d.path((x, y, w, w), &pen, Paint::fill(color, "Ring"));
        }
        None => d.shape("ellipse", at, &[], Paint::fill(color, "Circle")),
    }
}

fn glow(d: &mut Draw, i: &Decor, at: Box4) {
    let color = colors(i)[0];
    let a = within(i.strength, 80.0, 0.0, 100.0);
    let part = |share: f64| color.see_through((a * share).round() as u32);
    // The gradient ends at the corners of the box: 70 is the edge.
    let stops = vec![
        (0, part(1.0)),
        (28, part(0.62)),
        (50, part(0.22)),
        (70, part(0.0)),
        (100, part(0.0)),
    ];
    d.shape("ellipse", at, &[], Paint::fill(Fill::Round(stops), "Glow"));
}

fn shape(d: &mut Draw, i: &Decor, at: Box4) {
    let form = match ed_shapes::preset(&i.form) {
        Some(_) => i.form.as_str(),
        None => "ellipse",
    };
    let flip: String = i.flip.chars().filter(|c| "hv".contains(*c)).collect();
    let p = Paint {
        turn: within(i.turn, 0.0, -360.0, 360.0),
        flip: &flip,
        ..Paint::fill(colors(i)[0], "Shape")
    };
    let sane = |v: &f64| within(Some(*v), 0.0, -3e7, 3e7);
    let adjust: Vec<f64> = i.adjust.iter().map(sane).collect();
    d.shape(form, at, &adjust[..adjust.len().min(8)], p);
}

fn area(d: &mut Draw, i: &Decor, at: Box4) {
    let place = |p: &[f64; 2]| (p[0] * at.2 / 100.0, p[1] * at.3 / 100.0);
    let points: Vec<_> = i.points.iter().take(MOST).map(place).collect();
    if points.len() > 2 {
        let mut pen = Pen::default();
        pen.polygon(&points);
        d.path(at, &pen, Paint::fill(colors(i)[0], "Area"));
    }
}

fn bars(d: &mut Draw, i: &Decor, (x, y, w, h): Box4) {
    let n = count(i.count, 6, 40);
    let low = within(i.low, 0.2, 0.0, 1.0);
    let all = colors(i);
    let step = w / n as f64;
    let gap = within(i.gap, 0.0, 0.0, step * 0.8);
    let bend = within(i.bend, 1.25, 0.2, 5.0);
    for k in 0..n {
        let t = k as f64 / (n.max(2) - 1) as f64;
        let high = h * (low + (1.0 - low) * t.powf(bend));
        let at = (x + k as f64 * step, y + h - high, step - gap, high);
        d.rect(at, 0.0, Paint::fill(all[k % all.len()], "Bar"));
    }
}

fn tiles(d: &mut Draw, i: &Decor, (x, y, w, h): Box4) {
    let s = within(i.size, 120.0, 16.0, 720.0);
    let all = colors(i);
    let mut pick = Pick::new(i.seed, 1.0);
    let mut before = None;
    let (rows, cols) = ((h / s).round() as usize, (w / s).round() as usize);
    for place in 0..(rows * cols).min(400) {
        let at = (
            x + (place % cols) as f64 * s,
            y + (place / cols) as f64 * s,
            s,
            s,
        );
        let mut one = |not: Option<Spec>| {
            let left: Vec<Spec> = all.iter().copied().filter(|v| Some(*v) != not).collect();
            match left.len() {
                0 => all[0],
                n => left[pick.number(n)],
            }
        };
        let a = one(before);
        let b = one(Some(a));
        before = Some(a);
        d.rect(at, 0.0, Paint::fill(a, "Tile"));
        let kind = pick.number(5);
        let mut pen = Pen::default();
        let mut turn = 0.0;
        if kind < 3 {
            let k = 0.5523 * s;
            pen.m(0.0, 0.0).l(s, 0.0).c((s, k), (k, s), (0.0, s)).z();
            turn = 90.0 * pick.number(4) as f64;
        } else if kind == 3 {
            pen.ring(s / 2.0, s / 2.0, s * 0.31, false);
        } else {
            let (r, q) = (s / 2.0, 0.5523 * s / 2.0);
            pen.m(0.0, 0.0)
                .c((q, 0.0), (r, r - q), (r, r))
                .c((r, r + q), (q, s), (0.0, s))
                .z()
                .m(s, 0.0)
                .l(s, s)
                .c((s - q, s), (r, r + q), (r, r))
                .c((r, r - q), (s - q, 0.0), (s, 0.0))
                .z();
            turn = 90.0 * pick.number(2) as f64;
        }
        let p = Paint {
            turn,
            ..Paint::fill(b, "Tile")
        };
        d.path(at, &pen, p);
    }
}

fn waves(d: &mut Draw, i: &Decor, at: Box4) {
    let (w, h) = (at.2, at.3);
    let all = colors(i);
    let deep = within(i.depth, 30.0, 0.0, h / 2.0);
    let many = within(i.count, 1.5, 0.25, 20.0);
    for (k, color) in all.iter().enumerate() {
        let k_ = k as f64;
        let top = deep + (h - deep) * k_ / (all.len() as f64 + 0.6);
        let deep = deep * (1.0 - 0.18 * k_).max(0.2);
        let f = 2.0 * PI * (many + 0.35 * k_) / w;
        let phase = PI * (k % 2) as f64;
        let y = |x: f64| top + deep * (f * x + phase).sin();
        let slope = |x: f64| deep * f * (f * x + phase).cos();
        let mut pen = Pen::default();
        pen.m(0.0, y(0.0));
        let pieces = 24;
        let step = w / f64::from(pieces);
        for n in 0..pieces {
            let (a, b) = (f64::from(n) * step, f64::from(n + 1) * step);
            let third = step / 3.0;
            pen.c(
                (a + third, y(a) + slope(a) * third),
                (b - third, y(b) - slope(b) * third),
                (b, y(b)),
            );
        }
        pen.l(w, h).l(0.0, h).z();
        d.path(at, &pen, Paint::fill(*color, "Wave"));
    }
}

fn dots(d: &mut Draw, i: &Decor, at: Box4) {
    let (w, h) = (at.2, at.3);
    // Not more than the file and the eye can bear.
    let step = within(i.step, 24.0, 6.0, 400.0).max((w * h / MOST as f64).sqrt());
    let (a, b) = (
        within(i.small, 3.0, 0.0, step),
        within(i.large, 3.0, 0.0, step),
    );
    let mut pen = Pen::default();
    for r in 0..(h / step) as usize {
        for k in 0..(w / step) as usize {
            let (x, y) = ((k as f64 + 0.5) * step, (r as f64 + 0.5) * step);
            let t = match i.way.as_str() {
                "left" => 1.0 - x / w,
                "down" => y / h,
                "up" => 1.0 - y / h,
                _ => x / w,
            };
            let size = a + (b - a) * t;
            if size > 0.4 {
                pen.ring(x, y, size, false);
            }
        }
    }
    if !pen.0.is_empty() {
        d.path(at, &pen, Paint::fill(colors(i)[0], "Dots"));
    }
}

fn rings(d: &mut Draw, i: &Decor, (x, y, w, h): Box4) {
    let n = count(i.count, 8, 60);
    let color = colors(i)[0];
    let width = within(i.width, 1.5, 0.25, 60.0);
    for k in 1..=n {
        let r = w / 2.0 * k as f64 / n as f64;
        let p = Paint::line(color, width, "Ring");
        d.dot(x + w / 2.0, y + h / 2.0, r, p);
    }
}

fn rays(d: &mut Draw, i: &Decor, (x, y, w, _): Box4) {
    let n = count(i.count, 16, 180);
    let r = w / 2.0;
    let mut pen = Pen::default();
    for k in 0..n {
        let a = 360.0 * k as f64 / n as f64;
        let (p, q) = (polar(r, r, r, a), polar(r, r, r, a + 180.0 / n as f64));
        pen.polygon(&[(r, r), p, q]);
    }
    let paint = Paint::fill(colors(i)[0], "Beams");
    d.path((x, y, w, w), &pen, paint);
}

fn track(d: &mut Draw, i: &Decor) {
    let far = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1);
    let mut points: Vec<(f64, f64)> = Vec::new();
    for s in i.stops.iter().take(200) {
        let p = (s[0].clamp(-4000.0, 8000.0), s[1].clamp(-4000.0, 8000.0));
        if points.last().is_none_or(|l| far(*l, p) > 1.0) {
            points.push(p);
        }
    }
    if points.len() < 2 {
        return;
    }
    let least = |f: fn(&(f64, f64)) -> f64| points.iter().map(f).fold(f64::MAX, f64::min);
    let most = |f: fn(&(f64, f64)) -> f64| points.iter().map(f).fold(f64::MIN, f64::max);
    let (x, y) = (least(|p| p.0), least(|p| p.1));
    let at = (
        x,
        y,
        (most(|p| p.0) - x).max(1.0),
        (most(|p| p.1) - y).max(1.0),
    );
    let width = within(i.width, 14.0, 0.5, 80.0);
    let bend = within(i.bend, 46.0, 0.0, 400.0);
    let color = colors(i)[0];
    let mut pen = Pen::default();
    pen.m(points[0].0 - x, points[0].1 - y);
    for p in points.windows(3) {
        let toward = |q: (f64, f64)| {
            let long = far(p[1], q);
            let k = bend.min(long / 2.0) / long;
            (
                p[1].0 + (q.0 - p[1].0) * k - x,
                p[1].1 + (q.1 - p[1].1) * k - y,
            )
        };
        let (a, b) = (toward(p[0]), toward(p[2]));
        pen.l(a.0, a.1).q((p[1].0 - x, p[1].1 - y), b);
    }
    let end = points[points.len() - 1];
    pen.l(end.0 - x, end.1 - y);
    d.path(at, &pen, Paint::line(color, width, "Line"));
    let long: f64 = points.windows(2).map(|p| far(p[0], p[1])).sum();
    for t in i.stations.iter().take(60) {
        let mut left = t.clamp(0.0, 1.0) * long;
        let last = points.len() - 2;
        for (n, p) in points.windows(2).enumerate() {
            let piece = far(p[0], p[1]);
            if left > piece && n < last {
                left -= piece;
                continue;
            }
            let k = (left / piece).min(1.0);
            let (x, y) = (
                p[0].0 + (p[1].0 - p[0].0) * k,
                p[0].1 + (p[1].1 - p[0].1) * k,
            );
            let paint = Paint {
                line: Some(Line::new(color, width * 0.4)),
                ..Paint::fill(c("back"), "Station")
            };
            d.dot(x, y, width * 0.95, paint);
            break;
        }
    }
}

fn garland(d: &mut Draw, i: &Decor, at: Box4) {
    let (w, h) = (at.2, at.3);
    let n = count(i.count, 5, 30);
    let size = within(i.size, 13.0, 2.0, 60.0);
    let all = colors(i);
    let step = w / n as f64;
    let many = ((step / (size * 1.7)).round() as usize).clamp(5, 60);
    let mut pens = vec![Pen::default(); all.len()];
    for s in 0..n {
        for k in usize::from(s > 0)..=many {
            let t = k as f64 / many as f64;
            let x = (s as f64 + t) * step;
            let y = size + (h - 5.0 * size) * 4.0 * t * (1.0 - t);
            pens[(k + s) % all.len()].ring(x, y, size, false);
        }
    }
    for (pen, color) in pens.iter().zip(&all) {
        d.path(at, pen, Paint::fill(*color, "Flowers"));
    }
    let (mut leaves, mut knots) = (Pen::default(), Pen::default());
    for s in 0..=n {
        let x = s as f64 * step;
        for lean in [-1.1f64, 0.0, 1.1] {
            let tip = (x + lean * size * 1.5, size * 5.4 - lean.abs() * size * 0.7);
            let (a, b) = (size * 0.75, size * 2.6);
            let side = lean * size * 0.8;
            leaves
                .m(x, size)
                .q((x - a + side, b), tip)
                .q((x + a + side, b), (x, size))
                .z();
        }
        knots.ring(x, size, size * 1.35, false);
    }
    let leaf = c(if i.leaf.is_empty() {
        "accent4"
    } else {
        &i.leaf
    });
    d.path(at, &leaves, Paint::fill(leaf, "Leaves"));
    d.path(at, &knots, Paint::fill(all[all.len() - 1], "Knots"));
}

fn rosette(d: &mut Draw, i: &Decor, (x, y, w, _): Box4) {
    let all = colors(i);
    let n = count(i.petals, 16, 90);
    let r = w / 2.0;
    let share = all.len() as f64 + 0.7;
    for (k, color) in all.iter().enumerate() {
        let far = r * (1.0 - k as f64 / share);
        let near = (r * (1.0 - (k as f64 + 1.25) / share)).max(0.0);
        let half = 180.0 / n as f64 * 1.05;
        let side = (far * 1.55 + near) / 2.55;
        let mut pen = Pen::default();
        for p in 0..n {
            let a = 360.0 * (p as f64 + 0.5 * (k % 2) as f64) / n as f64;
            let (tip, root) = (polar(r, r, far, a), polar(r, r, near, a));
            pen.m(root.0, root.1)
                .q(polar(r, r, side, a - half), tip)
                .q(polar(r, r, side, a + half), root)
                .z();
        }
        d.path((x, y, w, w), &pen, Paint::fill(*color, "Petals"));
    }
    let middle = Paint::fill(all[0], "Middle");
    d.dot(x + r, y + r, r * 0.5 / share, middle);
}

fn braid(d: &mut Draw, i: &Decor, at: Box4) {
    let (w, h) = (at.2, at.3);
    let all = colors(i);
    let deep = within(i.depth, 12.0, 0.5, 80.0);
    let step = within(i.step, 44.0, 12.0, 400.0);
    let n = |long: f64| ((long / step).round() as usize).clamp(2, 200);
    let sides = [(n(w), w), (n(h), h), (n(w), w), (n(h), h)];
    let strands = count(i.strands, 3, 8);
    let width = within(i.width, 1.25, 0.25, 12.0);
    for k in 0..strands {
        let phase = 2.0 * PI * k as f64 / strands as f64;
        let mut points = Vec::new();
        for (side, (n, _)) in sides.iter().enumerate() {
            let n_ = *n as f64;
            for q in 0..n * 4 {
                let t = q as f64 / (n_ * 4.0);
                // It comes to rest in the corners.
                let calm = (t * n_ * 1.5).min((1.0 - t) * n_ * 1.5).min(1.0);
                let s = deep * (2.0 * PI * n_ * t + phase).sin() * calm;
                points.push(match side {
                    0 => (t * w, s),
                    1 => (w - s, t * h),
                    2 => (w - t * w, h - s),
                    _ => (s, h - t * h),
                });
            }
        }
        let mut pen = Pen::default();
        pen.polygon(&points);
        d.path(at, &pen, Paint::line(all[k % all.len()], width, "Braid"));
    }
}

fn corners(d: &mut Draw, i: &Decor, (x, y, w, h): Box4) {
    let s = within(i.size, 90.0, 8.0, w.min(h).max(9.0));
    let color = colors(i)[0];
    let mut pen = Pen::default();
    for a in [0.0, 22.5, 45.0, 67.5, 90.0] {
        let far = s * if a == 45.0 {
            0.86
        } else if a == 0.0 || a == 90.0 {
            1.0
        } else {
            0.72
        };
        let near = |a: f64| {
            let p = polar(0.0, 0.0, far * 0.6, a);
            (p.0.max(0.0), p.1.max(0.0))
        };
        pen.m(0.0, 0.0)
            .q(near(a - 10.0), polar(0.0, 0.0, far, a))
            .q(near(a + 10.0), (0.0, 0.0))
            .z();
    }
    let (right, low) = (x + w - s, y + h - s);
    for (x, y, flip) in [
        (x, y, ""),
        (right, y, "h"),
        (right, low, "hv"),
        (x, low, "v"),
    ] {
        let p = Paint {
            flip,
            ..Paint::fill(color, "Corner")
        };
        d.path((x, y, s, s), &pen, p);
    }
}

fn wreath(d: &mut Draw, i: &Decor, (x, y, w, _): Box4) {
    let all = colors(i);
    let n = count(i.count, 40, 300);
    let size = within(i.size, 42.0, 4.0, 200.0);
    let (m, r) = (w / 2.0, (w / 2.0 - size * 0.7).max(2.0));
    let mut pens = vec![Pen::default(); all.len()];
    for k in 0..n {
        let a = 360.0 * k as f64 / n as f64;
        let root = polar(m, m, r, a);
        // Outside and inside of the ring in turn, all in one direction.
        let way = a + if k % 2 == 1 { 55.0 } else { 125.0 };
        let long = size * if k % 3 == 0 { 0.74 } else { 1.0 };
        let near = |lean: f64| polar(root.0, root.1, long * 0.6, way + lean);
        let tip = polar(root.0, root.1, long, way);
        pens[k % all.len()]
            .m(root.0, root.1)
            .q(near(-26.0), tip)
            .q(near(26.0), root)
            .z();
    }
    d.dot(x + m, y + m, r, Paint::line(all[0], 1.5, "Ring"));
    for (pen, color) in pens.iter().zip(&all) {
        d.path((x, y, w, w), pen, Paint::fill(*color, "Leaves"));
    }
}

fn seal(d: &mut Draw, i: &Decor, at: Box4) {
    let all = colors(i);
    let (x, y, w, h) = at;
    let r = w / 2.0;
    for lean in [-1.0, 1.0] {
        let form = [
            (0.08, r),
            (0.62, r),
            (0.8, h * 1.16),
            (0.5, h * 1.06),
            (0.28, h * 1.2),
        ];
        let mut pen = Pen::default();
        pen.polygon(&form.map(|(a, b)| (r + lean * r * a, b)));
        d.path(at, &pen, Paint::fill(all[all.len() - 1], "Ribbon"));
    }
    let round = (x, y, w, w);
    let edge: Vec<_> = (0..48)
        .map(|k| {
            let far = if k % 2 == 1 { r } else { r * 0.9 };
            polar(r, r, far, 7.5 * f64::from(k))
        })
        .collect();
    let mut pen = Pen::default();
    pen.polygon(&edge);
    d.path(round, &pen, Paint::fill(all[0], "Seal"));
    let light = all[1 % all.len()];
    let mut pen = Pen::default();
    pen.ring(r, r, r * 0.76, false).ring(r, r, r * 0.72, true);
    d.path(round, &pen, Paint::fill(light, "Ring"));
    let star: Vec<_> = (0..10)
        .map(|k| {
            let far = if k % 2 == 0 { r * 0.5 } else { r * 0.21 };
            polar(r, r, far, 36.0 * f64::from(k) - 90.0)
        })
        .collect();
    let mut pen = Pen::default();
    pen.polygon(&star);
    d.path(round, &pen, Paint::fill(light, "Star"));
}

fn confetti(d: &mut Draw, i: &Decor, (x, y, w, h): Box4) {
    let mut pick = Pick::new(i.seed, 3.0);
    let all = colors(i);
    let size = within(i.size, 26.0, 3.0, 200.0);
    let n = count(i.count, 24, 200);
    let cols = ((n as f64 * w / h).sqrt().round() as usize).max(1);
    let rows = n.div_ceil(cols);
    for k in 0..n {
        let (col, row) = ((k % cols) as f64, (k / cols) as f64);
        let cx = x + w * (col + 0.15 + 0.7 * pick.share()) / cols as f64;
        let cy = y + h * (row + 0.15 + 0.7 * pick.share()) / rows as f64;
        let s = size * (0.6 + 0.8 * pick.share());
        let color = all[k % all.len()];
        let turn = pick.number(360) as f64;
        let paint = Paint {
            turn,
            ..Paint::fill(color, "Confetti")
        };
        let half = s / 2.0;
        match pick.number(6) {
            0 => d.dot(cx, cy, s / 2.4, Paint { turn: 0.0, ..paint }),
            1 => d.dot(cx, cy, s / 2.2, Paint::line(color, s / 6.0, "Confetti")),
            2 => {
                let at = (cx - half, cy - half, s, s * 0.88);
                d.shape("triangle", at, &[], paint);
            }
            3 => {
                let mut pen = Pen::default();
                pen.m(0.0, half);
                for k in 1..=6 {
                    let y = if k % 2 == 1 { 0.0 } else { half };
                    pen.l(s * f64::from(k) / 3.0, y);
                }
                let line = Paint {
                    turn: turn % 60.0 - 30.0,
                    ..Paint::line(color, s / 7.0, "Confetti")
                };
                d.path((cx - s, cy - s / 4.0, 2.0 * s, half), &pen, line);
            }
            4 => d.shape("mathPlus", (cx - half, cy - half, s, s), &[], paint),
            _ => d.rect((cx - half, cy - s / 8.0, s, s / 4.0), 0.0, paint),
        }
    }
}

/// A landscape where a picture is to go, so that its place looks well before
/// there is one. The picture covers it.
pub(super) fn scenery(
    d: &mut Draw,
    at: Box4,
    kind: usize,
    turn: f64,
    paint: &BTreeMap<String, String>,
) {
    let color = |name: &str, usual: &str| c(paint.get(name).map_or(usual, String::as_str));
    let (sky, far) = (color("sky", "back2"), color("far", "accent1@45"));
    let (near, sun) = (color("near", "accent1"), color("sun", "accent2"));
    let (x, y, w, h) = at;
    let p = |a: f64, b: f64| (w * a, h * b);
    d.group("Picture goes here", turn, |d| {
        d.rect(at, 0.0, Paint::fill(sky, "Sky"));
        let r = w.min(h) * if kind == 1 { 0.16 } else { 0.11 };
        let (a, b) = [(0.72, 0.3), (0.5, 0.42), (0.25, 0.27)][kind % 3];
        d.dot(x + w * a, y + h * b, r, Paint::fill(sun, "Sun"));
        let (mut hills, mut meadow) = (Pen::default(), Pen::default());
        match kind % 3 {
            0 => {
                let top = [
                    (0.0, 0.62),
                    (0.24, 0.38),
                    (0.42, 0.58),
                    (0.62, 0.34),
                    (1.0, 0.66),
                ];
                let all = top.into_iter().chain([(1.0, 1.0), (0.0, 1.0)]);
                hills.polygon(&all.map(|q| p(q.0, q.1)).collect::<Vec<_>>());
                meadow
                    .m(0.0, h * 0.8)
                    .c(p(0.25, 0.66), p(0.4, 0.7), p(0.6, 0.8))
                    .c(p(0.75, 0.87), p(0.9, 0.84), p(1.0, 0.76));
            }
            1 => {
                hills
                    .m(0.0, h * 0.6)
                    .c(p(0.2, 0.5), p(0.35, 0.48), p(0.5, 0.56))
                    .c(p(0.7, 0.66), p(0.85, 0.6), p(1.0, 0.52))
                    .l(w, h)
                    .l(0.0, h)
                    .z();
                meadow
                    .m(0.0, h * 0.78)
                    .c(p(0.15, 0.84), p(0.3, 0.84), p(0.5, 0.76))
                    .c(p(0.7, 0.68), p(0.85, 0.7), p(1.0, 0.78));
            }
            _ => {
                let top = [
                    (0.0, 0.7),
                    (0.3, 0.5),
                    (0.55, 0.68),
                    (0.8, 0.36),
                    (1.0, 0.55),
                ];
                let all = top.into_iter().chain([(1.0, 1.0), (0.0, 1.0)]);
                hills.polygon(&all.map(|q| p(q.0, q.1)).collect::<Vec<_>>());
                meadow
                    .m(0.0, h * 0.86)
                    .c(p(0.3, 0.74), p(0.6, 0.78), p(1.0, 0.88));
            }
        }
        meadow.l(w, h).l(0.0, h).z();
        d.path(at, &hills, Paint::fill(far, "Hills"));
        d.path(at, &meadow, Paint::fill(near, "Meadow"));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::colors::clean;
    use crate::template::draw::Style;
    use proptest::prelude::*;

    fn style() -> Style {
        Style {
            sets: clean(&[]).into_iter().map(|s| s.1).collect(),
            look: Default::default(),
            head: "Segoe UI".into(),
            body: "Segoe UI".into(),
            lang: "en-US",
            size: (1280.0, 720.0),
        }
    }

    #[test]
    fn every_kind_draws_something() {
        let style = style();
        for kind in KINDS {
            let mut d = Draw::new(&style, Fill::One(c("back")));
            let item = Decor {
                kind: kind.into(),
                at: Some([100.0, 100.0, 400.0, 300.0]),
                points: vec![[0.0, 0.0], [100.0, 0.0], [50.0, 100.0]],
                stops: vec![[0.0, 0.0], [300.0, 0.0], [300.0, 200.0]],
                stations: vec![0.5],
                names: vec!["sun".into()],
                places: vec![[10.0, 10.0, 60.0]],
                text: "A".into(),
                form: "star5".into(),
                ..Decor::default()
            };
            draw(&mut d, &item);
            assert!(!d.items.is_empty(), "{kind}");
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        /// Whatever numbers a recipe has, it ends soon and stays small.
        #[test]
        fn wild_numbers_do_no_harm(
            kind in 0..KINDS.len(),
            at in proptest::array::uniform4(-1e9f64..1e9),
            v in proptest::array::uniform4(proptest::num::f64::ANY),
        ) {
            let style = style();
            let mut d = Draw::new(&style, Fill::One(c("back")));
            let [a, b, x, y] = v.map(Some);
            let item = Decor {
                kind: KINDS[kind].into(),
                at: Some(at),
                count: a, size: b, step: x, depth: y,
                width: a, seed: b, large: x, small: y,
                petals: a, strands: b, corner: x, turn: y,
                bend: a, low: b, gap: x, strength: y, hole: a,
                points: vec![[v[0], v[1]], [v[2], v[3]], [0.0, 0.0]],
                stops: vec![[v[0], v[1]], [v[2], v[3]], [0.0, 0.0]],
                stations: v.to_vec(),
                ..Decor::default()
            };
            draw(&mut d, &item);
            prop_assert!(d.tree().len() < 6_000_000);
            prop_assert!(!d.tree().contains("NaN") && !d.tree().contains("inf"));
        }
    }
}
