//! Everything about the look and the place of the selected shapes in
//! numbers, for the Format pane.

use std::hash::{DefaultHasher, Hash, Hasher};

use ed_model::doc::{Color, Emu};
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    Autofit, BodyProps, Fill, FillDetail, Gradient, GradientShape, GradientStop, LineEnds, OPAQUE,
    Outline, Paint, Shadow, ShadowSetting, Shape, ShapeId, ShapeKind, SlideError, SlideId,
    Transform,
};
use ed_text::Shaper;

use crate::editor::SlideEditor;
use crate::table::{resized, table_ops};

const FULL_TURN: i32 = 21_600_000;

/// What is inside a shape, as it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inside {
    None,
    /// The color and its opacity up to [`OPAQUE`].
    Plain(Color, u32),
    /// The first and the last color, and the direction of a straight one in
    /// 60,000ths of a degree.
    Gradient(Color, Color, Option<i32>),
    Picture {
        tile: bool,
        alpha: u32,
    },
    Other,
}

/// The look of the first selected shape.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapeNumbers {
    pub shape: ShapeId,
    pub frame: Option<Transform>,
    /// It can have a fill, a line and a shadow of its own.
    pub drawn: bool,
    pub inside: Inside,
    pub line: Option<Color>,
    pub line_width: Emu,
    pub dash: String,
    pub ends: LineEnds,
    pub open: bool,
    pub shadow: Option<Shadow>,
    pub body: Option<BodyProps>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ShapeChange {
    Inside(Inside),
    /// The opacity of the picture or color inside.
    Opacity(u32),
    Line(Option<Color>),
    LineWidth(Emu),
    Dash(String),
    Ends(LineEnds),
    Shadow(Option<Shadow>),
    X(Emu),
    Y(Emu),
    Size(Emu, Emu),
    /// 60,000ths of a degree.
    Rotation(i32),
    Insets {
        left: Emu,
        top: Emu,
        right: Emu,
        bottom: Emu,
    },
    Wrap(bool),
    Autofit(Autofit),
}

impl ShapeChange {
    fn label(&self) -> &'static str {
        use ShapeChange as C;
        match self {
            C::Inside(_) | C::Opacity(_) => "Fill",
            C::Line(_) => "Outline",
            C::LineWidth(_) => "Outline width",
            C::Dash(_) => "Dashes",
            C::Ends(_) => "Arrows",
            C::Shadow(_) => "Shadow",
            C::X(_) | C::Y(_) => "Move",
            C::Size(..) => "Size",
            C::Rotation(_) => "Rotate",
            C::Insets { .. } | C::Wrap(_) | C::Autofit(_) => "Text Box",
        }
    }
}

fn gradient(from: Color, to: Color, angle: Option<i32>) -> FillDetail {
    let shape = match angle {
        Some(angle) => GradientShape::Linear {
            angle: angle.rem_euclid(FULL_TURN),
        },
        None => GradientShape::Circle,
    };
    FillDetail::gradient(from, to, shape)
}

fn fill_ops(slide: SlideId, shape: ShapeId, to: Inside) -> Option<SlideOp> {
    let set = |fill: Fill, detail| SlideOp::SetFillDetail {
        slide,
        shape,
        fill: Some(fill),
        detail,
    };
    let marked = || Fill::Other("".into());
    Some(match to {
        Inside::None => set(Fill::None, None),
        Inside::Plain(c, OPAQUE..) => set(Fill::Solid(c), None),
        Inside::Plain(c, alpha) => {
            let detail = FillDetail::see_through(c.clone(), alpha);
            set(Fill::Solid(c), Some(detail))
        }
        Inside::Gradient(from, to, angle) => set(marked(), Some(gradient(from, to, angle))),
        Inside::Picture { .. } | Inside::Other => return None,
    })
}

