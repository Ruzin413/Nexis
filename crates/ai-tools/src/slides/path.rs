//! Drawing commands: the letters of an SVG path, which models know best.
//!
//! A path is read into straight lines and curves with absolute places, turned
//! and moved as asked, and becomes the outline of a shape of its own.

use ed_model::doc::Emu;
use ed_model::slides::{CustomForm, Transform};
use ed_shapes::{Custom, CustomCmd, CustomPath, Fill, Value};

pub(super) type At = [f64; 2];

/// Most steps in one path.
pub(super) const MAX_STEPS: usize = 2_000;
/// Farthest a point may be from the slide's corner, in units of which the
/// slide is 1000 wide.
const FAR: f64 = 3_000.0;
/// A quarter of a circle as one curve.
const ROUND: f64 = 0.552_284_749_8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Step {
    Move(At),
    Line(At),
    Curve(At, At, At),
    Close,
}

impl Step {
    fn map(self, f: impl Fn(At) -> At) -> Step {
        match self {
            Step::Move(p) => Step::Move(f(p)),
            Step::Line(p) => Step::Line(f(p)),
            Step::Curve(a, b, p) => Step::Curve(f(a), f(b), f(p)),
            Step::Close => Step::Close,
        }
    }
}

const HOW: &str = "A path is written like \"M 0 400 L 300 200 C 350 180 400 180 450 200 Z\": M moves, L draws a line, C and Q curves, A arcs, Z closes.";

/// The numbers of a path, one after the other.
struct Reader<'a> {
    text: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn skip(&mut self) {
        while let Some(b) = self.text.get(self.at)
            && (b.is_ascii_whitespace() || *b == b',')
        {
            self.at += 1;
        }
    }

    fn letter(&mut self) -> Option<u8> {
        self.skip();
        let b = *self.text.get(self.at)?;
        b.is_ascii_alphabetic().then(|| {
            self.at += 1;
            b
        })
    }

    fn number(&mut self) -> Result<f64, String> {
        self.skip();
        let start = self.at;
        let digits = |r: &mut Self| {
            while r.text.get(r.at).is_some_and(u8::is_ascii_digit) {
                r.at += 1;
            }
        };
        let sign = |r: &mut Self| {
            if matches!(r.text.get(r.at), Some(b'+' | b'-')) {
                r.at += 1;
            }
        };
        sign(self);
        digits(self);
        if self.text.get(self.at) == Some(&b'.') {
            self.at += 1;
            digits(self);
        }
        if matches!(self.text.get(self.at), Some(b'e' | b'E')) {
            self.at += 1;
            sign(self);
            digits(self);
        }
        let text = std::str::from_utf8(&self.text[start..self.at]).unwrap_or("");
        text.parse().map_err(|_| {
            let rest = String::from_utf8_lossy(&self.text[start..]);
            let rest: String = rest.chars().take(20).collect();
            format!("A number is missing in the path before \u{201c}{rest}\u{201d}. {HOW}")
        })
    }

    /// The two switches of an arc may stand without a space.
    fn switch(&mut self) -> Result<bool, String> {
        self.skip();
        match self.text.get(self.at) {
            Some(b @ (b'0' | b'1')) => {
                self.at += 1;
                Ok(*b == b'1')
            }
            _ => Err("An arc is A rx ry turn large sweep x y, where large and sweep are 0 or 1. For a circle use circle instead.".into()),
        }
    }

    fn more(&mut self) -> bool {
        self.skip();
        let next = self.text.get(self.at);
        next.is_some_and(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.'))
    }
}

