//! A shape as steps to calculate, and what comes out for one frame.

use ed_render::{PathCmd, Point, Rect};

/// Lengths in the formulas are EMU.
const EMU: f64 = 9525.0;
const DEGREE: f64 = 60_000.0;
const TURN: f64 = 360.0 * DEGREE;

/// An adjust value by its name in the file: `("adj1".into(), 25_000)`.
pub type Adjust = (String, i64);

/// How a part of a shape is filled, from the fill of the shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Fill {
    None,
    #[default]
    Normal,
    Lighten,
    LightenLess,
    Darken,
    DarkenLess,
}

/// One part of a shape. Parts are painted in order, each filled and then
/// stroked.
#[derive(Clone, Debug, PartialEq)]
pub struct Outline {
    pub cmds: Vec<PathCmd>,
    pub fill: Fill,
    /// Whether the line of the shape is drawn along it.
    pub stroke: bool,
}

/// A place where a connector docks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Site {
    pub at: Point,
    /// The direction in which a connector leaves, in degrees clockwise from
    /// the right.
    pub angle: f32,
}

/// A shape, ready to be calculated for any frame.
#[derive(Clone, Debug, Default)]
pub struct Geometry {
    pub(crate) adjusts: Vec<(Box<str>, Step)>,
    pub(crate) guides: Vec<Step>,
    pub(crate) handles: Vec<Handle>,
    /// Angle, x and y.
    pub(crate) sites: Vec<[Ref; 3]>,
    pub(crate) text: Option<[Ref; 4]>,
    pub(crate) paths: Vec<PathSteps>,
}

