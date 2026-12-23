//! The format painter, and cropping pictures.

use ed_model::doc::{CharFormat, CharProp, Color};
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    Crop, Fill, FillDetail, Outline, Paint, ShadowSetting, Shape, ShapeId, ShapeKind, SlideError,
    SlideParaFormat, SlideParaProp, TextLoc, Transform,
};
use ed_text::Shaper;

pub use ed_editor::frame::crop_to;

use crate::editor::SlideEditor;

/// How a shape and its text look, to put on others.
#[derive(Clone, Debug, PartialEq)]
pub struct Format {
    /// `None` when taken from selected text: only text gets it.
    shape: Option<ShapeFormat>,
    text: Option<(CharFormat, SlideParaFormat)>,
}

#[derive(Clone, Debug, PartialEq)]
struct ShapeFormat {
    fill: Option<Fill>,
    detail: Option<FillDetail>,
    outline: Option<Outline>,
    shadow: Option<ShadowSetting>,
}

/// Every property of a format, so that what it does not set is cleared.
/// Links stay with their text.
fn char_props(f: &CharFormat) -> Vec<CharProp> {
    use CharProp as P;
    let f = f.clone();
    vec![
        P::Bold(f.bold),
        P::Italic(f.italic),
        P::Underline(f.underline),
        P::Strike(f.strike),
        P::Font(f.font),
        P::FontEastAsia(f.font_east_asia),
        P::FontCs(f.font_cs),
        P::Size(f.size),
        P::Color(f.color),
        P::Highlight(f.highlight),
        P::Vertical(f.vertical),
        P::Spacing(f.spacing),
    ]
}

fn para_props(f: &SlideParaFormat) -> Vec<SlideParaProp> {
    use SlideParaProp as P;
    vec![
        P::Align(f.align.clone()),
        P::SpaceBefore(f.space_before),
        P::SpaceAfter(f.space_after),
        P::LineSpacing(f.line_spacing),
    ]
}

impl Format {
    /// Whether it was taken from a shape, not from text.
    pub fn of_shape(&self) -> bool {
        self.shape.is_some()
    }
}

impl<S: Shaper> SlideEditor<S> {
    /// The format of the selected text, or of the first selected shape and
    /// the start of its text.
    pub fn copy_format(&self) -> Option<Format> {
        let pres = &self.deck.pres;
        let text_at = |loc: TextLoc, para: usize, offset: usize| {
            let p = pres.paragraph(loc, para)?;
            let f = p.text.format_at(offset).cloned();
            Some((f.unwrap_or_else(|| p.end.clone()), p.format.clone()))
        };
        if let Some((a, h)) = self.deck.view.text {
            let first = if (a.para, a.offset) <= (h.para, h.offset) {
                a
            } else {
                h
            };
            return Some(Format {
                shape: None,
                text: text_at(first.loc, first.para, first.offset),
            });
        }
        let slide = self.deck.view.slide?;
        let id = *self.deck.view.shapes.first()?;
        let shape = pres.shape(slide, id)?;
        let inherited = pres.inherited(slide, id);
        let fill = std::iter::once(shape)
            .chain(inherited)
            .find_map(|s| s.fill.clone())
            .or_else(|| match pres.shape_fill(slide, id) {
                Paint::Solid(rgb) => Some(Fill::Solid(Color::Rgb(rgb))),
                _ => None,
            });
        Some(Format {
            shape: Some(ShapeFormat {
                fill,
                detail: pres.shape_fill_detail(slide, id).cloned(),
                outline: shape.outline.clone(),
                shadow: shape.shadow.clone(),
            }),
            text: match shape.kind {
                ShapeKind::Auto(_) => text_at(TextLoc::shape(slide, id), 0, 0),
                _ => None,
            },
        })
    }

    /// Puts a format on the selected text, the word the caret is in, or the
    /// selected shapes.
    pub fn paint_format(&mut self, format: &Format) -> Result<(), SlideError> {
        self.history.end_merge();
        let mut ops = Vec::new();
        if let Some((a, h)) = self.deck.view.text {
            let Some((chars, _)) = &format.text else {
                return Ok(());
            };
            let (mut a, mut b) = if (a.para, a.offset) <= (h.para, h.offset) {
                (a, h)
            } else {
                (h, a)
            };
            if a == b {
                let text = self.deck.pres.paragraph(a.loc, a.para);
                let text = text.map_or("", |p| &p.text.text);
                let word = self.renderer.shaper().word_at(text, a.offset);
                (a, b) = (a.loc.at(a.para, word.start), a.loc.at(a.para, word.end));
            }
            for p in a.para..=b.para {
                let len = self.para_text(a.loc, p).len();
                let from = if p == a.para { a.offset } else { 0 };
                let to = if p == b.para { b.offset } else { len };
                if to > from {
                    ops.push(SlideOp::FormatText {
                        at: a.loc.at(p, from),
                        len: to - from,
                        props: char_props(chars),
                    });
                }
            }
            return self.edit("Format painter", None, ops, |_, v| v.clone());
        }
        let Some(slide) = self.deck.view.slide else {
            return Ok(());
        };
        for shape in self.drawable_selected() {
            if let Some(f) = &format.shape {
                // Markup may name a picture by an id only its slide knows;
                // it is written anew from the detail.
                let fill = match &f.detail {
                    Some(_) => Some(Fill::Other("".into())),
                    None => f.fill.clone(),
                };
                ops.push(SlideOp::SetFillDetail {
                    slide,
                    shape,
                    fill,
                    detail: f.detail.clone(),
                });
                ops.push(SlideOp::SetOutline {
                    slide,
                    shape,
                    outline: f.outline.clone(),
                });
                ops.push(SlideOp::SetShadow {
                    slide,
                    shape,
                    shadow: f.shadow.clone(),
                });
            }
            let loc = TextLoc::shape(slide, shape);
            let (Some((chars, para)), Some(text)) = (&format.text, self.deck.pres.text(loc)) else {
                continue;
            };
            for (i, p) in text.paragraphs.iter().enumerate() {
                ops.push(SlideOp::FormatParagraph {
                    loc,
                    para: i,
                    props: para_props(para),
                });
                if !p.text.text.is_empty() {
                    ops.push(SlideOp::FormatText {
                        at: loc.at(i, 0),
                        len: p.text.text.len(),
                        props: char_props(chars),
                    });
                }
            }
        }
        self.edit("Format painter", None, ops, |_, v| v.clone())
    }

    /// The picture that is selected on its own.
    pub fn selected_picture(&self) -> Option<ShapeId> {
        let [id] = self.deck.view.shapes[..] else {
            return None;
        };
        let shape: &Shape = self.deck.pres.shape(self.deck.view.slide?, id)?;
        matches!(shape.kind, ShapeKind::Picture(_)).then_some(id)
    }

    /// Crops a picture to the place and size `crop_to` gave.
    pub fn crop_picture(
        &mut self,
        id: ShapeId,
        to: Transform,
        crop: Crop,
    ) -> Result<(), SlideError> {
        let Some(slide) = self.deck.view.slide else {
            return Ok(());
        };
        let mut ops = self.deck.pres.place_shapes(slide, &[(id, to)])?;
        ops.push(SlideOp::SetCrop {
            slide,
            shape: id,
            crop,
        });
        self.history.end_merge();
        self.edit("Crop", None, ops, |_, v| v.clone())
    }

    pub fn crop_of(&self, id: ShapeId) -> Option<Crop> {
        match &self.deck.pres.shape(self.deck.view.slide?, id)?.kind {
            ShapeKind::Picture(p) => Some(p.crop),
            _ => None,
        }
    }
}
