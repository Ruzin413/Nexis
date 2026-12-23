//! What pictures and shapes look like: outline, fill, line and shadow.

use ed_model::doc::{CUSTOM_FORM, Doc, Image, Shape, ShapeFill, ShapeLine};
use ed_model::slides::{Gradient, GradientShape, Shadow};
use ed_render::{Affine, Blend, Color, Item, Layer, PathCmd, Point, Rect, Scale, rect_path};
use ed_shapes::{Fill, Geometry, Outline, Way, see_through};

use super::objects_paint::rgb;
use super::runs::emu;

/// A pattern that is not drawn yet.
const OTHER_FILL: u32 = 0xDD_E3EA;

fn geometry(s: &Shape) -> Option<&Geometry> {
    match &s.custom {
        Some(c) if s.form == CUSTOM_FORM => Some(&c.geometry),
        _ => ed_shapes::preset(&s.form).filter(|_| s.form != "rect"),
    }
}

/// The parts of a shape in the order they are painted.
pub(crate) fn shape_outlines(s: &Shape, frame: Rect) -> Vec<Outline> {
    outlines(geometry(s), &s.adjusts, frame)
}

/// The same for a picture that is cut to a form.
fn picture_outlines(form: Option<&str>, frame: Rect) -> Vec<Outline> {
    outlines(form.and_then(ed_shapes::preset), &[], frame)
}

fn outlines(steps: Option<&Geometry>, adjusts: &[(String, i64)], frame: Rect) -> Vec<Outline> {
    match steps {
        Some(g) => g.outlines(frame, adjusts),
        None => vec![Outline {
            cmds: rect_path(frame),
            fill: Fill::Normal,
            stroke: true,
        }],
    }
}

/// Where text goes in a shape, before its margins and before it is turned
/// as [`super::objects_paint::text_turn`] says. In a mirrored shape the place
/// is mirrored, not the letters. Word does so too before it turns text upside
/// down, which puts it into the tip of such a triangle.
pub(crate) fn text_area(s: &Shape, frame: Rect, flip: [bool; 2]) -> Rect {
    let Some(g) = geometry(s) else {
        return frame;
    };
    let mut r = g.text_area(frame, &s.adjusts);
    if flip[0] {
        r.x = 2.0 * frame.x + frame.w - r.x - r.w;
    }
    if flip[1] {
        r.y = 2.0 * frame.y + frame.h - r.y - r.h;
    }
    r
}

/// Fills one part of a shape.
fn fill(doc: &Doc, s: &Shape, part: &Outline, frame: Rect, out: &mut Vec<Item>) {
    let color = match &s.fill {
        _ if part.fill == Fill::None => return,
        ShapeFill::None => return,
        ShapeFill::Gradient(g) => {
            gradient(doc, g, &part.cmds, frame, out);
            out.extend(part.veil());
            return;
        }
        ShapeFill::Solid(c) => {
            let alpha = 1.0 - s.clear as f32 / 100_000.0;
            see_through(part.fill.shade(doc.color_rgb(c)), alpha)
        }
        ShapeFill::Other => rgb(part.fill.shade(OTHER_FILL)),
    };
    out.push(Item::Path {
        cmds: part.cmds.clone(),
        color,
        stroke: None,
    });
}

pub(super) fn gradient(
    doc: &Doc,
    g: &Gradient,
    path: &[PathCmd],
    frame: Rect,
    out: &mut Vec<Item>,
) {
    let share = |v: u32| v as f32 / 100_000.0;
    let stops: Vec<(f32, Color)> = g
        .stops
        .iter()
        .map(|s| {
            let color = see_through(doc.color_rgb(&s.color), share(s.alpha));
            (share(s.position), color)
        })
        .collect();
    let way = match g.shape {
        GradientShape::Linear { angle } => Way::Linear(angle as f32 / 60_000.0),
        GradientShape::Circle => Way::Circle,
        GradientShape::Rectangle => Way::Rectangle,
        GradientShape::Outline => Way::Outline,
    };
    ed_shapes::gradient(&stops, way, path, frame, out);
}

