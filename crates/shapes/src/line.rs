//! What a line has besides its path: heads at its ends and dashes.

use crate::curve::{Curve, Part, flat, mix, parts};
use ed_render::{PathCmd, Point};

/// Heads are never smaller than those of a line of 2 points.
const LEAST_WIDTH: f32 = 8.0 / 3.0;
/// More dashes than this are drawn as an unbroken line.
const MOST_DASHES: f32 = 20_000.0;

/// What stands at an end of a line, `a:headEnd` or `a:tailEnd` in files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct LineEnd {
    pub kind: EndKind,
    pub width: EndSize,
    pub length: EndSize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum EndKind {
    #[default]
    None,
    Triangle,
    Stealth,
    Diamond,
    Oval,
    /// Two strokes, `arrow` in files.
    Open,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum EndSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl EndKind {
    pub const ALL: [EndKind; 6] = [
        EndKind::None,
        EndKind::Triangle,
        EndKind::Open,
        EndKind::Stealth,
        EndKind::Diamond,
        EndKind::Oval,
    ];

    pub fn from_name(name: &str) -> EndKind {
        let found = EndKind::ALL.into_iter().find(|k| k.name() == name);
        found.unwrap_or_default()
    }

    /// The name in files.
    pub fn name(self) -> &'static str {
        match self {
            EndKind::None => "none",
            EndKind::Triangle => "triangle",
            EndKind::Stealth => "stealth",
            EndKind::Diamond => "diamond",
            EndKind::Oval => "oval",
            EndKind::Open => "arrow",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            EndKind::None => "No Arrow",
            EndKind::Triangle => "Arrow",
            EndKind::Stealth => "Stealth Arrow",
            EndKind::Diamond => "Diamond",
            EndKind::Oval => "Dot",
            EndKind::Open => "Open Arrow",
        }
    }
}

impl EndSize {
    pub const ALL: [EndSize; 3] = [EndSize::Small, EndSize::Medium, EndSize::Large];

    pub fn from_name(name: &str) -> EndSize {
        match name {
            "sm" => EndSize::Small,
            "lg" => EndSize::Large,
            _ => EndSize::Medium,
        }
    }

    /// The name in files.
    pub fn name(self) -> &'static str {
        ["sm", "med", "lg"][self as usize]
    }

    fn of(self, sizes: [f32; 3]) -> f32 {
        sizes[self as usize]
    }
}

/// A line with its heads: `line` is to be stroked, each of `heads` to be
/// filled with the colour of the line.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Ended {
    pub line: Vec<PathCmd>,
    pub heads: Vec<Vec<PathCmd>>,
}

/// Puts heads on the parts of `path` that are open; the line is cut so that
/// it does not show in front of them. `width` is that of the line.
pub fn with_ends(path: &[PathCmd], width: f32, start: LineEnd, end: LineEnd) -> Ended {
    if start.kind == EndKind::None && end.kind == EndKind::None {
        return Ended {
            line: path.to_vec(),
            heads: Vec::new(),
        };
    }
    let mut out = Ended::default();
    for part in parts(path) {
        if part.is_closed || part.curves.is_empty() {
            out.line.extend(part.cmds());
            continue;
        }
        let mut curves = part.curves;
        if let Some(head) = put_on(&mut curves, width, end) {
            out.heads.push(head);
        }
        turn_round(&mut curves);
        if let Some(head) = put_on(&mut curves, width, start) {
            out.heads.push(head);
        }
        turn_round(&mut curves);
        out.line.extend(
            Part {
                curves,
                is_closed: false,
            }
            .cmds(),
        );
    }
    out
}

