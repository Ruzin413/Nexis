//! What can be done when a text is too long for its box: shrink it, stop
//! that, or give it a second slide or column.

use ed_model::slide_ops::SlideOp;
use ed_model::slides::{Autofit, PlaceholderKind, ShapeKind, SlideError, TextBody, TextLoc};
use ed_render::Rect;
use ed_text::Shaper;

use crate::View;
use crate::editor::SlideEditor;
use crate::select_format::ShapeChange;

/// The text being edited, when it is or would be too long for its box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TooLong {
    /// The box on the slide.
    pub frame: Rect,
    /// Whether its letters are made smaller now.
    pub shrunk: bool,
    /// Whether it is a list that can go on on another slide.
    pub list: bool,
    /// How many paragraphs it has.
    pub paragraphs: usize,
}

impl<S: Shaper> SlideEditor<S> {
    pub fn too_long(&mut self) -> Option<TooLong> {
        let loc = self.editing_text().filter(|l| l.cell.is_none())?;
        let pres = &self.deck.pres;
        let shape = pres.slide(loc.slide)?.find_shape(loc.shape)?;
        let kind = shape.placeholder.as_ref().map(|p| &p.kind);
        let list = matches!(kind, Some(PlaceholderKind::Body | PlaceholderKind::Object));
        let (placed, paragraphs) = (kind.is_some(), pres.text(loc)?.paragraphs.len());
        let shrunk = match pres.body_props(loc.slide, loc.shape).autofit {
            Some(Autofit::Shrink {
                font_scale,
                line_reduction,
            }) => {
                if font_scale.is_none() && line_reduction.is_none() {
                    return None;
                }
                true
            }
            Some(Autofit::None) if placed => {
                let laid = self.text_box(loc)?;
                if laid.height <= laid.inner.h + 0.5 {
                    return None;
                }
                false
            }
            _ => return None,
        };
        let scene = self.scene(self.current())?;
        Some(TooLong {
            frame: scene.shape(loc.shape)?.frame,
            shrunk,
            list,
            paragraphs,
        })
    }

    /// Makes the letters smaller so that they fit, or leaves them as they are.
    pub fn fit_text(&mut self, on: bool) -> Result<(), SlideError> {
        let to = match on {
            true => Autofit::Shrink {
                font_scale: None,
                line_reduction: None,
            },
            false => Autofit::None,
        };
        self.end_merge();
        self.change_shape("fit", &ShapeChange::Autofit(to))?;
        self.end_merge();
        Ok(())
    }

    /// Moves the second half of the list to a new slide with the same title.
    pub fn split_text(&mut self) -> Result<(), SlideError> {
        self.go_on("Split Text", |body| {
            let half = body.paragraphs.len().div_ceil(2);
            // What belongs to a point stays with it.
            let level = |i: usize| body.paragraphs[i].format.level.unwrap_or(0);
            let top = (0..body.paragraphs.len()).map(level).min().unwrap_or(0);
            let starts = (1..body.paragraphs.len()).filter(|i| level(*i) == top);
            let at = starts.min_by_key(|i| i.abs_diff(half)).unwrap_or(half);
            body.paragraphs.split_off(at.min(body.paragraphs.len()))
        })
    }

    /// A new slide with the same title and an empty list, to type on.
    pub fn continue_text(&mut self) -> Result<(), SlideError> {
        self.go_on("Continue on a New Slide", |_| Vec::new())
    }

    fn go_on(
        &mut self,
        label: &str,
        moved: impl FnOnce(&mut TextBody) -> Vec<ed_model::slides::SlidePara>,
    ) -> Result<(), SlideError> {
        let Some(loc) = self.editing_text().filter(|l| l.cell.is_none()) else {
            return Ok(());
        };
        let pres = &mut self.deck.pres;
        let (Some(slide), Some(index)) = (pres.slide(loc.slide), pres.slide_index(loc.slide))
        else {
            return Ok(());
        };
        let place = slide
            .find_shape(loc.shape)
            .and_then(|s| s.placeholder.clone());
        let (Some(place), Some(old)) = (place, pres.text(loc)) else {
            return Ok(());
        };
        let title = slide.shapes.iter().find_map(|s| match &s.kind {
            ShapeKind::Auto(a) if is_title(s.placeholder.as_ref()?) => a.text.clone(),
            _ => None,
        });
        let (layout, mut kept) = (slide.layout, old.clone());
        let mut rest = TextBody {
            paragraphs: moved(&mut kept),
            ..kept.clone()
        };
        if rest.paragraphs.is_empty() {
            rest.paragraphs.push(Default::default());
        }
        for body in [&mut kept, &mut rest] {
            if let Some(Autofit::Shrink { .. }) = body.props.autofit {
                body.props.autofit = None;
            }
        }
        let mut op = pres.add_slide(layout, index + 1)?;
        let SlideOp::InsertSlide { id, slide: new, .. } = &mut op else {
            unreachable!("add_slide inserts a slide");
        };
        let (id, mut there) = (*id, None);
        for s in &mut new.shapes {
            let ShapeKind::Auto(a) = &mut s.kind else {
                continue;
            };
            match &s.placeholder {
                Some(p) if *p == place => {
                    a.text = Some(rest.clone());
                    there = Some(TextLoc::shape(id, s.id));
                }
                Some(p) if is_title(p) && title.is_some() => a.text = title.clone(),
                _ => {}
            }
        }
        // The layout has no such place any more.
        let Some(there) = there else {
            return Ok(());
        };
        let footers = self.footers_after(Some(loc.slide));
        if let SlideOp::InsertSlide { slide: new, .. } = &mut op {
            self.deck.pres.add_footers(new, &footers);
        }
        let mut ops = vec![op];
        if self.deck.pres.text(loc) != Some(&kept) {
            ops.push(SlideOp::SetText {
                loc,
                body: Some(Box::new(kept)),
            });
        }
        // Both texts find their size anew.
        ops.push(SlideOp::SetText {
            loc: there,
            body: Some(Box::new(rest)),
        });
        self.end_merge();
        let at = there.at(0, 0);
        self.edit(label, None, ops, move |_, _| View {
            slide: Some(id),
            shapes: vec![there.shape],
            text: Some((at, at)),
            cells: None,
        })?;
        self.reset_typing();
        Ok(())
    }
}

