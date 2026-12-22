//! Turns painted paths into display list items.

use std::borrow::Cow;

use ed_render::{Color, Item, PathCmd, Point as At};

use crate::document::Rect;
use crate::matrix::{Matrix, Point, invert, scale_of};
use crate::path::{
    self, Cap, Clip, Contour, Pen, Seg, as_rect, bounds, contains, flatten, from_polygons,
    is_plain_stroke, to_non_zero,
};

/// How far outlines may be from the curves they replace, in pixels.
pub const TOLERANCE: f64 = 0.05;
/// Steps spent on cutting outlines for one page.
const MAX_WORK: usize = 200_000_000;
const MAX_DASHES: usize = 100_000;
/// Positions are cut off here so that they stay exact enough as `f32`.
const FAR: f64 = 1e6;

/// A limit was reached.
#[derive(Debug)]
pub struct Stop;

pub struct Stroke<'a> {
    pub pen: Pen,
    pub dash: &'a [f64],
    pub phase: f64,
    /// From the units of the pen to pixels.
    pub matrix: Matrix,
}

impl Stroke<'_> {
    /// A width of 0 means the thinnest line the screen can show.
    fn visible_pen(&self) -> Pen {
        let (mut pen, scale) = (self.pen, scale_of(self.matrix));
        if pen.width.is_nan() || pen.width * scale < 0.01 {
            pen.width = 1.0 / scale;
        }
        pen
    }
}

pub struct Canvas {
    pub items: Vec<Item>,
    pub points_left: usize,
    pub work: usize,
}

impl Canvas {
    pub fn new(points: usize) -> Self {
        Self {
            items: Vec::new(),
            points_left: points,
            work: MAX_WORK,
        }
    }

    pub fn spend(&mut self, points: usize) -> Result<(), Stop> {
        self.points_left = self.points_left.checked_sub(points).ok_or(Stop)?;
        if self.work == 0 { Err(Stop) } else { Ok(()) }
    }

    pub fn fill(
        &mut self,
        path: &[Seg],
        even_odd: bool,
        clip: &Clip,
        color: Color,
    ) -> Result<(), Stop> {
        self.work = self.work.saturating_sub(path.len());
        let mut area = bounds(path);
        if path.is_empty() || clip.is_outside(&area) {
            return Ok(());
        }
        if clip.shape.is_none() && as_rect(path).is_some() {
            // A rectangle without a width still shows as a line.
            for (low, high) in [(&mut area.x0, &mut area.x1), (&mut area.y0, &mut area.y1)] {
                if *high - *low < 1e-3 {
                    (*low, *high) = (*low - 0.5, *high + 0.5);
                }
            }
            if let Some(rect) = area.intersection(&clip.rect) {
                self.spend(1)?;
                self.items.push(Item::Rect {
                    rect: ed_rect(&rect),
                    color,
                });
            }
            return Ok(());
        }
        let outline = self.outline(path, even_odd, clip);
        self.push(&outline, None, color)
    }