/// A number, or the value with this place: first those of [`BUILT_IN`], then
/// the adjust values, then the guides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Ref {
    Number(f64),
    Slot(u32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Step {
    pub op: Op,
    pub args: [Ref; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Op {
    Val,
    MulDiv,
    AddSub,
    AddDiv,
    IfElse,
    Abs,
    Atan2,
    CosAtan2,
    Cos,
    Max,
    Min,
    Mod,
    Pin,
    SinAtan2,
    Sin,
    Sqrt,
    Tan,
}

/// The operators by their name in the file, in the order of the packed data.
pub(crate) const OPS: [(&str, Op, usize); 17] = [
    ("val", Op::Val, 1),
    ("*/", Op::MulDiv, 3),
    ("+-", Op::AddSub, 3),
    ("+/", Op::AddDiv, 3),
    ("?:", Op::IfElse, 3),
    ("abs", Op::Abs, 1),
    ("at2", Op::Atan2, 2),
    ("cat2", Op::CosAtan2, 3),
    ("cos", Op::Cos, 2),
    ("max", Op::Max, 2),
    ("min", Op::Min, 2),
    ("mod", Op::Mod, 3),
    ("pin", Op::Pin, 3),
    ("sat2", Op::SinAtan2, 3),
    ("sin", Op::Sin, 2),
    ("sqrt", Op::Sqrt, 1),
    ("tan", Op::Tan, 2),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Handle {
    pub polar: bool,
    /// The adjust value that x (or the radius) changes, with its limits.
    pub first: Option<Range>,
    /// The same for y (or the angle).
    pub second: Option<Range>,
    pub at: [Ref; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Range {
    pub adjust: u32,
    pub min: Ref,
    pub max: Ref,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PathSteps {
    /// The size its coordinates are stated for; zero means that of the shape.
    pub w: f64,
    pub h: f64,
    pub fill: Fill,
    pub stroke: bool,
    pub cmds: Vec<Cmd>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Cmd {
    Close,
    Move([Ref; 2]),
    Line([Ref; 2]),
    /// Radii, start and sweep.
    Arc([Ref; 4]),
    Quad([Ref; 4]),
    Cubic([Ref; 6]),
}

/// The names every formula can use. The packed data counts on their order.
#[rustfmt::skip]
pub(crate) const BUILT_IN: [(&str, From); 47] = [
    ("w", From::Width(1.0)), ("h", From::Height(1.0)), ("l", From::Number(0.0)), ("t", From::Number(0.0)),
    ("r", From::Width(1.0)), ("b", From::Height(1.0)), ("hc", From::Width(2.0)), ("vc", From::Height(2.0)),
    ("ss", From::Shorter(1.0)), ("ls", From::Longer),
    ("wd2", From::Width(2.0)), ("wd3", From::Width(3.0)), ("wd4", From::Width(4.0)), ("wd5", From::Width(5.0)),
    ("wd6", From::Width(6.0)), ("wd8", From::Width(8.0)), ("wd10", From::Width(10.0)), ("wd12", From::Width(12.0)),
    ("wd16", From::Width(16.0)), ("wd32", From::Width(32.0)),
    ("hd2", From::Height(2.0)), ("hd3", From::Height(3.0)), ("hd4", From::Height(4.0)), ("hd5", From::Height(5.0)),
    ("hd6", From::Height(6.0)), ("hd8", From::Height(8.0)), ("hd10", From::Height(10.0)), ("hd12", From::Height(12.0)),
    ("hd16", From::Height(16.0)), ("hd32", From::Height(32.0)),
    ("ssd2", From::Shorter(2.0)), ("ssd3", From::Shorter(3.0)), ("ssd4", From::Shorter(4.0)), ("ssd6", From::Shorter(6.0)),
    ("ssd8", From::Shorter(8.0)), ("ssd12", From::Shorter(12.0)), ("ssd16", From::Shorter(16.0)), ("ssd32", From::Shorter(32.0)),
    ("cd2", From::Number(180.0 * DEGREE)), ("cd3", From::Number(120.0 * DEGREE)), ("cd4", From::Number(90.0 * DEGREE)),
    ("cd8", From::Number(45.0 * DEGREE)), ("3cd4", From::Number(270.0 * DEGREE)), ("3cd8", From::Number(135.0 * DEGREE)),
    ("5cd8", From::Number(225.0 * DEGREE)), ("7cd8", From::Number(315.0 * DEGREE)), ("2cd3", From::Number(240.0 * DEGREE)),
];

#[derive(Clone, Copy)]
pub(crate) enum From {
    Number(f64),
    Width(f64),
    Height(f64),
    Shorter(f64),
    Longer,
}

struct Values(Vec<f64>);

impl Values {
    /// Those that every formula can use, for a shape of this size in EMU.
    fn of(w: f64, h: f64) -> Values {
        let value = |from: &From| match from {
            From::Number(x) => *x,
            From::Width(d) => w / d,
            From::Height(d) => h / d,
            From::Shorter(d) => w.min(h) / d,
            From::Longer => w.max(h),
        };
        Values(BUILT_IN.iter().map(|(_, from)| value(from)).collect())
    }

    fn get(&self, r: Ref) -> f64 {
        match r {
            Ref::Number(v) => v,
            Ref::Slot(i) => self.0.get(i as usize).copied().unwrap_or(0.0),
        }
    }

    fn step(&self, s: &Step) -> f64 {
        let x = self.get(s.args[0]);
        let y = self.get(s.args[1]);
        let z = self.get(s.args[2]);
        let radians = |v: f64| (v / DEGREE).to_radians();
        let v = match s.op {
            Op::Val => x,
            Op::MulDiv => x * y / z,
            Op::AddSub => x + y - z,
            Op::AddDiv => (x + y) / z,
            Op::IfElse => {
                if x > 0.0 {
                    y
                } else {
                    z
                }
            }
            Op::Abs => x.abs(),
            Op::Atan2 => y.atan2(x).to_degrees() * DEGREE,
            // The cosine of the angle of (y, z) without the angle.
            Op::CosAtan2 => match y.hypot(z) {
                0.0 => x,
                d => x * y / d,
            },
            Op::SinAtan2 => x * z / y.hypot(z),
            Op::Cos => x * radians(y).cos(),
            Op::Sin => x * radians(y).sin(),
            Op::Tan => x * radians(y).tan(),
            Op::Max => x.max(y),
            Op::Min => x.min(y),
            Op::Mod => (x * x + y * y + z * z).sqrt(),
            Op::Pin => {
                if y < x {
                    x
                } else if y > z {
                    z
                } else {
                    y
                }
            }
            Op::Sqrt => x.sqrt(),
        };
        // Division by zero and the like, as in a shape without height.
        if v.is_finite() { v } else { 0.0 }
    }
}

impl Geometry {
    /// The parts to paint, in order.
    pub fn outlines(&self, frame: Rect, adjusts: &[Adjust]) -> Vec<Outline> {
        let v = self.values(frame, &self.adjusted(adjusts));
        self.paths.iter().map(|p| p.outline(&v, frame)).collect()
    }

    /// Where its text goes, before the margins of the text are taken off.
    pub fn text_area(&self, frame: Rect, adjusts: &[Adjust]) -> Rect {
        let Some(sides) = self.text else {
            return frame;
        };
        let v = self.values(frame, &self.adjusted(adjusts));
        let [l, t, r, b] = sides.map(|s| (v.get(s) / EMU) as f32);
        Rect::new(
            frame.x + l.min(r),
            frame.y + t.min(b),
            (r - l).abs(),
            (b - t).abs(),
        )
    }

    /// The places of the handles that change the shape.
    pub fn handles(&self, frame: Rect, adjusts: &[Adjust]) -> Vec<Point> {
        let v = self.values(frame, &self.adjusted(adjusts));
        self.handles.iter().map(|h| h.place(&v, frame)).collect()
    }

    /// Where connectors dock. A connector in a file names them by their
    /// place in this list.
    pub fn sites(&self, frame: Rect, adjusts: &[Adjust]) -> Vec<Site> {
        let v = self.values(frame, &self.adjusted(adjusts));
        self.sites
            .iter()
            .map(|[angle, x, y]| Site {
                at: point(v.get(*x), v.get(*y), frame),
                angle: (v.get(*angle) / DEGREE).rem_euclid(360.0) as f32,
            })
            .collect()
    }

    /// The adjust values of the shape as it is without any stated.
    pub fn defaults(&self) -> Vec<Adjust> {
        let values = self.adjusted(&[]);
        let names = self.adjusts.iter().map(|(n, _)| n.to_string());
        names.zip(values.iter().map(|v| *v as i64)).collect()
    }

    /// All adjust values after handle number `handle` is dragged to `to`, as
    /// near as the limits of the shape allow.
    pub fn drag(&self, handle: usize, to: Point, frame: Rect, adjusts: &[Adjust]) -> Vec<Adjust> {
        let mut now = self.adjusted(adjusts);
        if let Some(h) = self.handles.get(handle) {
            if h.polar {
                self.drag_polar(h, to, frame, &mut now);
            } else {
                // Moving one way can shift the other.
                for _ in 0..2 {
                    self.drag_along(h, h.first, |p| p.x - to.x, frame, &mut now);
                    self.drag_along(h, h.second, |p| p.y - to.y, frame, &mut now);
                }
            }
        }
        let names = self.adjusts.iter().map(|(n, _)| n.to_string());
        names.zip(now.iter().map(|v| v.round() as i64)).collect()
    }

    fn drag_along(
        &self,
        h: &Handle,
        range: Option<Range>,
        off: impl Fn(Point) -> f32,
        frame: Rect,
        now: &mut [f64],
    ) {
        let Some((i, lo, hi)) = self.limits(range, frame, now) else {
            return;
        };
        let start = now[i];
        let mut miss = |x: f64| {
            now[i] = x;
            f64::from(off(h.place(&self.values(frame, now), frame)))
        };
        // Nearly all handles follow their value in a straight line.
        let mut a = start.clamp(lo, hi);
        let mut b = if a + 1000.0 <= hi {
            a + 1000.0
        } else {
            a - 1000.0
        }
        .clamp(lo, hi);
        let (mut fa, mut fb) = (miss(a), miss(b));
        let mut best = if fa.abs() <= fb.abs() {
            (fa, a)
        } else {
            (fb, b)
        };
        for _ in 0..12 {
            if best.0.abs() < 0.01 || (fb - fa).abs() < 1e-9 {
                break;
            }
            let c = (b - fb * (b - a) / (fb - fa)).clamp(lo, hi);
            if c == b {
                break;
            }
            (a, fa) = (b, fb);
            (b, fb) = (c, miss(c));
            if fb.abs() < best.0.abs() {
                best = (fb, b);
            }
        }
        if best.0.abs() > 0.5 {
            let (cost, x) = lowest(lo, hi, |x| miss(x).abs());
            if cost < best.0.abs() - 0.01 {
                best.1 = x;
            }
        }
        now[i] = best.1;
    }

    fn drag_polar(&self, h: &Handle, to: Point, frame: Rect, now: &mut [f64]) {
        let centre = Point::new(frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
        let angle = |p: Point| (p.y - centre.y).atan2(p.x - centre.x);
        let far = (to.x - centre.x).hypot(to.y - centre.y);
        for (range, is_angle) in [(h.second, true), (h.first, false)].repeat(4) {
            let Some((i, lo, hi)) = self.limits(range, frame, now) else {
                continue;
            };
            let start = now[i];
            let mut cost = |x: f64| {
                now[i] = x;
                let p = h.place(&self.values(frame, now), frame);
                // The angle is that of the mouse, however far out it is.
                f64::from(if is_angle {
                    let turn = angle(p) - angle(to);
                    far * turn.sin().atan2(turn.cos()).abs()
                } else {
                    (p.x - to.x).hypot(p.y - to.y)
                })
            };
            let still = cost(start);
            let (reached, x) = lowest(lo, hi, cost);
            now[i] = if reached < still { x } else { start };
        }
    }

    fn limits(&self, r: Option<Range>, frame: Rect, now: &[f64]) -> Option<(usize, f64, f64)> {
        let r = r?;
        let i = r.adjust as usize;
        if i >= now.len() {
            return None;
        }
        let v = self.values(frame, now);
        let (lo, hi) = (v.get(r.min), v.get(r.max));
        (lo <= hi).then_some((i, lo, hi))
    }

    fn adjusted(&self, stated: &[Adjust]) -> Vec<f64> {
        let mut v = Values::of(0.0, 0.0);
        for (name, step) in &self.adjusts {
            let value = stated
                .iter()
                .find(|(n, _)| **n == **name)
                .map_or_else(|| v.step(step), |(_, x)| *x as f64);
            v.0.push(value);
        }
        v.0.split_off(BUILT_IN.len())
    }

    fn values(&self, frame: Rect, adjusts: &[f64]) -> Values {
        let (w, h) = (f64::from(frame.w) * EMU, f64::from(frame.h) * EMU);
        let mut v = Values::of(w, h);
        v.0.reserve_exact(adjusts.len() + self.guides.len());
        v.0.extend(adjusts);
        for g in &self.guides {
            let x = v.step(g);
            v.0.push(x);
        }
        v
    }
}

/// The lowest `cost` between `lo` and `hi` and where it is.
fn lowest(lo: f64, hi: f64, mut cost: impl FnMut(f64) -> f64) -> (f64, f64) {
    const STEPS: u32 = 48;
    let step = (hi - lo) / f64::from(STEPS);
    let mut best = (f64::INFINITY, lo);
    for i in 0..=STEPS {
        let x = lo + step * f64::from(i);
        let c = cost(x);
        if c < best.0 {
            best = (c, x);
        }
    }
    let (mut a, mut b) = ((best.1 - step).max(lo), (best.1 + step).min(hi));
    for _ in 0..40 {
        if b - a < 1.0 {
            break;
        }
        let (p, q) = (a + (b - a) / 3.0, b - (b - a) / 3.0);
        let (cp, cq) = (cost(p), cost(q));
        for c in [(cp, p), (cq, q)] {
            if c.0 < best.0 {
                best = c;
            }
        }
        if cp <= cq {
            b = q;
        } else {
            a = p;
        }
    }
    best
}

fn point(x: f64, y: f64, frame: Rect) -> Point {
    Point::new(frame.x + (x / EMU) as f32, frame.y + (y / EMU) as f32)
}

impl Handle {
    fn place(&self, v: &Values, frame: Rect) -> Point {
        point(v.get(self.at[0]), v.get(self.at[1]), frame)
    }
}

impl PathSteps {
    fn outline(&self, v: &Values, frame: Rect) -> Outline {
        let scale = |own: f64, shape: f32| {
            if own > 0.0 {
                f64::from(shape) / own
            } else {
                1.0 / EMU
            }
        };
        let (sx, sy) = (scale(self.w, frame.w), scale(self.h, frame.h));
        let to =
            |[x, y]: [f64; 2]| Point::new(frame.x + (x * sx) as f32, frame.y + (y * sy) as f32);
        let mut cmds = Vec::with_capacity(self.cmds.len() + 4);
        let mut at = [0.0; 2];
        let mut start = at;
        let mut open = false;
        for c in &self.cmds {
            if !open && !matches!(c, Cmd::Move(_) | Cmd::Close) {
                cmds.push(PathCmd::MoveTo(to(at)));
                start = at;
                open = true;
            }
            match c {
                Cmd::Close => {
                    if open {
                        cmds.push(PathCmd::Close);
                    }
                    open = false;
                    at = start;
                }
                Cmd::Move(p) => {
                    at = p.map(|r| v.get(r));
                    start = at;
                    open = true;
                    cmds.push(PathCmd::MoveTo(to(at)));
                }
                Cmd::Line(p) => {
                    at = p.map(|r| v.get(r));
                    cmds.push(PathCmd::LineTo(to(at)));
                }
                Cmd::Quad(p) => {
                    let [x1, y1, x, y] = p.map(|r| v.get(r));
                    at = [x, y];
                    cmds.push(PathCmd::QuadTo(to([x1, y1]), to(at)));
                }
                Cmd::Cubic(p) => {
                    let [x1, y1, x2, y2, x, y] = p.map(|r| v.get(r));
                    at = [x, y];
                    cmds.push(PathCmd::CubicTo(to([x1, y1]), to([x2, y2]), to(at)));
                }
                Cmd::Arc(p) => {
                    let [rx, ry, from, sweep] = p.map(|r| v.get(r));
                    arc(&mut at, [rx, ry], from, sweep, |a, b, end| {
                        cmds.push(PathCmd::CubicTo(to(a), to(b), to(end)));
                    });
                }
            }
        }
        Outline {
            cmds,
            fill: self.fill,
            stroke: self.stroke,
        }
    }
}

/// An arc of an ellipse from `at`. The angles are those seen from the centre,
/// not the ones on the circle that the ellipse is stretched from.
fn arc(
    at: &mut [f64; 2],
    [rx, ry]: [f64; 2],
    from: f64,
    sweep: f64,
    mut push: impl FnMut([f64; 2], [f64; 2], [f64; 2]),
) {
    let sweep = sweep.clamp(-TURN, TURN);
    let on_circle = |angle: f64| {
        let turns = (angle / TURN).round();
        let (s, c) = ((angle / TURN - turns) * std::f64::consts::TAU).sin_cos();
        (s * rx).atan2(c * ry) + turns * std::f64::consts::TAU
    };
    if rx <= 0.0 && ry <= 0.0 || sweep == 0.0 {
        return;
    }
    let (rx, ry) = (rx.max(0.0), ry.max(0.0));
    let start = if rx > 0.0 && ry > 0.0 {
        on_circle(from)
    } else {
        (from / DEGREE).to_radians()
    };
    let end = if rx > 0.0 && ry > 0.0 {
        on_circle(from + sweep)
    } else {
        ((from + sweep) / DEGREE).to_radians()
    };
    let parts = ((end - start).abs() / std::f64::consts::FRAC_PI_2 - 1e-6)
        .ceil()
        .max(1.0);
    let step = (end - start) / parts;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    let (mut s, mut c) = start.sin_cos();
    let centre = [at[0] - rx * c, at[1] - ry * s];
    let on = |x: f64, y: f64| [centre[0] + rx * x, centre[1] + ry * y];
    for i in 1..=parts as u32 {
        let (s2, c2) = (start + step * f64::from(i)).sin_cos();
        *at = on(c2, s2);
        push(on(c - k * s, s + k * c), on(c2 + k * s2, s2 - k * c2), *at);
        (s, c) = (s2, c2);
    }
}