/// Reads a path.
pub(super) fn read(text: &str) -> Result<Vec<Step>, String> {
    let mut r = Reader {
        text: text.as_bytes(),
        at: 0,
    };
    let mut out: Vec<Step> = Vec::new();
    let (mut now, mut start): (At, At) = ([0.0; 2], [0.0; 2]);
    // The point a smooth curve goes on from, with the letter it belongs to.
    let mut last: (u8, At) = (b'M', now);
    loop {
        let Some(letter) = r.letter() else {
            r.skip();
            if r.at < r.text.len() {
                if out.is_empty() {
                    return Err(format!("A path begins with M. {HOW}"));
                }
                return Err(format!("The path has something that is no command. {HOW}"));
            }
            break;
        };
        let own = letter.is_ascii_lowercase();
        let mut letter = letter.to_ascii_uppercase();
        if out.is_empty() && letter != b'M' {
            return Err(format!("A path begins with M. {HOW}"));
        }
        if letter == b'Z' {
            out.push(Step::Close);
            (now, last) = (start, (b'Z', start));
            continue;
        }
        loop {
            let from = if own { now } else { [0.0; 2] };
            let point = |r: &mut Reader| -> Result<At, String> {
                Ok([from[0] + r.number()?, from[1] + r.number()?])
            };
            // After a close the next line begins where the last one did.
            if letter != b'M' && matches!(out.last(), Some(Step::Close)) {
                out.push(Step::Move(now));
            }
            let mirrored = |of: &[u8]| match of.contains(&last.0) {
                true => [2.0 * now[0] - last.1[0], 2.0 * now[1] - last.1[1]],
                false => now,
            };
            let mut hold = now;
            let before = out.len();
            let to = match letter {
                b'M' => {
                    let p = point(&mut r)?;
                    out.push(Step::Move(p));
                    start = p;
                    p
                }
                b'L' => {
                    let p = point(&mut r)?;
                    out.push(Step::Line(p));
                    p
                }
                b'H' | b'V' => {
                    let v = r.number()?;
                    let p = match letter {
                        b'H' => [from[0] + v, now[1]],
                        _ => [now[0], from[1] + v],
                    };
                    out.push(Step::Line(p));
                    p
                }
                b'C' | b'S' => {
                    let a = match letter {
                        b'C' => point(&mut r)?,
                        _ => mirrored(b"CS"),
                    };
                    let (b, p) = (point(&mut r)?, point(&mut r)?);
                    out.push(Step::Curve(a, b, p));
                    hold = b;
                    p
                }
                b'Q' | b'T' => {
                    let a = match letter {
                        b'Q' => point(&mut r)?,
                        _ => mirrored(b"QT"),
                    };
                    let p = point(&mut r)?;
                    let near = |e: At| [0, 1].map(|i| e[i] + (a[i] - e[i]) * 2.0 / 3.0);
                    out.push(Step::Curve(near(now), near(p), p));
                    hold = a;
                    p
                }
                b'A' => {
                    let radii = [r.number()?, r.number()?];
                    let turn = r.number()?;
                    let (large, sweep) = (r.switch()?, r.switch()?);
                    let p = point(&mut r)?;
                    arc(now, radii, turn, large, sweep, p, &mut out);
                    p
                }
                other => {
                    return Err(format!(
                        "The path has the letter {}, which is no command. {HOW}",
                        char::from(other)
                    ));
                }
            };
            last = (letter, hold);
            now = to;
            check(out.len(), &out[before..])?;
            // More numbers after a move are lines.
            if letter == b'M' {
                letter = b'L';
            }
            if !r.more() {
                break;
            }
        }
    }
    let drawn = |s: &Step| matches!(s, Step::Line(_) | Step::Curve(..));
    if !out.iter().any(drawn) {
        return Err(format!("The path draws nothing. {HOW}"));
    }
    Ok(out)
}

fn check(count: usize, new: &[Step]) -> Result<(), String> {
    if count > MAX_STEPS {
        return Err(format!(
            "A path has at most {MAX_STEPS} steps. Draw it with fewer."
        ));
    }
    let near = |p: &At| p.iter().all(|v| v.is_finite() && v.abs() <= FAR);
    let fine = new.iter().all(|s| match s {
        Step::Move(p) | Step::Line(p) => near(p),
        Step::Curve(a, b, p) => [a, b, p].into_iter().all(near),
        Step::Close => true,
    });
    match fine {
        true => Ok(()),
        false => Err("The path goes far off the slide, which is 1000 wide.".into()),
    }
}