/// Cuts the end of a line and gives the head that goes there.
fn put_on(curves: &mut Vec<Curve>, width: f32, end: LineEnd) -> Option<Vec<PathCmd>> {
    let tip = curves.last()?.0[3];
    let unit = width.max(LEAST_WIDTH);
    let (w, l) = match end.kind {
        EndKind::None => return None,
        EndKind::Open => (
            unit * end.width.of([2.5, 3.5, 5.0]),
            unit * end.length.of([2.0, 3.0, 4.5]),
        ),
        _ => (
            unit * end.width.of([2.0, 3.0, 5.0]),
            unit * end.length.of([2.0, 3.0, 5.0]),
        ),
    };
    let half = w / 2.0;
    // The corner of the open head lies back from the tip by what its
    // strokes stand out there.
    let slant = l.hypot(half);
    let corner = width / 2.0 * slant / half;
    let notch = unit * end.length.of([1.0, 2.0, 3.0]);
    // How far back the head touches the line, and where the line stops.
    let (reach, stop) = match end.kind {
        EndKind::Triangle => (l, l * 0.9),
        EndKind::Stealth => (l, notch * 0.95),
        EndKind::Diamond => (l / 2.0, l / 2.0 * (1.0 - width / w).max(0.0)),
        EndKind::Oval => (
            l / 2.0,
            l / 2.0 * (1.0 - (width / w).powi(2)).max(0.0).sqrt() * 0.95,
        ),
        _ => (l + corner, corner),
    };
    let from = cut(&mut curves.clone(), tip, reach);
    let (dx, dy) = (tip.x - from.x, tip.y - from.y);
    let d = dx.hypot(dy);
    let (dx, dy) = if d > 1e-6 {
        (dx / d, dy / d)
    } else {
        (1.0, 0.0)
    };
    cut(curves, tip, stop);
    // `along` counts from the tip against the direction of the line.
    let at = |along: f32, across: f32| {
        Point::new(
            tip.x - dx * along - dy * across,
            tip.y - dy * along + dx * across,
        )
    };
    let polygon = |points: &[(f32, f32)]| {
        let mut points = points.iter().map(|(a, b)| at(*a, *b));
        let mut cmds: Vec<PathCmd> = points.next().map(PathCmd::MoveTo).into_iter().collect();
        cmds.extend(points.map(PathCmd::LineTo));
        cmds.push(PathCmd::Close);
        cmds
    };
    Some(match end.kind {
        EndKind::Triangle => polygon(&[(0.0, 0.0), (l, half), (l, -half)]),
        EndKind::Stealth => polygon(&[(0.0, 0.0), (l, half), (notch, 0.0), (l, -half)]),
        EndKind::Diamond => {
            let long = l / 2.0;
            polygon(&[(-long, 0.0), (0.0, half), (long, 0.0), (0.0, -half)])
        }
        EndKind::Oval => {
            let long = l / 2.0;
            let (a, b) = (long * KAPPA, half * KAPPA);
            vec![
                PathCmd::MoveTo(at(-long, 0.0)),
                PathCmd::CubicTo(at(-long, b), at(-a, half), at(0.0, half)),
                PathCmd::CubicTo(at(a, half), at(long, b), at(long, 0.0)),
                PathCmd::CubicTo(at(long, -b), at(a, -half), at(0.0, -half)),
                PathCmd::CubicTo(at(-a, -half), at(-long, -b), at(-long, 0.0)),
                PathCmd::Close,
            ]
        }
        _ => {
            // Along and across one stroke, from the corner outwards.
            let (ux, uy) = (l / slant, half / slant);
            let r = width / 2.0;
            let k = r * KAPPA;
            let stroke = |side: f32, along: f32, out: f32| {
                at(
                    corner + ux * along - uy * out,
                    side * (uy * along + ux * out),
                )
            };
            let end_at = |side: f32, first: f32| {
                [
                    PathCmd::CubicTo(
                        stroke(side, slant + k, first * r),
                        stroke(side, slant + r, first * k),
                        stroke(side, slant + r, 0.0),
                    ),
                    PathCmd::CubicTo(
                        stroke(side, slant + r, -first * k),
                        stroke(side, slant + k, -first * r),
                        stroke(side, slant, -first * r),
                    ),
                ]
            };
            let mut cmds = vec![PathCmd::MoveTo(tip), PathCmd::LineTo(stroke(1.0, slant, r))];
            cmds.extend(end_at(1.0, 1.0));
            cmds.push(PathCmd::LineTo(at(2.0 * corner, 0.0)));
            cmds.push(PathCmd::LineTo(stroke(-1.0, slant, -r)));
            cmds.extend(end_at(-1.0, -1.0));
            cmds.push(PathCmd::Close);
            cmds
        }
    })
}