pub(super) fn stroke(doc: &Doc, l: &ShapeLine, path: &[PathCmd], out: &mut Vec<Item>) {
    // As wide as a file says 0 is drawn: the thinnest there is.
    let width = emu(doc.theme.line_width(l)).clamp(0.5, 500.0);
    let color = rgb(doc.color_rgb(&l.color));
    ed_shapes::stroke(path, color, width, l.dash, [l.ends.start, l.ends.end], out);
}

/// Where a shadow falls, seen from the object before it is turned.
pub(super) fn shadow_offset(s: &Shadow, (degrees, flip): (f32, [bool; 2])) -> Scale {
    let (sin, cos) = (s.direction as f32 / 60_000.0).to_radians().sin_cos();
    let d = emu(s.distance);
    let at = Point::new(d * cos, d * sin);
    let turn = Affine::rotation(Point::default(), degrees, flip[0], flip[1]);
    let at = turn.invert().map_or(at, |t| t.apply(at));
    Scale {
        s: 1.0,
        dx: at.x,
        dy: at.y,
    }
}

/// The form of a shape with everything but its text.
pub(crate) fn draw_shape(
    doc: &Doc,
    s: &Shape,
    frame: Rect,
    turn: (f32, [bool; 2]),
    out: &mut Vec<Item>,
) {
    let parts = shape_outlines(s, frame);
    let mut lines = Vec::new();
    if let Some(l) = &s.line {
        let parts = parts.iter().filter(|p| p.stroke);
        parts.for_each(|p| stroke(doc, l, &p.cmds, &mut lines));
    }
    if let Some(shadow) = doc.theme.shape_shadow(s) {
        let (color, alpha) = (doc.color_rgb(&shadow.color), shadow.alpha as f32 / 1e5);
        let filled = parts.iter().find(|p| p.fill != Fill::None);
        let cast = match filled.filter(|_| s.fill != ShapeFill::None) {
            Some(p) => {
                let boxed = s.form == "rect";
                ed_shapes::shadow(color, alpha, emu(shadow.blur), &p.cmds, frame, boxed)
            }
            // Only the lines cast one.
            None => {
                let mut cast = lines.clone();
                for i in &mut cast {
                    if let Item::Path { color: c, .. } = i {
                        *c = see_through(color, alpha);
                    }
                }
                cast
            }
        };
        out.extend(shadow_offset(shadow, turn).items(&cast));
    }
    parts.iter().for_each(|p| fill(doc, s, p, frame, out));
    out.append(&mut lines);
}

/// A picture, drawn by `items`, with its border and shadow, cut to its form.
pub(crate) fn dress(
    doc: &Doc,
    i: &Image,
    frame: Rect,
    turn: (f32, [bool; 2]),
    mut items: Vec<Item>,
) -> Vec<Item> {
    if i.form.is_none() && i.line.is_none() && i.shadow.is_none() {
        return items;
    }
    let parts = picture_outlines(i.form.as_deref(), frame);
    let whole = parts.iter().find(|p| p.fill != Fill::None);
    let whole = whole.map_or_else(|| rect_path(frame), |p| p.cmds.clone());
    let mut out = Vec::new();
    if let Some(s) = &i.shadow {
        let (color, alpha) = (doc.color_rgb(&s.color), s.alpha as f32 / 1e5);
        let boxed = i.form.is_none();
        let cast = ed_shapes::shadow(color, alpha, emu(s.blur), &whole, frame, boxed);
        out.extend(shadow_offset(s, turn).items(&cast));
    }
    if i.form.is_some() {
        items = vec![Item::Layer(Layer {
            clip: Some(whole),
            alpha: 1.0,
            blend: Blend::default(),
            items,
        })];
    }
    out.append(&mut items);
    if let Some(l) = &i.line {
        let parts = parts.iter().filter(|p| p.stroke);
        parts.for_each(|p| stroke(doc, l, &p.cmds, &mut out));
    }
    out
}