impl<S: Shaper> SlideEditor<S> {
    /// The numbers of the first selected shape.
    pub fn shape_numbers(&self) -> Option<ShapeNumbers> {
        let slide = self.current_slide()?;
        let id = *self.deck.view.shapes.first()?;
        let pres = &self.deck.pres;
        let s = pres.slide(slide)?.find_shape(id)?;
        let detail = pres
            .shape_fill_detail(slide, id)
            .cloned()
            .or_else(|| pres.style_detail(slide, s));
        // The color as it is set, if it is that one that shows.
        let named = |c: Option<&Fill>, shown: u32| match c {
            Some(Fill::Solid(c)) if pres.rgb(slide, c) == shown => c.clone(),
            _ => Color::Rgb(shown),
        };
        let inside = match (&detail, pres.shape_fill(slide, id)) {
            (Some(FillDetail::Picture(p)), _) => Inside::Picture {
                tile: p.tile,
                alpha: p.alpha,
            },
            (Some(d @ FillDetail::Gradient(g)), _) => match (d.one_color(), &g.stops[..]) {
                (Some((c, alpha)), _) => Inside::Plain(c.clone(), alpha),
                (None, [a, .., b]) => {
                    let angle = match g.shape {
                        GradientShape::Linear { angle } => Some(angle),
                        _ => None,
                    };
                    Inside::Gradient(a.color.clone(), b.color.clone(), angle)
                }
                _ => Inside::Other,
            },
            (None, Paint::None) => Inside::None,
            (None, Paint::Solid(c)) => Inside::Plain(named(s.fill.as_ref(), c), OPAQUE),
            (None, Paint::Other) => Inside::Other,
        };
        let (line, line_width) = pres.shape_outline(slide, id);
        let own = s.outline.as_ref();
        let kind = match &s.kind {
            ShapeKind::Auto(a) => Some(a),
            _ => None,
        };
        let open = kind.is_some_and(|a| crate::form::is_line(a.geometry.preset_name()));
        let shadow = pres.shape_shadow(slide, id);
        Some(ShapeNumbers {
            shape: id,
            frame: pres.placed_transform(slide, id),
            drawn: !matches!(s.kind, ShapeKind::Table(_) | ShapeKind::Opaque(_))
                || s.group.is_some(),
            inside,
            line: match line {
                Paint::Solid(c) => Some(named(own.and_then(|o| o.fill.as_ref()), c)),
                _ => None,
            },
            line_width,
            dash: own
                .and_then(|o| o.dash.clone())
                .unwrap_or_else(|| "solid".into()),
            ends: own.map(|o| o.ends).unwrap_or_default(),
            open,
            shadow: shadow.or_else(|| pres.style_shadow(slide, s)).cloned(),
            body: kind
                .is_some_and(|a| a.text.is_some())
                .then(|| pres.body_props(slide, id)),
        })
    }

    /// The selected shapes and those in groups that can have another look.
    fn changed_shapes(&self) -> Vec<&Shape> {
        let mut out = Vec::new();
        let slide = self.current_slide().and_then(|s| self.deck.pres.slide(s));
        for id in &self.deck.view.shapes {
            if let Some(s) = slide.and_then(|s| s.find_shape(*id)) {
                s.visit(&mut |x| {
                    if matches!(x.kind, ShapeKind::Auto(_) | ShapeKind::Picture(_)) {
                        out.push(x);
                    }
                });
            }
        }
        out
    }