/// Bezier handle length for a quarter circle.
const KAPPA: f32 = 0.552_284_8;

/// Takes away what is nearer to `tip` than `reach` at the end of the line, and
/// gives the point where it ends now. Some of the line always stays.
fn cut(curves: &mut Vec<Curve>, tip: Point, reach: f32) -> Point {
    let far = |p: Point| (p.x - tip.x).hypot(p.y - tip.y);
    while let Some(last) = curves.last().copied() {
        const STEPS: u32 = 24;
        let place = |i: u32| i as f32 / STEPS as f32;
        let found = (0..STEPS).rev().find(|i| far(last.at(place(*i))) >= reach);
        if let Some(i) = found {
            let (mut a, mut b) = (place(i), place(i + 1));
            for _ in 0..16 {
                let middle = (a + b) / 2.0;
                if far(last.at(middle)) >= reach {
                    a = middle;
                } else {
                    b = middle;
                }
            }
            let kept = last.split(a).0;
            *curves.last_mut().unwrap() = kept;
            return kept.0[3];
        }
        if curves.len() == 1 {
            let start = last.0[0];
            *curves.last_mut().unwrap() = Curve([start; 4], true);
            return start;
        }
        curves.pop();
    }
    tip
}

fn turn_round(curves: &mut [Curve]) {
    curves.reverse();
    for c in curves {
        c.0.reverse();
    }
}

/// The dashes that every Office program offers, `a:prstDash` in files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Dash {
    #[default]
    Solid,
    /// Square or, with round ends, round.
    SysDot,
    SysDash,
    Dash,
    DashDot,
    LongDash,
    LongDashDot,
    LongDashDotDot,
    Dot,
    SysDashDot,
    SysDashDotDot,
}

impl Dash {
    /// In the order of the gallery.
    pub const ALL: [Dash; 11] = [
        Dash::Solid,
        Dash::SysDot,
        Dash::SysDash,
        Dash::Dash,
        Dash::DashDot,
        Dash::LongDash,
        Dash::LongDashDot,
        Dash::LongDashDotDot,
        Dash::Dot,
        Dash::SysDashDot,
        Dash::SysDashDotDot,
    ];

    pub fn from_name(name: &str) -> Dash {
        let found = Dash::ALL.into_iter().find(|d| d.name() == name);
        found.unwrap_or_default()
    }

    /// The name in files.
    pub fn name(self) -> &'static str {
        match self {
            Dash::Solid => "solid",
            Dash::Dot => "dot",
            Dash::Dash => "dash",
            Dash::LongDash => "lgDash",
            Dash::DashDot => "dashDot",
            Dash::LongDashDot => "lgDashDot",
            Dash::LongDashDotDot => "lgDashDotDot",
            Dash::SysDash => "sysDash",
            Dash::SysDot => "sysDot",
            Dash::SysDashDot => "sysDashDot",
            Dash::SysDashDotDot => "sysDashDotDot",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Dash::Solid => "Solid",
            Dash::Dot => "Wide Dots",
            Dash::Dash => "Dashes",
            Dash::LongDash => "Long Dashes",
            Dash::DashDot => "Dash Dot",
            Dash::LongDashDot => "Long Dash Dot",
            Dash::LongDashDotDot => "Long Dash Dot Dot",
            Dash::SysDash => "Short Dashes",
            Dash::SysDot => "Dots",
            Dash::SysDashDot => "Short Dash Dot",
            Dash::SysDashDotDot => "Short Dash Dot Dot",
        }
    }

    /// Dashes and gaps in turn, in widths of the line.
    pub fn pattern(self) -> &'static [f32] {
        match self {
            Dash::Solid => &[],
            Dash::Dot => &[1.0, 3.0],
            Dash::Dash => &[4.0, 3.0],
            Dash::LongDash => &[8.0, 3.0],
            Dash::DashDot => &[4.0, 3.0, 1.0, 3.0],
            Dash::LongDashDot => &[8.0, 3.0, 1.0, 3.0],
            Dash::LongDashDotDot => &[8.0, 3.0, 1.0, 3.0, 1.0, 3.0],
            Dash::SysDash => &[3.0, 1.0],
            Dash::SysDot => &[1.0, 1.0],
            Dash::SysDashDot => &[3.0, 1.0, 1.0, 1.0],
            Dash::SysDashDotDot => &[3.0, 1.0, 1.0, 1.0, 1.0, 1.0],
        }
    }
}

