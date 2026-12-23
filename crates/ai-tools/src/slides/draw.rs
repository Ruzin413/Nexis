//! Drawing: free shapes, backgrounds and patterns, on a slide, a layout or
//! the master.

use ed_model::doc::{Color, Opaque, ThemeColor};
use ed_model::history::Document;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    Background, Fill, FillDetail, Form, Geometry, Gradient, GradientShape, GradientStop, Group,
    OPAQUE, Outline, Shadow, ShadowSetting, Shape, ShapeId, ShapeKind, Transform,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::pages::{Draft, Page, box_json, places_json, rgb_on, shapes_of, unit};
use super::path::{self, At, Step};
use super::shapes::{brightness, plain_color, theme_color};
use super::{LayoutArg, SlideTools};
use crate::rewrite::{fresh_ids, short};
use crate::tools::object;

/// Most pieces in one drawing.
const MAX_PIECES: usize = 60;
/// Most copies of one piece.
const MAX_COPIES: usize = 400;
/// Most steps of all the pieces of a drawing with their copies.
const MAX_ALL_STEPS: usize = 6_000;
/// Farthest from the slide's corner a copy may lie, in units.
const FAR: f64 = 4_000.0;
const MAX_COLORS: usize = 6;
const PATTERN: &str = "Background pattern";

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub(super) enum FillArg {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DrawArgs {
    slide: Option<u64>,
    layout: Option<LayoutArg>,
    name: String,
    #[serde(default)]
    front: bool,
    #[serde(default)]
    shapes: Vec<Piece>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Piece {
    path: Option<String>,
    circle: Option<Vec<f64>>,
    rect: Option<Vec<f64>>,
    round: Option<f64>,
    fill: Option<FillArg>,
    angle: Option<f64>,
    #[serde(default)]
    radial: bool,
    line: Option<String>,
    line_width: Option<f64>,
    #[serde(default)]
    dashed: bool,
    #[serde(default)]
    shadow: bool,
    repeat: Option<Repeat>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Repeat {
    count: usize,
    #[serde(default)]
    dx: f64,
    #[serde(default)]
    dy: f64,
    #[serde(default)]
    turn: f64,
    scale: Option<f64>,
    around: Option<Vec<f64>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BackgroundArgs {
    slide: Option<u64>,
    layout: Option<LayoutArg>,
    fill: Option<FillArg>,
    angle: Option<f64>,
    #[serde(default)]
    radial: bool,
    pattern: Option<PatternKind>,
    pattern_color: Option<String>,
    pattern_size: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum PatternKind {
    None,
    Dots,
    Diamonds,
    Lines,
    Diagonal,
    Grid,
    Waves,
    Zigzag,
}

/// A colour and how much of it is seen, from 0 to [`OPAQUE`].
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Ink {
    /// `None` for no colour at all.
    pub color: Option<Color>,
    pub alpha: u32,
}

/// `accent1`, `accent1-25` (darker by 25 %), `#D4AF37/40` (40 % of it seen).
pub(super) fn ink(text: &str) -> Result<Ink, String> {
    let text = text.trim();
    let percent = |t: &str, most: f64| {
        let number: Option<f64> = t.trim().trim_end_matches('%').trim().parse().ok();
        number
            .filter(|n| (0.0..=most).contains(n))
            .ok_or_else(|| format!("'{text}' is not a color. {COLOR_HELP}"))
    };
    let (name, seen) = match text.rsplit_once('/') {
        Some((name, seen)) => (name.trim(), percent(seen, 100.0)?),
        None => (text, 100.0),
    };
    let alpha = (seen * f64::from(OPAQUE) / 100.0).round() as u32;
    let error = match plain_color(name) {
        Ok(color) => return Ok(Ink { color, alpha }),
        Err(e) => e,
    };
    let Some(at) = name.rfind(['+', '-']).filter(|at| *at > 0) else {
        return Err(error);
    };
    let (base, by) = (&name[..at], percent(&name[at + 1..], 100.0)?);
    let lighter = name[at..].starts_with('+');
    let left = 1.0 - by / 100.0;
    let color = plain_color(base)?.map(|c| match c {
        Color::Theme { color, .. } => {
            let part = Some((left * 255.0).round() as u8);
            Color::Theme {
                color,
                tint: part.filter(|_| lighter),
                shade: part.filter(|_| !lighter),
            }
        }
        Color::Rgb(rgb) => Color::Rgb([16, 8, 0].into_iter().fold(0, |out, shift| {
            let v = f64::from((rgb >> shift) & 0xFF) * left;
            let v = if lighter { v + 255.0 * (1.0 - left) } else { v };
            out | (v.round() as u32) << shift
        })),
        other => other,
    });
    Ok(Ink { color, alpha })
}

pub(super) const COLOR_HELP: &str = "Use accent1 to accent6, dark, light, dark2, light2 or #RRGGBB, and behind it if you like +40 for 40 % lighter, -25 for darker, /30 to see only 30 % of it: accent1-25/60.";

/// A filling as the model holds it.
fn filling(
    arg: &FillArg,
    angle: Option<f64>,
    radial: bool,
) -> Result<(Fill, Option<FillDetail>), String> {
    let texts: Vec<&str> = match arg {
        FillArg::One(one) => vec![one],
        FillArg::Many(many) => many.iter().map(String::as_str).collect(),
    };
    if texts.is_empty() || texts.len() > MAX_COLORS {
        return Err(format!(
            "fill is one color, or 2 to {MAX_COLORS} for a gradient."
        ));
    }
    let inks: Vec<Ink> = texts.iter().map(|t| ink(t)).collect::<Result<_, _>>()?;
    if let [one] = inks.as_slice() {
        return Ok(match &one.color {
            None => (Fill::None, None),
            Some(c) => {
                let detail = || FillDetail::see_through(c.clone(), one.alpha);
                (Fill::Solid(c.clone()), (one.alpha < OPAQUE).then(detail))
            }
        });
    }
    let angle = angle.unwrap_or(90.0);
    if !angle.is_finite() {
        return Err("angle is in degrees: 0 from left to right, 90 from top to bottom.".into());
    }
    let last = (inks.len() - 1) as f64;
    let stops = inks.into_iter().enumerate().map(|(i, ink)| {
        let color = ink
            .color
            .ok_or("A gradient has no place for none. Let a color fade out with /0.")?;
        Ok(GradientStop {
            position: (i as f64 / last * 100_000.0).round() as u32,
            color,
            alpha: ink.alpha,
        })
    });
    let gradient = Gradient {
        stops: stops.collect::<Result<_, String>>()?,
        shape: match radial {
            true => GradientShape::Circle,
            false => GradientShape::Linear {
                angle: (angle.rem_euclid(360.0) * 60_000.0).round() as i32,
            },
        },
    };
    Ok((Fill::Other("".into()), Some(FillDetail::Gradient(gradient))))
}

/// What a piece draws before it is repeated.
fn steps_of(piece: &Piece) -> Result<Vec<Step>, String> {
    let given = [
        piece.path.is_some(),
        piece.circle.is_some(),
        piece.rect.is_some(),
    ];
    if given.iter().filter(|g| **g).count() != 1 {
        return Err("Give each shape one of path, circle and rect.".into());
    }
    let near = |all: &[f64]| all.iter().all(|v| v.is_finite() && v.abs() <= FAR);
    if let Some(path) = &piece.path {
        return path::read(path);
    }
    if let Some(c) = &piece.circle {
        let (x, y, rx, ry) = match c.as_slice() {
            [x, y, r] => (*x, *y, *r, *r),
            [x, y, rx, ry] => (*x, *y, *rx, *ry),
            _ => return Err("circle is [x, y, radius] of its middle, or [x, y, half width, half height] for an ellipse.".into()),
        };
        if !near(c) || rx <= 0.0 || ry <= 0.0 {
            return Err("The radius of a circle must be more than 0.".into());
        }
        return Ok(path::ellipse(x, y, rx, ry));
    }
    let r = piece.rect.as_deref().unwrap_or_default();
    let [x, y, w, h] = *r else {
        return Err("rect is [left, top, width, height].".into());
    };
    if !near(r) || w <= 0.0 || h <= 0.0 {
        return Err("The width and height of a rect must be more than 0.".into());
    }
    let round = piece.round.unwrap_or(0.0);
    if !(0.0..=FAR).contains(&round) {
        return Err("round is the radius of the corners, 0 or more.".into());
    }
    Ok(path::rectangle(x, y, w, h, round))
}

/// The piece and its copies.
fn copies(steps: Vec<Step>, repeat: Option<&Repeat>) -> Result<Vec<Vec<Step>>, String> {
    let Some(r) = repeat else {
        return Ok(vec![steps]);
    };
    if r.count == 0 || r.count > MAX_COPIES {
        return Err(format!("repeat makes 1 to {MAX_COPIES} copies."));
    }
    if r.count * steps.len() > MAX_ALL_STEPS {
        return Err(format!(
            "A drawing has at most {MAX_ALL_STEPS} steps with all copies. Repeat fewer, or draw it simpler."
        ));
    }
    let b = path::bounds(&steps);
    let middle: At = match r.around.as_deref() {
        None => [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0],
        Some([x, y]) => [*x, *y],
        Some(_) => return Err("around is the point [x, y] the copies turn about.".into()),
    };
    let scale = r.scale.unwrap_or(1.0);
    let numbers = [r.dx, r.dy, r.turn, scale, middle[0], middle[1]];
    if !numbers.iter().all(|v| v.is_finite()) || !(0.05..=20.0).contains(&scale) {
        return Err(
            "In repeat, scale is from 0.05 to 20, and the others are plain numbers.".into(),
        );
    }
    let made = (0..r.count).map(|i| {
        let k = i as f64;
        let copy = path::placed(
            &steps,
            middle,
            r.turn * k,
            scale.powf(k),
            [r.dx * k, r.dy * k],
        );
        match path::bounds(&copy).iter().all(|v| v.abs() <= FAR) {
            true => Ok(copy),
            false => Err(format!("Copy {} lies far off the slide.", i + 1)),
        }
    });
    made.collect()
}

fn none_line() -> Outline {
    Outline {
        fill: Some(Fill::None),
        ..Outline::default()
    }
}

/// A piece as a shape, and whether its line was asked to be see-through,
/// which lines cannot be.
fn piece_shape(piece: &Piece, unit: f64, steps_left: &mut usize) -> Result<(Shape, bool), String> {
    let steps = steps_of(piece)?;
    let closed = steps.contains(&Step::Close);
    let parts = copies(steps, piece.repeat.as_ref())?;
    let count: usize = parts.iter().map(Vec::len).sum();
    *steps_left = steps_left.checked_sub(count).ok_or_else(|| {
        format!("A drawing has at most {MAX_ALL_STEPS} steps with all copies. Draw it simpler, or in two drawings.")
    })?;
    let (fill, detail) = match &piece.fill {
        Some(f) => filling(f, piece.angle, piece.radial)?,
        // A closed form without anything set is meant to be seen.
        None if closed && piece.line.is_none() => (Fill::Solid(accent()), None),
        None => (Fill::None, None),
    };
    let width = piece.line_width.unwrap_or(1.5);
    if !(0.1..=100.0).contains(&width) {
        return Err("line_width is in points, from 0.1 to 100.".into());
    }
    let color = match &piece.line {
        Some(c) => ink(c)?,
        // An open line needs a colour to be seen.
        None => Ink {
            color: (!closed && fill == Fill::None).then(accent),
            alpha: OPAQUE,
        },
    };
    let pale_line = color.color.is_some() && color.alpha < OPAQUE;
    let outline = color.color.map_or_else(none_line, |c| Outline {
        width: Some((width * 12_700.0).round() as i64),
        fill: Some(Fill::Solid(c)),
        dash: piece.dashed.then(|| "dash".to_owned()),
        ..Outline::default()
    });

    let emu = |v: f64| (v * unit).round() as i64;
    // One circle or rectangle is the preset, which is easier to edit.
    let preset = match (&piece.repeat, &piece.circle, &piece.rect) {
        (None, Some(_), _) => Some((Geometry::Ellipse, Form::default())),
        (None, _, Some(r)) => {
            let small = r[2].min(r[3]);
            let round = piece.round.unwrap_or(0.0).min(small / 2.0);
            Some(match round > 0.0 {
                true => {
                    let part = (round / small * 100_000.0).round() as i64;
                    let adjusts = vec![("adj".into(), part)];
                    let form = Form {
                        adjusts,
                        ..Form::default()
                    };
                    (Geometry::RoundRect, form)
                }
                false => (Geometry::Rect, Form::default()),
            })
        }
        _ => None,
    };
    let mut shape = match preset {
        Some((geometry, form)) => {
            let [l, t, r, b] = path::bounds(&parts[0]);
            let place = Transform::new(emu(l), emu(t), emu(r - l), emu(b - t));
            let mut shape = Shape::geometry(ShapeId(0), place, geometry);
            shape.form = form;
            shape
        }
        None => {
            let (form, place) = path::form(&parts, unit, fill != Fill::None);
            let mut shape = Shape::geometry(ShapeId(0), place, Geometry::Custom);
            shape.form.custom = Some(form);
            shape
        }
    };
    (shape.fill, shape.fill_detail) = (Some(fill), detail);
    shape.outline = Some(outline);
    if piece.shadow {
        shape.shadow = Some(ShadowSetting::On(Shadow::default()));
    }
    Ok((shape, pale_line))
}

fn accent() -> Color {
    theme_color(ThemeColor::Accent1)
}

/// Shapes as one drawing: grouped when they are several.
fn drawing(mut shapes: Vec<Shape>, name: &str, first: u64) -> Option<Shape> {
    for (i, s) in shapes.iter_mut().enumerate() {
        s.id = ShapeId(first + 1 + i as u64);
        s.name = format!("{name} {}", i + 1);
    }
    let boxes = shapes.iter().filter_map(|s| s.transform);
    let around = boxes.reduce(|a, b| {
        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
        let right = (a.x + a.width).max(b.x + b.width);
        let bottom = (a.y + a.height).max(b.y + b.height);
        Transform::new(x, y, right - x, bottom - y)
    })?;
    if shapes.len() == 1 {
        let mut one = shapes.remove(0);
        (one.id, one.name) = (ShapeId(first), name.to_owned());
        return Some(one);
    }
    let kind = ShapeKind::Opaque(Opaque {
        kind: "group".into(),
        text: String::new(),
        raw: "".into(),
    });
    let mut group = Shape::new(ShapeId(first), name, kind);
    group.transform = Some(around);
    group.group = Some(Box::new(Group {
        x: around.x,
        y: around.y,
        width: around.width,
        height: around.height,
        shapes,
    }));
    Some(group)
}

/// What fills a slide `high` units high with a pattern. All of it is
/// filled, so that its colour can be seen through.
fn pattern(kind: PatternKind, size: f64, high: f64) -> Vec<Vec<Step>> {
    const WIDE: f64 = 1000.0;
    let thin = (size / 30.0).max(0.8);
    let count = |length: f64, step: f64| (length / step).ceil() as usize;
    let band = |points: Vec<At>, by: At| {
        // There along the points, and back a little beside them.
        let back = points.iter().rev().map(|p| [p[0] + by[0], p[1] + by[1]]);
        let all = points.iter().copied().chain(back.collect::<Vec<_>>());
        let mut out: Vec<Step> = all.map(Step::Line).collect();
        if let Some(Step::Line(first)) = out.first().copied() {
            out[0] = Step::Move(first);
        }
        out.push(Step::Close);
        out
    };
    let level = |y: f64| path::rectangle(0.0, y - thin / 2.0, WIDE, thin, 0.0);
    let upright = |x: f64| path::rectangle(x - thin / 2.0, 0.0, thin, high, 0.0);
    let rows = |step: f64| (0..count(high, step)).map(move |i| (i as f64 + 0.5) * step);
    let columns = |step: f64| (0..count(WIDE, step)).map(move |i| (i as f64 + 0.5) * step);
    match kind {
        PatternKind::None => Vec::new(),
        PatternKind::Dots | PatternKind::Diamonds => {
            let r = size / 10.0;
            let mut out = Vec::new();
            for (row, y) in rows(size).enumerate() {
                let shift = if row.is_multiple_of(2) {
                    0.0
                } else {
                    size / 2.0
                };
                let across = columns(size).map(|x| x + shift - size / 4.0);
                for x in across.filter(|x| x - r < WIDE && y - 1.6 * r < high) {
                    out.push(match kind {
                        PatternKind::Dots => path::ellipse(x, y, r, r),
                        _ => vec![
                            Step::Move([x, y - 1.6 * r]),
                            Step::Line([x + r, y]),
                            Step::Line([x, y + 1.6 * r]),
                            Step::Line([x - r, y]),
                            Step::Close,
                        ],
                    });
                }
            }
            out
        }
        PatternKind::Lines => rows(size).map(level).collect(),
        PatternKind::Grid => rows(size)
            .map(level)
            .chain(columns(size).map(upright))
            .collect(),
        PatternKind::Diagonal => {
            let cut = |x: f64, base: f64| {
                // The point of the line at `x`, kept on the slide.
                let x = x.clamp(0.0, WIDE).clamp(base, base + high);
                [x, high - (x - base)]
            };
            (0..count(WIDE + high, size))
                .map(|i| (i as f64 + 0.5) * size - high)
                .filter(|base| base + high > 0.0 && *base < WIDE)
                .map(|base| band(vec![cut(base, base), cut(base + high, base)], [thin, 0.0]))
                .collect()
        }
        PatternKind::Zigzag => rows(size * 0.75)
            .map(|y| {
                let up = |i: usize| {
                    if i.is_multiple_of(2) {
                        size / 5.0
                    } else {
                        -size / 5.0
                    }
                };
                let points = (0..=count(WIDE, size)).map(|i| [i as f64 * size, y + up(i)]);
                band(points.collect(), [0.0, thin * 1.3])
            })
            .collect(),
        PatternKind::Waves => rows(size * 0.75)
            .map(|y| wave(y, size, thin * 1.2, count(WIDE, size)))
            .collect(),
    }
}

/// A line of `count` bows up and down in turn, each `size` wide.
fn wave(y: f64, size: f64, thin: f64, count: usize) -> Vec<Step> {
    let x = |i: usize, part: f64| (i as f64 + part) * size;
    let bow = |i: usize| {
        if i.is_multiple_of(2) {
            size / 3.0
        } else {
            -size / 3.0
        }
    };
    let mut out = vec![Step::Move([0.0, y])];
    out.extend((0..count).map(|i| {
        let v = y + bow(i);
        Step::Curve([x(i, 0.35), v], [x(i, 0.65), v], [x(i, 1.0), y])
    }));
    let low = y + thin;
    out.push(Step::Line([x(count, 0.0), low]));
    out.extend((0..count).rev().map(|i| {
        let v = low + bow(i);
        Step::Curve([x(i, 0.65), v], [x(i, 0.35), v], [x(i, 0.0), low])
    }));
    out.push(Step::Close);
    out
}

impl SlideTools<'_> {
    pub(super) fn draw(&mut self, args: DrawArgs) -> Result<Value, String> {
        let page = self.page(args.slide, args.layout.as_ref())?;
        let name = short(args.name.trim(), 40);
        if name.is_empty() {
            return Err("Give the drawing a name, such as Mountains. Drawing with the same name again replaces it.".into());
        }
        let on = self.page_name(page);
        if args.shapes.is_empty() {
            let ops = self.decorate(page, &name, None, false, false);
            if ops.is_empty() {
                return Err(format!(
                    "There is no drawing named {name} on {on}, and shapes is empty. Give 1 to {MAX_PIECES} shapes."
                ));
            }
            return self.finish_page(page, format!("Remove {name} from {on}"), ops, None);
        }
        if args.shapes.len() > MAX_PIECES {
            return Err(format!("A drawing has 1 to {MAX_PIECES} shapes."));
        }
        let (unit, count) = (unit(&self.scratch), args.shapes.len());
        let mut left = MAX_ALL_STEPS;
        let (mut shapes, mut pale) = (Vec::with_capacity(count), false);
        for (i, piece) in args.shapes.iter().enumerate() {
            let (shape, pale_line) = piece_shape(piece, unit, &mut left)
                .map_err(|e| format!("Shape {}: {e} Nothing was drawn.", i + 1))?;
            pale |= pale_line;
            shapes.push(shape);
        }
        let first = fresh_ids(self.scratch.new_shape_id().0);
        let new = drawing(shapes, &name, first).ok_or("The drawing is empty.")?;
        let around = new.transform.map(|t| box_json(&self.scratch, &t));
        let ops = self.decorate(page, &name, Some(new), false, args.front);
        let note = pale
            .then_some("Lines are always seen in full: give a line a lighter color instead of /.");
        let label = format!("Draw {name} on {on}");
        let mut out = self.finish_page(page, label, ops, note)?;
        out["box"] = around.into();
        Ok(out)
    }

    /// Proposes a change of a page. For a layout the answer says where its
    /// places are, so that the model need not ask.
    pub(super) fn finish_page(
        &mut self,
        page: Page,
        label: String,
        ops: Vec<SlideOp>,
        note: Option<&str>,
    ) -> Result<Value, String> {
        let touched = match page {
            Page::Slide(id, _) => vec![id],
            _ => Vec::new(),
        };
        let mut out = self.propose(label, ops, touched, json!({}))?;
        if !matches!(page, Page::Slide(..)) {
            self.see(page);
            out["places"] = places_json(&self.scratch, page);
        }
        if let Some(note) = note {
            out["note"] = json!(note);
        }
        Ok(out)
    }

    pub(super) fn set_background(&mut self, args: BackgroundArgs) -> Result<Value, String> {
        let page = self.page(args.slide, args.layout.as_ref())?;
        if args.fill.is_none() && args.pattern.is_none() {
            return Err("Give fill, pattern or both.".into());
        }
        let on = self.page_name(page);
        let mut ops = Vec::new();
        let mut base = None;
        if let Some(fill) = &args.fill {
            let (fill, detail) = filling(fill, args.angle, args.radial)?;
            // Nothing is behind a background.
            let detail = detail.filter(|_| matches!(fill, Fill::Other(_)));
            base = first_color(&fill, detail.as_ref());
            let background = match (fill, page) {
                // The master has nothing to take a background from.
                (Fill::None, Page::Master(_)) => {
                    Background::Solid(theme_color(ThemeColor::Background1))
                }
                (Fill::None, _) => Background::Inherit,
                (Fill::Solid(c), _) => Background::Solid(c),
                (Fill::Other(raw), _) => Background::Other(raw),
            };
            ops.push(match (page, detail) {
                (Page::Slide(slide, _), Some(detail)) => SlideOp::fill_background(slide, detail),
                (Page::Slide(slide, _), None) => SlideOp::SetBackground { slide, background },
                (_, detail) => {
                    let mut draft =
                        Draft::of(&self.scratch, page).ok_or("There is no such layout.")?;
                    draft.set_background(background, detail);
                    draft.into_op(&self.scratch)
                }
            });
        }
        if let Some(kind) = args.pattern {
            let size = args.pattern_size.unwrap_or(40.0);
            if !(30.0..=300.0).contains(&size) {
                return Err("pattern_size is from 30 to 300 on a slide 1000 wide.".into());
            }
            let unit = unit(&self.scratch);
            let high = self.scratch.size.height as f64 / unit;
            let parts = pattern(kind, size, high);
            let ink = match &args.pattern_color {
                Some(c) => ink(c)?,
                None => {
                    let base = base.or_else(|| self.background_color(page));
                    let rgb = base.map_or(0xFF_FFFF, |c| rgb_on(&self.scratch, page, &c));
                    let (color, seen) = match brightness(rgb) < 0.5 {
                        true => (ThemeColor::Background1, 10_000),
                        false => (ThemeColor::Text1, 6_000),
                    };
                    Ink {
                        color: Some(theme_color(color)),
                        alpha: seen,
                    }
                }
            };
            let new = ink.color.filter(|_| !parts.is_empty()).map(|color| {
                let (form, place) = path::form(&parts, unit, true);
                let id = ShapeId(fresh_ids(self.scratch.new_shape_id().0));
                let mut s = Shape::geometry(id, place, Geometry::Custom);
                s.name = PATTERN.into();
                s.form.custom = Some(form);
                s.fill = Some(Fill::Solid(color.clone()));
                let detail = FillDetail::see_through(color, ink.alpha);
                s.fill_detail = (ink.alpha < OPAQUE).then_some(detail);
                s.outline = Some(none_line());
                s
            });
            // Worked out on the page as the background has left it.
            let before = match ops.first() {
                Some(op) => {
                    let undo = self.scratch.apply(op);
                    Some(undo.map_err(|e| format!("The background cannot be set: {e}."))?)
                }
                None => None,
            };
            let more = self.decorate(page, PATTERN, new, true, false);
            if let Some(undo) = before {
                self.scratch
                    .apply(&undo)
                    .map_err(|e| format!("The background cannot be set: {e}."))?;
            }
            ops.extend(more);
        }
        if ops.is_empty() {
            return Err(format!("There is no pattern on {on}."));
        }
        // What hides the background of the master.
        let own: Vec<&str> = match page {
            Page::Master(id) => {
                let layouts = self.scratch.layouts.values();
                let own = layouts.filter(|l| l.master == id && l.background != Background::Inherit);
                own.map(|l| l.name.as_str()).take(20).collect()
            }
            _ => Vec::new(),
        };
        let note = (!own.is_empty()).then(|| {
            format!(
                "These layouts keep a background of their own; fill none takes it away: {}.",
                own.join(", ")
            )
        });
        let label = format!("Set the background of {on}");
        self.finish_page(page, label, ops, note.as_deref())
    }

    /// The first colour of the background a page shows.
    fn background_color(&self, page: Page) -> Option<Color> {
        let pres = &self.scratch;
        let (background, detail) = match page {
            Page::Slide(id, _) => (pres.background(id), pres.background_detail(id)),
            Page::Layout(id) => {
                let l = pres.layouts.get(&id)?;
                match l.background {
                    Background::Inherit => return self.background_color(Page::Master(l.master)),
                    _ => (l.background.clone(), pres.layout_backgrounds.get(&id)),
                }
            }
            Page::Master(id) => {
                let m = pres.masters.get(&id)?;
                (m.background.clone(), m.background_detail.as_ref())
            }
        };
        match background {
            Background::Solid(c) => Some(c),
            _ => first_color(&Fill::Other("".into()), detail),
        }
    }

    /// Names of the decorations on a page.
    pub(super) fn drawings(&self, page: Page) -> Vec<String> {
        let shapes = shapes_of(&self.scratch, page).iter();
        let free = shapes.filter(|s| s.placeholder.is_none() && !s.hidden);
        free.take(20).map(|s| short(&s.name, 40)).collect()
    }
}

fn first_color(fill: &Fill, detail: Option<&FillDetail>) -> Option<Color> {
    match (fill, detail) {
        (Fill::Solid(c), _) => Some(c.clone()),
        (_, Some(FillDetail::Gradient(g))) => g.stops.first().map(|s| s.color.clone()),
        _ => None,
    }
}

/// Names, descriptions and schemas of the tools here.
pub(super) fn schemas() -> Vec<(&'static str, String, Value)> {
    let text = |d: &str| json!({"type": "string", "description": d});
    let numbers = |d: &str| json!({"type": "array", "items": {"type": "number"}, "description": d});
    let number = |d: &str| json!({"type": "number", "description": d});
    let slide = json!({"type": "integer", "description": "Id of a slide, for this slide only."});
    let layout = json!({"type": ["string", "integer"], "description": "Name of a layout, for the slides made from it, or \"master\" for all slides."});
    let fill = json!({
        "type": ["string", "array"],
        "items": {"type": "string"},
        "description": format!("One color, or several for a gradient. {COLOR_HELP}"),
    });
    let angle = number("Of a gradient: 0 left to right, 90 top to bottom (default).");
    vec![
        (
            "draw",
            "Draw real shapes behind the text. The slide is 1000 wide and 563 high (750 on 4:3); drawing beyond its edges is fine. Later shapes cover earlier ones. The shapes of one call are one drawing; the same name again replaces it, without shapes it goes.".into(),
            object(
                json!({
                    "slide": slide,
                    "layout": layout,
                    "name": text("What it shows, such as Mountains."),
                    "shapes": {"type": "array", "items": object(
                        json!({
                            "path": text("Like the d of an SVG path: M L H V C S Q T A Z."),
                            "circle": numbers("Instead of path: [x, y, radius], or [x, y, rx, ry]."),
                            "rect": numbers("Instead of path: [left, top, width, height]."),
                            "round": number("Radius of the corners of rect."),
                            "fill": fill,
                            "angle": angle,
                            "radial": {"type": "boolean", "description": "Gradient from the middle outwards."},
                            "line": text("Color of the outline. Default: none."),
                            "line_width": number("In points."),
                            "dashed": {"type": "boolean"},
                            "shadow": {"type": "boolean"},
                            "repeat": object(
                                json!({
                                    "count": {"type": "integer"},
                                    "dx": {"type": "number"},
                                    "dy": {"type": "number"},
                                    "turn": number("Degrees."),
                                    "scale": {"type": "number"},
                                    "around": numbers("[x, y] to turn about. Default: its middle."),
                                }),
                                &["count"],
                            ),
                        }),
                        &[],
                    )},
                    "front": {"type": "boolean", "description": "Before the text of a slide instead."},
                }),
                &["name", "shapes"],
            ),
        ),
        (
            "set_background",
            "Set the background: a color, a gradient, a quiet pattern over it, or both.".into(),
            object(
                json!({
                    "slide": slide,
                    "layout": layout,
                    "fill": {"type": ["string", "array"], "items": {"type": "string"}, "description": "As in draw; none takes that of the master."},
                    "angle": angle,
                    "radial": {"type": "boolean"},
                    "pattern": {"type": "string", "enum": ["none", "dots", "diamonds", "lines", "diagonal", "grid", "waves", "zigzag"]},
                    "pattern_color": text("Default: hardly seen."),
                    "pattern_size": number("Between its parts. Default 40."),
                }),
                &[],
            ),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme(color: ThemeColor, tint: Option<u8>, shade: Option<u8>) -> Option<Color> {
        Some(Color::Theme { color, tint, shade })
    }

    #[test]
    fn colors_with_light_and_glass() {
        let accent = ThemeColor::Accent1;
        for (text, color, alpha) in [
            ("accent1", theme(accent, None, None), 100_000),
            ("Accent-1", theme(accent, None, None), 100_000),
            // PowerPoint's "Lighter 40%" and "Darker 25%".
            ("accent1+40", theme(accent, Some(153), None), 100_000),
            ("accent1-25/60", theme(accent, None, Some(191)), 60_000),
            ("#D4AF37/40%", Some(Color::Rgb(0xD4AF37)), 40_000),
            ("#808080-50", Some(Color::Rgb(0x404040)), 100_000),
            ("#000000+100", Some(Color::Rgb(0xFFFFFF)), 100_000),
            ("dark/0", theme(ThemeColor::Text1, None, None), 0),
            ("none", None, 100_000),
        ] {
            assert_eq!(ink(text), Ok(Ink { color, alpha }), "{text}");
        }
        for wrong in [
            "",
            "chiya",
            "accent1/200",
            "accent1-x",
            "accent7+10",
            "+20",
            "/",
            "चिया",
        ] {
            assert!(ink(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_gradient_goes_through_its_colors() {
        let many = FillArg::Many(vec![
            "#000000".into(),
            "accent2/50".into(),
            "light/0".into(),
        ]);
        let (fill, detail) = filling(&many, None, false).unwrap();
        assert_eq!(fill, Fill::Other("".into()));
        let Some(FillDetail::Gradient(g)) = detail else {
            panic!("no gradient")
        };
        let stops: Vec<(u32, u32)> = g.stops.iter().map(|s| (s.position, s.alpha)).collect();
        assert_eq!(stops, [(0, 100_000), (50_000, 50_000), (100_000, 0)]);
        assert_eq!(g.shape, GradientShape::Linear { angle: 5_400_000 });
        let none = FillArg::Many(vec!["none".into(), "dark".into()]);
        assert!(filling(&none, None, false).unwrap_err().contains("/0"));
    }

    #[test]
    fn patterns_cover_the_slide_and_stay_small() {
        for kind in [
            PatternKind::Dots,
            PatternKind::Diamonds,
            PatternKind::Lines,
            PatternKind::Diagonal,
            PatternKind::Grid,
            PatternKind::Waves,
            PatternKind::Zigzag,
        ] {
            for size in [30.0, 40.0, 300.0] {
                let parts = pattern(kind, size, 562.5);
                let steps: usize = parts.iter().map(Vec::len).sum();
                assert!((3..=6_000).contains(&steps), "{kind:?} {size}: {steps}");
                let (_, t) = path::form(&parts, 1.0, true);
                assert!(t.width >= 600 && t.height >= 250, "{kind:?} {size}: {t:?}");
                assert!(t.width <= 1_300 && t.x >= -30, "{kind:?} {size}: {t:?}");
            }
        }
    }
}