fn is_title(p: &ed_model::slides::Placeholder) -> bool {
    matches!(
        p.kind,
        PlaceholderKind::Title | PlaceholderKind::CenteredTitle
    )
}

#[cfg(test)]
mod tests {
    use ed_text::FakeShaper;

    use super::*;

    fn long_list(points: usize) -> SlideEditor<FakeShaper> {
        let data = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../pptx/tests/data/powerpoint.pptx"
        );
        let bytes = std::fs::read(data).unwrap();
        let mut e = SlideEditor::new(FakeShaper, ed_pptx::open(&bytes).unwrap().0);
        let layouts = e.layouts();
        let layout = layouts.iter().find(|l| l.1 == "Title and Content");
        e.add_slide(layout.unwrap().0).unwrap();
        let slide = e.current_slide().unwrap();
        let ids: Vec<_> = (e.presentation().slide(slide).unwrap().shapes.iter())
            .map(|s| s.id)
            .collect();
        e.edit_text_at(TextLoc::shape(slide, ids[0]).at(0, 0));
        e.type_text("The title").unwrap();
        e.edit_text_at(TextLoc::shape(slide, ids[1]).at(0, 0));
        let lines: Vec<String> = (1..=points).map(|n| format!("point {n}")).collect();
        e.type_text(&lines.join("\n")).unwrap();
        e
    }

    fn texts(e: &SlideEditor<FakeShaper>, index: usize) -> Vec<Vec<String>> {
        let pres = e.presentation();
        let slide = pres.slide(pres.slide_ids()[index]).unwrap();
        let of = |s: &ed_model::slides::Shape| match &s.kind {
            ShapeKind::Auto(a) => a.text.as_ref().map(|t| {
                t.paragraphs
                    .iter()
                    .map(|p| p.text.text.clone())
                    .collect::<Vec<_>>()
            }),
            _ => None,
        };
        slide.shapes.iter().filter_map(of).collect()
    }

    #[test]
    fn a_long_list_says_so_until_it_is_told_to_stop() {
        let mut e = long_list(3);
        assert_eq!(e.too_long(), None);
        let mut e = long_list(24);
        let found = e.too_long().unwrap();
        assert!(found.shrunk && found.list && found.paragraphs == 24);
        e.fit_text(false).unwrap();
        assert!(!e.too_long().unwrap().shrunk);
        e.fit_text(true).unwrap();
        assert_eq!(e.too_long(), Some(found));
        e.undo();
        e.undo();
        assert_eq!(e.too_long(), Some(found));
    }

    #[test]
    fn the_second_half_goes_to_a_slide_with_the_same_title() {
        let mut e = long_list(24);
        let (at, count) = (e.current(), e.slide_count());
        e.split_text().unwrap();
        assert_eq!((e.current(), e.slide_count()), (at + 1, count + 1));
        let (first, second) = (texts(&e, at), texts(&e, at + 1));
        assert_eq!((&first[0], &second[0]), (&second[0], &first[0]));
        assert_eq!((first[1].len(), second[1].len()), (12, 12));
        assert_eq!(second[1][0], "point 13");
        assert_eq!(e.too_long(), None);
        e.undo();
        assert_eq!(e.slide_count(), count);
        assert_eq!(texts(&e, at)[1].len(), 24);
    }

    #[test]
    fn a_new_slide_to_go_on_with_is_empty() {
        let mut e = long_list(24);
        let at = e.current();
        e.continue_text().unwrap();
        assert_eq!(texts(&e, at)[1].len(), 24);
        assert_eq!(texts(&e, at + 1), [vec!["The title"], vec![""]]);
        e.type_text("more").unwrap();
        assert_eq!(texts(&e, at + 1)[1], ["more"]);
    }
}