/// An arc of an ellipse as curves, as SVG describes it.
fn arc(from: At, radii: At, turn: f64, large: bool, sweep: bool, to: At, out: &mut Vec<Step>) {
    let [mut rx, mut ry] = radii.map(f64::abs);
    if from == to {
        return;
    }
    if !(rx > 1e-6 && ry > 1e-6) || !turn.is_finite() {
        return out.push(Step::Line(to));
    }
    let (sin, cos) = turn.to_radians().sin_cos();
    let (dx, dy) = ((from[0] - to[0]) / 2.0, (from[1] - to[1]) / 2.0);
    let (x, y) = (cos * dx + sin * dy, cos * dy - sin * dx);
    // Radii too small for the way are made just large enough.
    let grow = (x / rx).hypot(y / ry);
    if grow > 1.0 {
        (rx, ry) = (rx * grow, ry * grow);
    }
    let (a, b, c) = ((rx * ry).powi(2), (rx * y).powi(2), (ry * x).powi(2));
    let k = ((a - b - c) / (b + c)).max(0.0).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let (cx, cy) = (k * rx * y / ry, -k * ry * x / rx);
    let middle = [
        cos * cx - sin * cy + (from[0] + to[0]) / 2.0,
        sin * cx + cos * cy + (from[1] + to[1]) / 2.0,
    ];
    let begin = ((y - cy) / ry).atan2((x - cx) / rx);
    let end = ((-y - cy) / ry).atan2((-x - cx) / rx);
    let full = std::f64::consts::TAU;
    let mut sweep_by = (end - begin).rem_euclid(full);
    if !sweep {
        sweep_by -= full;
    }
    let pieces = (sweep_by.abs() / std::f64::consts::FRAC_PI_2)
        .ceil()
        .clamp(1.0, 4.0);
    let by = sweep_by / pieces;
    let reach = 4.0 / 3.0 * (by / 4.0).tan();
    let place = |u: f64, v: f64| {
        let (u, v) = (u * rx, v * ry);
        [middle[0] + cos * u - sin * v, middle[1] + sin * u + cos * v]
    };
    for i in 0..pieces as usize {
        let (s0, c0) = (begin + by * i as f64).sin_cos();
        let (s1, c1) = (begin + by * (i + 1) as f64).sin_cos();
        let end = match i + 1 == pieces as usize {
            true => to,
            false => place(c1, s1),
        };
        out.push(Step::Curve(
            place(c0 - reach * s0, s0 + reach * c0),
            place(c1 + reach * s1, s1 - reach * c1),
            end,
        ));
    }
}

/// An ellipse.
pub(super) fn ellipse(x: f64, y: f64, rx: f64, ry: f64) -> Vec<Step> {
    let at = |u: f64, v: f64| [x + u * rx, y + v * ry];
    let k = ROUND;
    vec![
        Step::Move(at(1.0, 0.0)),
        Step::Curve(at(1.0, k), at(k, 1.0), at(0.0, 1.0)),
        Step::Curve(at(-k, 1.0), at(-1.0, k), at(-1.0, 0.0)),
        Step::Curve(at(-1.0, -k), at(-k, -1.0), at(0.0, -1.0)),
        Step::Curve(at(k, -1.0), at(1.0, -k), at(1.0, 0.0)),
        Step::Close,
    ]
}

/// A rectangle with corners rounded by `round`.
pub(super) fn rectangle(x: f64, y: f64, w: f64, h: f64, round: f64) -> Vec<Step> {
    let (r, b) = (x + w, y + h);
    if round <= 0.0 {
        return vec![
            Step::Move([x, y]),
            Step::Line([r, y]),
            Step::Line([r, b]),
            Step::Line([x, b]),
            Step::Close,
        ];
    }
    let c = round.min(w / 2.0).min(h / 2.0);
    let k = c * (1.0 - ROUND);
    vec![
        Step::Move([x + c, y]),
        Step::Line([r - c, y]),
        Step::Curve([r - k, y], [r, y + k], [r, y + c]),
        Step::Line([r, b - c]),
        Step::Curve([r, b - k], [r - k, b], [r - c, b]),
        Step::Line([x + c, b]),
        Step::Curve([x + k, b], [x, b - k], [x, b - c]),
        Step::Line([x, y + c]),
        Step::Curve([x, y + k], [x + k, y], [x + c, y]),
        Step::Close,
    ]
}