    /// Changes the selected shapes. What is typed into one field is one step
    /// to undo: `field` is its name.
    pub fn change_shape(&mut self, field: &str, change: &ShapeChange) -> Result<(), SlideError> {
        use ShapeChange as C;
        let Some(slide) = self.current_slide() else {
            return Ok(());
        };
        let pres = &self.deck.pres;
        let mut ops = Vec::new();
        let place = matches!(change, C::X(_) | C::Y(_) | C::Size(..) | C::Rotation(_));
        if place {
            let mut places = Vec::new();
            for id in &self.deck.view.shapes {
                let Some(mut t) = pres.placed_transform(slide, *id) else {
                    continue;
                };
                let was = t;
                match change {
                    C::X(x) => t.x = *x,
                    C::Y(y) => t.y = *y,
                    C::Size(w, h) => (t.width, t.height) = ((*w).max(0), (*h).max(0)),
                    C::Rotation(r) => t.rotation = r.rem_euclid(FULL_TURN),
                    _ => {}
                }
                match pres.shape(slide, *id).and_then(Shape::table) {
                    Some(table) if (was.width, was.height) != (t.width, t.height) => {
                        let table = resized(table, t.width, t.height);
                        ops.extend(table_ops(slide, *id, t, table));
                    }
                    _ => places.push((*id, t)),
                }
            }
            ops.extend(pres.place_shapes(slide, &places)?);
        }
        for s in self.changed_shapes().into_iter().filter(|_| !place) {
            let shape = s.id;
            let mut outline = |f: &dyn Fn(&mut Outline)| {
                let mut o = s.outline.clone().unwrap_or_default();
                f(&mut o);
                ops.push(SlideOp::SetOutline {
                    slide,
                    shape,
                    outline: Some(o),
                });
            };
            match change {
                C::Inside(to) => ops.extend(fill_ops(slide, shape, to.clone())),
                C::Opacity(alpha) => {
                    let alpha = (*alpha).min(OPAQUE);
                    let now = pres.shape_fill_detail(slide, shape);
                    match (now, pres.shape_fill(slide, shape)) {
                        (Some(FillDetail::Picture(p)), _) => {
                            let mut p = p.clone();
                            p.alpha = alpha;
                            ops.push(SlideOp::fill_shape(slide, shape, FillDetail::Picture(p)));
                        }
                        (_, Paint::Solid(c)) => {
                            let c = match &s.fill {
                                Some(Fill::Solid(own)) => own.clone(),
                                _ => Color::Rgb(c),
                            };
                            ops.extend(fill_ops(slide, shape, Inside::Plain(c, alpha)));
                        }
                        (Some(FillDetail::Gradient(g)), _) => {
                            let stops = g.stops.iter().map(|s| GradientStop { alpha, ..s.clone() });
                            let g = Gradient {
                                stops: stops.collect(),
                                shape: g.shape,
                            };
                            ops.push(SlideOp::fill_shape(slide, shape, FillDetail::Gradient(g)));
                        }
                        _ => {}
                    }
                }
                C::Line(c) => outline(&|o| {
                    o.fill = Some(c.clone().map_or(Fill::None, Fill::Solid));
                    if c.is_some() && o.width.is_none() && s.style.is_none() {
                        o.width = Some(12_700);
                    }
                }),
                C::LineWidth(w) => outline(&|o| o.width = Some((*w).clamp(0, 20_116_800))),
                C::Ends(e) => outline(&|o| o.ends = *e),
                C::Dash(d) => outline(&|o| o.dash = Some(d.clone())),
                C::Shadow(to) => ops.push(SlideOp::SetShadow {
                    slide,
                    shape,
                    shadow: Some(to.clone().map_or(ShadowSetting::Off, ShadowSetting::On)),
                }),
                C::X(_) | C::Y(_) | C::Size(..) | C::Rotation(_) => {}
                C::Insets { .. } | C::Wrap(_) | C::Autofit(_) => {
                    let Some(mut body) = s.text().cloned() else {
                        continue;
                    };
                    let p = &mut body.props;
                    match change {
                        C::Insets {
                            left,
                            top,
                            right,
                            bottom,
                        } => {
                            p.inset_left = Some((*left).max(0));
                            p.inset_top = Some((*top).max(0));
                            p.inset_right = Some((*right).max(0));
                            p.inset_bottom = Some((*bottom).max(0));
                        }
                        C::Wrap(on) => p.wrap = Some(*on),
                        C::Autofit(a) => p.autofit = Some(*a),
                        _ => {}
                    }
                    ops.push(SlideOp::SetText {
                        loc: ed_model::slides::TextLoc::shape(slide, shape),
                        body: Some(Box::new(body)),
                    });
                }
            }
        }
        let mut h = DefaultHasher::new();
        ("format", field, slide).hash(&mut h);
        self.deck.view.shapes.hash(&mut h);
        self.edit(change.label(), Some(h.finish()), ops, |_, view| {
            view.clone()
        })
    }
}

#[cfg(test)]
#[path = "select_format_tests.rs"]
mod tests;
