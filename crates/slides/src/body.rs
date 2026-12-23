//! Shapes that grow with their text, and text that shrinks to stay in its
//! shape: worked out again with every change of the text or the shape.

use ed_model::doc::{Align, Emu};
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    Autofit, Presentation, ShapeId, ShapeKind, SlideId, TextAnchor, TextLoc, Transform,
};
use ed_render::{Point, Rect};
use ed_text::Shaper;

use crate::Fonts;
use crate::text::{self, Request, Source, TextBox, px};

/// The steps text shrinks in: size and what is taken off the lines, in
/// 1000ths of a percent.
const STEPS: [(u32, u32); 13] = [
    (100_000, 0),
    (100_000, 10_000),
    (92_500, 10_000),
    (92_500, 20_000),
    (85_000, 20_000),
    (77_500, 20_000),
    (70_000, 20_000),
    (62_500, 20_000),
    (55_000, 20_000),
    (47_500, 20_000),
    (40_000, 20_000),
    (32_500, 20_000),
    (25_000, 20_000),
];

fn emu(v: f32) -> Emu {
    (f64::from(v) * 9525.0).round() as Emu
}

/// The shape whose text or size an operation changes.
pub(crate) fn touched(op: &SlideOp) -> Option<(SlideId, ShapeId)> {
    use SlideOp as O;
    let of = |loc: &TextLoc| loc.cell.is_none().then_some((loc.slide, loc.shape));
    match op {
        O::InsertText { at, .. }
        | O::DeleteText { at, .. }
        | O::FormatText { at, .. }
        | O::SetSpans { at, .. }
        | O::SplitParagraph { at, .. } => of(&at.loc),
        O::FormatParagraph { loc, .. }
        | O::SetParaFormat { loc, .. }
        | O::SetParaEnd { loc, .. }
        | O::JoinParagraph { loc, .. }
        | O::SetText { loc, .. } => of(loc),
        O::SetTransform { slide, shape, .. } | O::SetForm { slide, shape, .. } => {
            Some((*slide, *shape))
        }
        _ => None,
    }
}

/// What makes a shape of the slide fit its text, or the text its shape.
pub(crate) fn fit<S: Shaper>(
    shaper: &S,
    fonts: &mut Fonts,
    pres: &Presentation,
    (slide, id): (SlideId, ShapeId),
) -> Option<SlideOp> {
    // Those in groups have the size the group gives them.
    let shape = pres.slide(slide)?.shapes.iter().find(|s| s.id == id)?;
    let ShapeKind::Auto(a) = &shape.kind else {
        return None;
    };
    let body = a.text.as_ref()?;
    let props = pres.body_props(slide, id);
    let autofit = props.autofit.filter(|f| *f != Autofit::None)?;
    let t = pres.shape_transform(slide, id)?;
    let frame = Rect::new(px(t.x), px(t.y), px(t.width), px(t.height));
    let place = crate::form::text_area(a, &shape.form, frame, false);
    let turn = text::turn_of(&props);
    let middle = Point::new(frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
    let mut lay_out = |scale: Option<(u32, u32)>| -> TextBox {
        let request = Request {
            source: Source::Slide(TextLoc::shape(slide, id)),
            body,
            frame: place,
            number: 1,
            color: None,
            bold: false,
            italic: false,
            turn: Some((turn, middle)),
            scale,
        };
        text::lay_out(shaper, fonts, pres, &request)
    };
    let side = |v: Option<Emu>| px(v.unwrap_or(0));
    let across = side(props.inset_left) + side(props.inset_right);
    let down = side(props.inset_top) + side(props.inset_bottom);
    match autofit {
        Autofit::None => None,
        Autofit::Shrink {
            font_scale,
            line_reduction,
        } => {
            let room = if turn == 0.0 {
                place.h - down
            } else {
                place.w - across
            };
            if room <= 1.0 {
                return None;
            }
            let now = font_scale.unwrap_or(100_000);
            let cut = line_reduction.unwrap_or(0);
            let at = STEPS.iter().position(|s| *s == (now, cut));
            let first = at.or_else(|| STEPS.iter().position(|s| s.0 <= now));
            let mut i = first.unwrap_or(STEPS.len() - 1);
            let mut fits = |i: usize| lay_out(Some(STEPS[i])).height <= room + 0.5;
            if fits(i) {
                while i > 0 && fits(i - 1) {
                    i -= 1;
                }
                // One that PowerPoint worked out between two steps is right.
                if at.is_none() && Some(i) == first {
                    return None;
                }
            } else {
                while i + 1 < STEPS.len() && !fits(i) {
                    i += 1;
                }
            }
            let some = |v: u32, usual: u32| (v != usual).then_some(v);
            let to = Autofit::Shrink {
                font_scale: some(STEPS[i].0, 100_000),
                line_reduction: some(STEPS[i].1, 0),
            };
            if to == autofit {
                return None;
            }
            let mut body = body.clone();
            body.props.autofit = Some(to);
            Some(SlideOp::SetText {
                loc: TextLoc::shape(slide, id),
                body: Some(Box::new(body)),
            })
        }
        Autofit::Resize => {
            let laid = lay_out(None);
            // The part of the shape that is for text stays the same part.
            let grown = |full: f32, part: f32, need: f32| {
                let ratio = if full > 0.0 && part > 0.0 {
                    (part / full).clamp(0.1, 1.0)
                } else {
                    1.0
                };
                need / ratio
            };
            let (mut w, mut h) = (frame.w, frame.h);
            if turn == 0.0 {
                h = grown(frame.h, place.h, laid.height + down);
                if props.wrap == Some(false) {
                    let long = laid.paras.iter().map(|p| {
                        let g = &p.layout.geometry;
                        g.left.max(g.left + g.first) + p.layout.shaped.width
                    });
                    let need = long.fold(0.0, f32::max) + across;
                    w = grown(frame.w, place.w, need);
                }
            } else {
                w = grown(frame.w, place.w, laid.height + across);
            }
            let near = |a: f32, b: f32| (a - b).abs() < 0.05;
            if near(w, frame.w) && near(h, frame.h) {
                return None;
            }
            // Which side stays: above or below, left or right.
            let keep = |anchor: f32, more: f32| (0.5 - anchor) * more;
            let level = match props.anchor {
                Some(TextAnchor::Middle) => 0.5,
                Some(TextAnchor::Bottom) => 1.0,
                _ => 0.0,
            };
            let first = body.paragraphs.first()?;
            let aligned = pres.resolve_para(TextLoc::shape(slide, id), &first.format);
            let aside = match (aligned.align, turn) {
                (_, 90.0) => 1.0 - level,
                (_, 270.0) => level,
                (Some(Align::Center), _) => 0.5,
                (Some(Align::Right), _) => 1.0,
                _ => 0.0,
            };
            let level = if turn == 0.0 { level } else { 0.5 };
            let (dx, dy) = (keep(aside, w - frame.w), keep(level, h - frame.h));
            let turned = (t.rotation as f32 / 60_000.0).to_radians();
            let (sin, cos) = turned.sin_cos();
            let (cx, cy) = (
                middle.x + dx * cos - dy * sin,
                middle.y + dx * sin + dy * cos,
            );
            Some(SlideOp::SetTransform {
                slide,
                shape: id,
                transform: Some(Transform {
                    x: emu(cx - w / 2.0),
                    y: emu(cy - h / 2.0),
                    width: emu(w),
                    height: emu(h),
                    ..t
                }),
            })
        }
    }
}

#[cfg(test)]
#[path = "body_tests.rs"]
mod tests;
