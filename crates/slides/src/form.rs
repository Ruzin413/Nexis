//! The form of a shape: its outline, its place for text, and the yellow
//! handles that change it.

use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    AutoShape, Form, Geometry, LineEnds, Shape, ShapeId, ShapeKind, SlideError, Transform,
};
use ed_render::{Affine, Color, Item, PathCmd, Point, Rect};
use ed_shapes::{Dash, EndKind, Fill, LineEnd, Outline};
use ed_text::Shaper;

use crate::SlideEditor;
use crate::fills::see_through;
use crate::form_icon::icon_form;
use crate::geom;
use crate::shapes::{shape_text, styled};
use crate::text::px;

/// Undo merge key for the drag of a handle.
const FORM: u64 = 0x_F0_12_34;

/// The shape `a` as steps to calculate; `None` for a plain box, and for a
/// preset nobody knows, which is drawn as one.
pub fn steps<'a>(geometry: &Geometry, form: &'a Form) -> Option<&'a ed_shapes::Geometry> {
    match geometry {
        Geometry::Rect => None,
        Geometry::Custom => form.custom.as_ref().map(|c| &*c.geometry),
        g => ed_shapes::preset(g.preset_name()),
    }
}

/// The parts of a shape in the order they are painted.
pub fn outlines(geometry: &Geometry, form: &Form, frame: Rect) -> Vec<Outline> {
    match steps(geometry, form) {
        Some(g) => g.outlines(frame, &form.adjusts),
        None => vec![Outline {
            cmds: geom::rect(frame),
            fill: Fill::Normal,
            stroke: true,
        }],
    }
}

/// Where the text of a shape goes, before its margins. A mirrored shape has
/// the place mirrored, not the letters.
pub(crate) fn text_area(a: &AutoShape, form: &Form, frame: Rect, flip: [bool; 2]) -> Rect {
    let Some(g) = steps(&a.geometry, form) else {
        return frame;
    };
    let mut r = g.text_area(frame, &form.adjusts);
    if flip[0] {
        r.x = 2.0 * frame.x + frame.w - r.x - r.w;
    }
    if flip[1] {
        r.y = 2.0 * frame.y + frame.h - r.y - r.h;
    }
    r
}

/// What a part of a shape with the colour `rgb` is filled with.
pub(crate) fn shade(rgb: u32, fill: Fill) -> u32 {
    let Some((to, k)) = over(fill) else {
        return rgb;
    };
    [16, 8, 0].into_iter().fold(0, |out, at| {
        let v = ((rgb >> at) & 255) as f32;
        out | ((v + (to - v) * k).round() as u32) << at
    })
}

/// The grey that lies over a part, and how much of it.
fn over(fill: Fill) -> Option<(f32, f32)> {
    match fill {
        Fill::None | Fill::Normal => None,
        Fill::Lighten => Some((255.0, 0.4)),
        Fill::LightenLess => Some((255.0, 0.2)),
        Fill::Darken => Some((0.0, 0.4)),
        Fill::DarkenLess => Some((0.0, 0.2)),
    }
}

/// The same for a part filled with a gradient or a picture: what is drawn
/// over it.
pub(crate) fn veil(part: &Outline) -> Option<Item> {
    let (to, k) = over(part.fill)?;
    let grey = if to > 0.0 { 0xFFFFFF } else { 0 };
    Some(Item::Path {
        cmds: part.cmds.clone(),
        color: see_through(grey, k),
        stroke: None,
    })
}

/// The line along `path` with its dashes and heads.
pub(crate) fn line(
    path: &[PathCmd],
    color: Color,
    width: f32,
    dash: Option<&str>,
    ends: LineEnds,
    out: &mut Vec<Item>,
) {
    let mut ended = ed_shapes::with_ends(path, width, ends.start, ends.end);
    if let Some(name) = dash {
        ended.line = dashes(&ended.line, name, width);
    }
    out.push(Item::Path {
        cmds: ended.line,
        color,
        stroke: Some(width),
    });
    out.extend(ended.heads.into_iter().map(|cmds| Item::Path {
        cmds,
        color,
        stroke: None,
    }));
}

/// `path` in pieces, as the dash with this name in files says.
pub(crate) fn dashes(path: &[PathCmd], name: &str, width: f32) -> Vec<PathCmd> {
    let pattern = Dash::from_name(name).pattern();
    ed_shapes::dashes(path, pattern, width.max(0.75), false)
}

/// Whether files call the preset a line: it has no area, and its ends are
/// what one drags.
pub fn is_line(preset: &str) -> bool {
    preset.starts_with("straightConnector")
        || preset.starts_with("bentConnector")
        || preset.starts_with("curvedConnector")
        || preset == "line"
}

/// A new shape with one of the presets, in the look of new shapes.
pub(crate) fn new_form(id: ShapeId, t: Transform, preset: &str, arrows: [bool; 2]) -> Shape {
    let label = ed_shapes::label(preset).unwrap_or("Shape");
    let mut s = Shape::geometry(id, t, Geometry::from_preset(preset));
    if is_line(preset) {
        if let ShapeKind::Auto(a) = &mut s.kind {
            a.connector = true;
        }
        let head = |on| LineEnd {
            kind: if on { EndKind::Triangle } else { EndKind::None },
            ..LineEnd::default()
        };
        s.outline = Some(ed_model::slides::Outline {
            width: Some(12_700),
            fill: Some(accent()),
            ends: LineEnds {
                start: head(arrows[0]),
                end: head(arrows[1]),
            },
            ..Default::default()
        });
        s.name = format!("Connector {}", id.0);
        return s;
    }
    let mut s = styled(s);
    if let ShapeKind::Auto(a) = &mut s.kind {
        a.text = Some(shape_text());
    }
    s.name = format!("{label} {}", id.0);
    s
}