    /// The part of a path inside the clip, for the non-zero rule.
    pub fn outline<'a>(&mut self, path: &'a [Seg], even_odd: bool, clip: &Clip) -> Cow<'a, [Seg]> {
        let path = if even_odd {
            to_non_zero(path, TOLERANCE, &mut self.work).into()
        } else {
            Cow::Borrowed(path)
        };
        let cut = clip.apply(&path, TOLERANCE, &mut self.work);
        cut.map_or(path, Cow::Owned)
    }

    /// Strokes a path given in pixels.
    pub fn stroke(
        &mut self,
        path: &[Seg],
        stroke: &Stroke,
        clip: &Clip,
        color: Color,
    ) -> Result<(), Stop> {
        self.work = self.work.saturating_sub(path.len());
        let m = stroke.matrix;
        let scale = scale_of(m);
        if scale.is_nan() || scale <= 0.0 {
            return Ok(());
        }
        let pen = stroke.visible_pen();
        let width = pen.width * scale;
        // The box around the stroke, by how far the pen reaches at most.
        let longest = m[0].hypot(m[1]).max(m[2].hypot(m[3])) * pen.width / 2.0;
        let reach = |factor: f64| {
            let area = bounds(path);
            Rect {
                x0: area.x0 - longest * factor,
                y0: area.y0 - longest * factor,
                x1: area.x1 + longest * factor,
                y1: area.y1 + longest * factor,
            }
        };
        if path.is_empty() || clip.is_outside(&reach(pen.miter_limit.clamp(1.5, 100.0))) {
            return Ok(());
        }
        let even = (m[0] * m[0] + m[1] * m[1] - m[2] * m[2] - m[3] * m[3]).abs()
            + (m[0] * m[2] + m[1] * m[3]).abs()
            < 1e-3 * scale * scale;
        if stroke.dash.is_empty()
            && even
            && clip.shape.is_none()
            && contains(&clip.rect, &reach(4.0))
        {
            if let ([Seg::Move(a), Seg::Line(b)], Cap::Butt) = (path, pen.cap)
                && a != b
            {
                self.spend(1)?;
                self.items.push(Item::Line {
                    from: at(*a),
                    to: at(*b),
                    width: width as f32,
                    color,
                });
                return Ok(());
            }
            if is_plain_stroke(path, &pen) {
                return self.push(path, Some(width as f32), color);
            }
        }
        let outline = self.stroke_outline(path, stroke, clip);
        self.push(&outline, None, color)
    }

    /// What a stroke covers inside the clip.
    pub fn stroke_outline(&mut self, path: &[Seg], stroke: &Stroke, clip: &Clip) -> Vec<Seg> {
        let m = stroke.matrix;
        let Some(inverse) = invert(m) else {
            return Vec::new();
        };
        let own: Vec<Seg> = path.iter().map(|seg| seg.map(inverse)).collect();
        let tolerance = TOLERANCE / scale_of(m);
        let mut contours: Vec<Contour> = flatten(&own, tolerance);
        if !stroke.dash.is_empty()
            && let Some(dashes) = path::dash(&contours, stroke.dash, stroke.phase, MAX_DASHES)
        {
            contours = dashes;
        }
        let outline = from_polygons(&path::stroke(&contours, &stroke.visible_pen(), tolerance));
        self.work = self.work.saturating_sub(outline.len());
        let outline: Vec<Seg> = outline.iter().map(|seg| seg.map(m)).collect();
        let cut = clip.apply(&outline, TOLERANCE, &mut self.work);
        cut.unwrap_or(outline)
    }

    fn push(&mut self, path: &[Seg], stroke: Option<f32>, color: Color) -> Result<(), Stop> {
        if path.is_empty() {
            return Ok(());
        }
        self.spend(path.len())?;
        let mut cmds = Vec::with_capacity(path.len() + 1);
        append(&mut cmds, path.iter().copied(), stroke.is_none());
        self.items.push(Item::Path {
            cmds,
            color,
            stroke,
        });
        Ok(())
    }
}

/// Adds a path to the commands of an item; subpaths to be filled are closed.
pub fn append(cmds: &mut Vec<PathCmd>, path: impl Iterator<Item = Seg>, fill: bool) {
    let mut open = false;
    for seg in path {
        if open && fill && matches!(seg, Seg::Move(_)) {
            cmds.push(PathCmd::Close);
        }
        open = !matches!(seg, Seg::Close);
        cmds.push(match seg {
            Seg::Move(p) => PathCmd::MoveTo(at(p)),
            Seg::Line(p) => PathCmd::LineTo(at(p)),
            Seg::Quad(a, p) => PathCmd::QuadTo(at(a), at(p)),
            Seg::Cubic(a, b, p) => PathCmd::CubicTo(at(a), at(b), at(p)),
            Seg::Close => PathCmd::Close,
        });
    }
    if open && fill {
        cmds.push(PathCmd::Close);
    }
}

fn at(p: Point) -> At {
    let near = |v: f64| {
        if v.is_nan() {
            0.0
        } else {
            v.clamp(-FAR, FAR) as f32
        }
    };
    At::new(near(p[0]), near(p[1]))
}

pub fn ed_rect(r: &Rect) -> ed_render::Rect {
    let (from, to) = (at([r.x0, r.y0]), at([r.x1, r.y1]));
    ed_render::Rect::new(from.x, from.y, to.x - from.x, to.y - from.y)
}