/// Turned by `degrees` clockwise and scaled about `middle`, then moved.
pub(super) fn placed(steps: &[Step], middle: At, degrees: f64, scale: f64, by: At) -> Vec<Step> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let f = |p: At| {
        let (x, y) = ((p[0] - middle[0]) * scale, (p[1] - middle[1]) * scale);
        [
            middle[0] + x * cos - y * sin + by[0],
            middle[1] + x * sin + y * cos + by[1],
        ]
    };
    steps.iter().map(|s| s.map(f)).collect()
}

/// Left, top, right and bottom of what the steps draw.
pub(super) fn bounds(steps: &[Step]) -> [f64; 4] {
    let mut out = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    let mut add = |p: At| {
        out = [
            out[0].min(p[0]),
            out[1].min(p[1]),
            out[2].max(p[0]),
            out[3].max(p[1]),
        ];
    };
    let mut now = [0.0; 2];
    for s in steps {
        match *s {
            Step::Move(p) | Step::Line(p) => {
                add(p);
                now = p;
            }
            Step::Curve(a, b, p) => {
                add(p);
                for i in 0..2 {
                    for t in turns(now[i], a[i], b[i], p[i]) {
                        let u = 1.0 - t;
                        let at = |j: usize| {
                            u * u * u * now[j]
                                + 3.0 * u * u * t * a[j]
                                + 3.0 * u * t * t * b[j]
                                + t * t * t * p[j]
                        };
                        add([at(0), at(1)]);
                    }
                }
                now = p;
            }
            Step::Close => {}
        }
    }
    out
}

/// Where between 0 and 1 a curve turns back in one direction.
fn turns(p: f64, a: f64, b: f64, q: f64) -> Vec<f64> {
    let (x, y, z) = (q - p + 3.0 * (a - b), 2.0 * (p - 2.0 * a + b), a - p);
    let found = if x.abs() < 1e-9 {
        vec![-z / y]
    } else {
        let root = (y * y - 4.0 * x * z).sqrt();
        vec![(-y + root) / (2.0 * x), (-y - root) / (2.0 * x)]
    };
    found.into_iter().filter(|t| *t > 0.0 && *t < 1.0).collect()
}

/// The parts of a path that begin with a move.
fn loops(steps: &[Step]) -> Vec<Vec<Step>> {
    let mut out: Vec<Vec<Step>> = Vec::new();
    for s in steps {
        if matches!(s, Step::Move(_)) || out.is_empty() {
            out.push(vec![*s]);
        } else if let Some(now) = out.last_mut() {
            now.push(*s);
        }
    }
    out.retain(|l| l.len() > 1);
    out
}

/// Twice the area, positive when it runs clockwise on the screen.
fn area(steps: &[Step]) -> f64 {
    let ends = steps.iter().filter_map(|s| match s {
        Step::Move(p) | Step::Line(p) | Step::Curve(_, _, p) => Some(*p),
        Step::Close => None,
    });
    let ends: Vec<At> = ends.collect();
    let next = ends.iter().cycle().skip(1);
    ends.iter()
        .zip(next)
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum()
}

/// The same line drawn the other way.
fn backwards(steps: &[Step]) -> Vec<Step> {
    let mut out: Vec<Step> = Vec::with_capacity(steps.len());
    let end = |s: &Step| match s {
        Step::Move(p) | Step::Line(p) | Step::Curve(_, _, p) => Some(*p),
        Step::Close => None,
    };
    let drawn: Vec<&Step> = steps.iter().filter(|s| **s != Step::Close).collect();
    let Some(last) = drawn.last().and_then(|s| end(s)) else {
        return Vec::new();
    };
    out.push(Step::Move(last));
    for pair in drawn.windows(2).rev() {
        let Some(to) = end(pair[0]) else { continue };
        out.push(match pair[1] {
            Step::Curve(a, b, _) => Step::Curve(*b, *a, to),
            _ => Step::Line(to),
        });
    }
    if steps.contains(&Step::Close) {
        out.push(Step::Close);
    }
    out
}

fn inside(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] >= b[0] && a[1] >= b[1] && a[2] <= b[2] && a[3] <= b[3]
}