/// An icon as a shape, in the largest square in the middle of `t`.
pub(crate) fn new_icon(id: ShapeId, mut t: Transform, name: &str) -> Option<Shape> {
    let form = icon_form(name)?;
    let size = t.width.min(t.height);
    t.x += (t.width - size) / 2;
    t.y += (t.height - size) / 2;
    (t.width, t.height) = (size, size);
    let mut s = Shape::geometry(id, t, Geometry::Custom);
    s.form = form;
    s.fill = Some(accent());
    s.outline = Some(ed_model::slides::Outline {
        fill: Some(ed_model::slides::Fill::None),
        ..Default::default()
    });
    let label = ed_shapes::icon(name)?.label();
    s.description = label.clone();
    s.name = format!("Graphic {}", id.0);
    Some(s)
}

fn accent() -> ed_model::slides::Fill {
    ed_model::slides::Fill::Solid(ed_model::doc::Color::Theme {
        color: ed_model::doc::ThemeColor::Accent1,
        tint: None,
        shade: None,
    })
}

fn frame_of(t: &Transform) -> (Rect, Affine) {
    let r = Rect::new(px(t.x), px(t.y), px(t.width), px(t.height));
    let c = Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0);
    let turn = t.rotation as f32 / 60_000.0;
    (r, Affine::rotation(c, turn, t.flip_h, t.flip_v))
}

impl<S: Shaper> SlideEditor<S> {
    fn formed(&self, id: ShapeId) -> Option<(&Shape, &ed_shapes::Geometry, Rect, Affine)> {
        let slide = self.deck.view.slide?;
        let s = self.deck.pres.shape(slide, id)?;
        let ShapeKind::Auto(a) = &s.kind else {
            return None;
        };
        let g = steps(&a.geometry, &s.form)?;
        let (frame, to_slide) = frame_of(&self.deck.pres.shape_transform(slide, id)?);
        Some((s, g, frame, to_slide))
    }

    /// The places on the slide of the handles that change the form of a
    /// shape.
    pub fn form_handles(&self, id: ShapeId) -> Vec<Point> {
        let Some((s, g, frame, to_slide)) = self.formed(id) else {
            return Vec::new();
        };
        let at = g.handles(frame, &s.form.adjusts);
        at.into_iter().map(|p| to_slide.apply(p)).collect()
    }

    /// Drags one of [`SlideEditor::form_handles`] to a place on the slide.
    /// Until [`SlideEditor::end_merge`] it is one step to undo.
    pub fn drag_form(&mut self, id: ShapeId, handle: usize, to: Point) -> Result<(), SlideError> {
        let Some((s, g, frame, to_slide)) = self.formed(id) else {
            return Err(SlideError::NotEditable(id));
        };
        let to = to_slide.invert().map_or(to, |a| a.apply(to));
        let form = Form {
            adjusts: g.drag(handle, to, frame, &s.form.adjusts),
            custom: s.form.custom.clone(),
        };
        if form == s.form {
            return Ok(());
        }
        let (Some(slide), ShapeKind::Auto(a)) = (self.deck.view.slide, &s.kind) else {
            return Err(SlideError::NotEditable(id));
        };
        let op = SlideOp::SetForm {
            slide,
            shape: id,
            geometry: a.geometry.clone(),
            form,
        };
        self.edit("Change shape", Some(FORM), vec![op], self.keep_selection())
    }

    /// Gives the selected shapes the form of another preset; text, colours
    /// and size stay.
    pub fn change_form(&mut self, preset: &str) -> Result<(), SlideError> {
        let Some(slide) = self.deck.view.slide else {
            return Ok(());
        };
        let geometry = Geometry::from_preset(preset);
        let ops: Vec<SlideOp> = self
            .form_targets()
            .into_iter()
            .map(|shape| SlideOp::SetForm {
                slide,
                shape,
                geometry: geometry.clone(),
                form: Form::default(),
            })
            .collect();
        if ops.is_empty() {
            return Ok(());
        }
        self.history.end_merge();
        self.edit("Change shape", None, ops, self.keep_selection())
    }

    /// The selected shapes that can get another form: those that are not
    /// lines.
    pub fn form_targets(&self) -> Vec<ShapeId> {
        let Some(slide) = self.deck.view.slide else {
            return Vec::new();
        };
        let mut ids = self.drawable_selected();
        ids.retain(|id| {
            let kind = self.deck.pres.shape(slide, *id).map(|s| &s.kind);
            matches!(kind, Some(ShapeKind::Auto(a)) if !a.connector && a.geometry != Geometry::Line)
        });
        ids
    }

    /// Puts heads on the selected lines, or takes them off. `None` leaves an
    /// end as it is.
    pub fn set_line_ends(
        &mut self,
        start: Option<EndKind>,
        end: Option<EndKind>,
    ) -> Result<(), SlideError> {
        let Some(slide) = self.deck.view.slide else {
            return Ok(());
        };
        let mut ops = Vec::new();
        for shape in self.drawable_selected() {
            let s = self.deck.pres.shape(slide, shape);
            let mut o = s.and_then(|s| s.outline.clone()).unwrap_or_default();
            if let Some(kind) = start {
                o.ends.start.kind = kind;
            }
            if let Some(kind) = end {
                o.ends.end.kind = kind;
            }
            let outline = Some(o);
            ops.push(SlideOp::SetOutline {
                slide,
                shape,
                outline,
            });
        }
        if ops.is_empty() {
            return Ok(());
        }
        self.history.end_merge();
        self.edit("Arrows", None, ops, self.keep_selection())
    }
}