/// The dashes of `path`, each to be stroked with `width`. `pattern` holds
/// dashes and gaps in turn in widths of the line, as [`Dash::pattern`] gives
/// them. With `round`, for lines whose ends are drawn round, the dashes are
/// shorter by what the ends add. Closed parts get a whole number of patterns,
/// so that nothing shows where they begin.
pub fn dashes(path: &[PathCmd], pattern: &[f32], width: f32, round: bool) -> Vec<PathCmd> {
    let lengths: Vec<f32> = pattern
        .chunks(2)
        .flat_map(|pair| {
            let on = pair[0].max(0.0);
            let off = pair.get(1).copied().unwrap_or(pair[0]).max(0.0);
            // A dash of no length would not be drawn.
            let kept = if round { (on - 1.0).max(0.01) } else { on };
            [kept * width, (off + on - kept) * width]
        })
        .collect();
    let period: f32 = lengths.iter().sum();
    if !period.is_finite() || period <= 0.0 {
        return path.to_vec();
    }
    let mut out = Vec::new();
    for part in parts(path) {
        let (points, whole) = flat(&part.curves, 0.05);
        let count = whole / period * lengths.len() as f32 / 2.0;
        if !whole.is_finite() || count > MOST_DASHES {
            out.extend(part.cmds());
            continue;
        }
        let (mut scale, mut left) = (1.0, lengths[0]);
        if part.is_closed {
            scale = whole / (period * (whole / period).round().max(1.0));
            // Starts in the middle of a dash.
            left = lengths[0] * scale / 2.0;
        }
        let mut index = 0;
        let mut first: Vec<Point> = Vec::new();
        let mut is_first = true;
        let mut dash = vec![points.first().copied().unwrap_or_default()];
        for pair in points.windows(2) {
            let length = (pair[1].x - pair[0].x).hypot(pair[1].y - pair[0].y);
            let mut done = 0.0;
            while length - done > left {
                done += left;
                let p = mix(pair[0], pair[1], done / length);
                if index % 2 == 0 {
                    dash.push(p);
                    if is_first && part.is_closed {
                        first = std::mem::take(&mut dash);
                    } else {
                        push(&mut out, &dash);
                    }
                    is_first = false;
                    dash.clear();
                } else {
                    dash = vec![p];
                }
                index = (index + 1) % lengths.len();
                left = (lengths[index] * scale).max(1e-4);
            }
            left -= length - done;
            if index % 2 == 0 {
                dash.push(pair[1]);
            }
        }
        // The last dash goes on into the first.
        if !first.is_empty() {
            dash.extend(first.into_iter().skip(usize::from(!dash.is_empty())));
        }
        push(&mut out, &dash);
    }
    out
}

fn push(out: &mut Vec<PathCmd>, dash: &[Point]) {
    let [first, rest @ ..] = dash else { return };
    if rest.is_empty() {
        return;
    }
    out.push(PathCmd::MoveTo(*first));
    out.extend(rest.iter().map(|p| PathCmd::LineTo(*p)));
}
