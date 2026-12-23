//! The looks of the Shape Styles gallery for the selected shapes.

use ed_model::slide_ops::SlideOp;
use ed_model::slides::{Fill, Shape, ShapeKind, SlideError, quick_style};
use ed_text::Shaper;

use crate::editor::SlideEditor;

impl<S: Shaper> SlideEditor<S> {
    /// The selected shapes, with those in groups, that can have a style.
    fn styled(&self) -> Vec<&Shape> {
        let mut out = Vec::new();
        let slide = self.current_slide().and_then(|s| self.deck.pres.slide(s));
        for id in &self.deck.view.shapes {
            if let Some(s) = slide.and_then(|s| s.find_shape(*id)) {
                s.visit(&mut |x| {
                    if matches!(x.kind, ShapeKind::Auto(_)) {
                        out.push(x);
                    }
                });
            }
        }
        out
    }

    /// Whether the gallery has something to do.
    pub fn can_style(&self) -> bool {
        !self.styled().is_empty()
    }

    /// The row and column of the gallery the first selected shape has.
    pub fn shape_look(&self) -> Option<(usize, usize)> {
        let s = *self.styled().first()?;
        // A gradient is told by its detail; its markup is only in files.
        let same_fill = |fill: &Option<Fill>| match (&s.fill, fill) {
            (Some(Fill::Other(_)), Some(Fill::Other(_))) => true,
            (own, fill) => own == fill,
        };
        let columns = 0..ed_model::slides::QUICK_COLORS.len();
        let rows = 0..ed_model::slides::QUICK_STYLES.len();
        rows.flat_map(|r| columns.clone().map(move |c| (r, c)))
            .find(|(r, c)| {
                quick_style(*r, *c).is_some_and(|q| {
                    s.style.as_ref() == Some(&q.style)
                        && same_fill(&q.fill)
                        && (&s.fill_detail, &s.outline) == (&q.fill_detail, &q.outline)
                })
            })
    }

    /// Gives the selected shapes a look of the gallery in place of their own
    /// fill, line and shadow.
    pub fn set_shape_look(&mut self, row: usize, column: usize) -> Result<(), SlideError> {
        let (Some(slide), Some(look)) = (self.current_slide(), quick_style(row, column)) else {
            return Ok(());
        };
        let mut ops = Vec::new();
        for s in self.styled() {
            let shape = s.id;
            ops.push(SlideOp::SetStyle {
                slide,
                shape,
                style: Some(Box::new(look.style.clone())),
            });
            ops.push(SlideOp::SetFillDetail {
                slide,
                shape,
                fill: look.fill.clone(),
                detail: look.fill_detail.clone(),
            });
            let ends = s.outline.as_ref().map(|o| o.ends).unwrap_or_default();
            let mut outline = look.outline.clone();
            // The ends of a line are not part of its look.
            if ends != Default::default() {
                outline.get_or_insert_default().ends = ends;
            }
            ops.push(SlideOp::SetOutline {
                slide,
                shape,
                outline,
            });
            ops.push(SlideOp::SetShadow {
                slide,
                shape,
                shadow: None,
            });
        }
        if ops.is_empty() {
            return Ok(());
        }
        self.end_merge();
        self.edit("Shape Style", None, ops, |_, view| view.clone())
    }
}

#[cfg(test)]
#[path = "shape_styles_tests.rs"]
mod tests;