/// Parts of a drawing as the outline of one shape, and its place. `unit` is
/// how many EMU one unit of the drawing has; `filled` whether what is open
/// gets a filling too.
///
/// PowerPoint leaves a hole where one path covers a place twice, so each
/// loop is a path of its own. A loop inside another one is a hole in it.
pub(super) fn form(parts: &[Vec<Step>], unit: f64, filled: bool) -> (CustomForm, Transform) {
    let around = parts.iter().map(|p| bounds(p));
    let around = around.fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |a, b| {
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]
    });
    let emu = |v: f64| (v * unit).round() as Emu;
    let (x, y) = (emu(around[0]), emu(around[1]));
    let (w, h) = (emu(around[2]) - x, emu(around[3]) - y);
    let value = |p: At| [emu(p[0]) - x, emu(p[1]) - y].map(|v| Value::Number(v as f64));
    let command = |s: &Step| match *s {
        Step::Move(p) => CustomCmd::MoveTo(value(p)),
        Step::Line(p) => CustomCmd::LineTo(value(p)),
        Step::Curve(a, b, p) => {
            let ([a, b], [c, d], [e, f]) = (value(a), value(b), value(p));
            CustomCmd::CubicTo([a, b, c, d, e, f])
        }
        Step::Close => CustomCmd::Close,
    };
    let mut paths = Vec::new();
    for part in parts {
        // The box of a loop, which way it runs, and it with its holes.
        let mut whole: Vec<([f64; 4], bool, Vec<Step>)> = Vec::new();
        for l in loops(part) {
            let (own, clockwise) = (bounds(&l), area(&l) > 0.0);
            let closed = l.contains(&Step::Close);
            let outer = whole.iter_mut().rev();
            let mut outer = outer
                .filter(|(b, _, steps)| closed && steps.contains(&Step::Close) && inside(own, *b));
            match outer.next() {
                Some((_, way, steps)) => steps.extend(match *way == clockwise {
                    true => backwards(&l),
                    false => l,
                }),
                None => whole.push((own, clockwise, l)),
            }
        }
        paths.extend(whole.into_iter().map(|(_, _, steps)| CustomPath {
            w: w as f64,
            h: h as f64,
            fill: match filled || steps.contains(&Step::Close) {
                true => Fill::Normal,
                false => Fill::None,
            },
            stroke: true,
            cmds: steps.iter().map(command).collect(),
        }));
    }
    let custom = Custom {
        paths,
        ..Custom::default()
    };
    (CustomForm::new(&custom), Transform::new(x, y, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn near(a: [f64; 4], b: [f64; 4]) {
        let same = a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.05);
        assert!(same, "{a:?} is not {b:?}");
    }

    #[test]
    fn letters_large_and_small_say_the_same() {
        let large = read("M 10 20 L 30 20 H 40 V 50 C 40 60 30 60 20 50 Z").unwrap();
        let small = read("m10,20 20,0h10v30c0 10-10 10-20 0z").unwrap();
        assert_eq!(large, small);
        assert_eq!(large.len(), 6);
        // A smooth curve goes on with the mirrored point of the one before.
        let smooth = read("M0 0C0 10 10 10 10 0S20-10 20 0").unwrap();
        let mirrored = Step::Curve([10.0, -10.0], [20.0, -10.0], [20.0, 0.0]);
        assert_eq!(smooth[2], mirrored);
        // Something after a close begins where the closed line began.
        let two = read("M5 5 L9 5 L9 9 Z L1 1").unwrap();
        assert_eq!(two[4..], [Step::Move([5.0, 5.0]), Step::Line([1.0, 1.0])]);
    }

    #[test]
    fn arcs_reach_as_far_as_their_circle() {
        // Half a circle of radius 50 above the line, then a whole one.
        near(
            bounds(&read("M0 100 A50 50 0 0 1 100 100").unwrap()),
            [0.0, 50.0, 100.0, 100.0],
        );
        let whole = read("M0 100 A50 50 0 1 1 100 100 A50 50 0 1 1 0 100 Z").unwrap();
        near(bounds(&whole), [0.0, 50.0, 100.0, 150.0]);
        // The three quarters of a circle on the other side of its middle.
        near(
            bounds(&read("M50 0A50 50 0 11 0 50").unwrap()),
            [0.0, 0.0, 100.0, 100.0],
        );
        // Radii too small are made larger; without radii it is a line.
        near(
            bounds(&read("M0 0A1 1 0 0 1 100 0").unwrap()),
            [0.0, -50.0, 100.0, 0.0],
        );
        assert_eq!(
            read("M0 0A0 5 0 0 1 9 0").unwrap()[1],
            Step::Line([9.0, 0.0])
        );
        near(
            bounds(&ellipse(100.0, 50.0, 30.0, 20.0)),
            [70.0, 30.0, 130.0, 70.0],
        );
    }

    #[test]
    fn a_curve_is_as_large_as_it_shows_and_not_as_its_points() {
        let b = bounds(&read("M0 0 Q50 100 100 0").unwrap());
        near(b, [0.0, 0.0, 100.0, 50.0]);
    }

    #[test]
    fn what_is_wrong_is_said() {
        for (path, part) in [
            ("", "draws nothing"),
            ("M 1 2", "draws nothing"),
            ("L 1 2", "begins with M"),
            ("M 1 2 L 3", "number is missing"),
            ("M 1 2 X 3 4", "letter X"),
            ("M 1 2 L 3 4 #", "no command"),
            ("M 0 0 A 5 5 0 2 1 9 9", "0 or 1"),
            ("M 0 0 L 99999 0", "off the slide"),
            ("M 0 0 L 1e999 0", "off the slide"),
            ("M चिया", "number is missing"),
        ] {
            let error = read(path).unwrap_err();
            assert!(error.contains(part), "{path}: {error}");
        }
        let long = format!("M0 0{}", "L1 1".repeat(MAX_STEPS + 5));
        assert!(read(&long).unwrap_err().contains("at most"));
    }

    #[test]
    fn turning_and_scaling() {
        let line = [Step::Move([10.0, 0.0]), Step::Line([20.0, 0.0])];
        let moved = placed(&line, [0.0, 0.0], 90.0, 2.0, [1.0, 0.0]);
        near(bounds(&moved), [1.0, 20.0, 1.0, 40.0]);
    }

    #[test]
    fn a_ring_has_a_hole_whichever_way_it_was_drawn() {
        let ring = |inner: &str| {
            let path = read(&format!("M0 0H100V100H0Z{inner}")).unwrap();
            form(&[path], 12_192.0, true).0.raw.to_string()
        };
        let square = form(&[rectangle(0.0, 0.0, 100.0, 100.0, 0.0)], 12_192.0, true);
        assert_eq!(square.1, Transform::new(0, 0, 1_219_200, 1_219_200));
        let (same, other) = (ring("M25 25H75V75H25Z"), ring("M25 25V75H75V25Z"));
        // One path for both, and the hole runs the other way.
        assert_eq!(same.matches("<a:path ").count(), 1);
        let down = r#"<a:moveTo><a:pt x="304800" y="304800"/></a:moveTo><a:lnTo><a:pt x="304800" y="914400"/></a:lnTo>"#;
        assert!(other.contains(down), "{other}");
        let back = r#"<a:moveTo><a:pt x="304800" y="914400"/></a:moveTo><a:lnTo><a:pt x="914400" y="914400"/></a:lnTo>"#;
        assert!(same.contains(back), "{same}");
        // Side by side they are two.
        assert_eq!(ring("M125 25H175V75H125Z").matches("<a:path ").count(), 2);
    }

    proptest! {
        #[test]
        fn random_paths_never_panic(text in "[MmLlHhVvCcSsQqTtAaZz0-9 ,.eE+-]{0,200}", any in ".{0,40}") {
            for t in [text, any] {
                let Ok(steps) = read(&format!("M1 1{t}")) else { continue };
                prop_assert!(steps.len() <= MAX_STEPS + 8);
                let turned = placed(&steps, [3.0, 4.0], 33.0, 1.5, [1.0, 2.0]);
                let (_, place) = form(&[steps, turned], 12_192.0, true);
                prop_assert!(place.width >= 0 && place.height >= 0);
            }
        }
    }
}
