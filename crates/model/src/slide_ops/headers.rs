//! The operations that put the date, footer and number on slides.

use super::SlideOp;
use crate::doc::{CharFormat, RichText};
use crate::slides::*;

fn plain(text: &str) -> SlidePara {
    SlidePara::new(text)
}

fn field(f: SlideField, shown: &str) -> SlidePara {
    let mut text = RichText::default();
    let format = CharFormat {
        language: Some(f.language().into()),
        ..CharFormat::default()
    };
    text.push_object(f.object(shown), format);
    SlidePara {
        text,
        ..SlidePara::default()
    }
}

/// The text of the placeholder of `kind`; `None` when it is not wanted.
fn wanted(f: &Footers, kind: &PlaceholderKind) -> Option<SlidePara> {
    match kind {
        PlaceholderKind::Date => f.date.as_ref().map(|d| match d {
            FooterDate::Updating(d) => field(SlideField::Date(*d), ""),
            FooterDate::Fixed(t) => plain(t),
        }),
        PlaceholderKind::Footer => f.footer.as_deref().map(plain),
        _ => f
            .number
            .then(|| field(SlideField::Number, "\u{2039}#\u{203a}")),
    }
}

/// `text` where `old` was, with the formatting its first letter had.
fn retyped(old: &TextBody, mut para: SlidePara) -> TextBody {
    if let Some(first) = old.paragraphs.first() {
        para.format = first.format.clone();
        para.end = first.end.clone();
        if let Some(s) = first.text.spans.first() {
            for x in &mut para.text.spans {
                let own = x.format.language.take();
                x.format = s.format.clone();
                x.format.language = own.or(x.format.language.take());
            }
        }
    }
    TextBody {
        paragraphs: vec![para],
        ..old.clone()
    }
}

impl Presentation {
    /// A placeholder of `kind` like the layout's, if that has one.
    fn footer_shape(
        &mut self,
        layout: LayoutId,
        kind: &PlaceholderKind,
        para: SlidePara,
    ) -> Option<Shape> {
        let like = of_kind(&self.layouts.get(&layout)?.shapes, kind)?;
        let (name, placeholder) = (like.name.clone(), like.placeholder.clone()?);
        let text = TextBody {
            paragraphs: vec![para],
            ..TextBody::default()
        };
        let kind = ShapeKind::Auto(AutoShape {
            geometry: Geometry::Rect,
            text: Some(text),
            text_box: false,
            connector: false,
        });
        Some(Shape {
            placeholder: Some(placeholder),
            ..Shape::new(self.new_shape_id(), &name, kind)
        })
    }

    /// Adds this date, footer and number to a slide that is not in the
    /// presentation yet, except to a title slide that is to have none.
    pub fn add_footers(&mut self, slide: &mut Slide, f: &Footers) {
        let title = self.layouts.get(&slide.layout);
        let title = title.is_some_and(|l| l.kind.as_deref() == Some("title"));
        if title && self.no_title_footers {
            return;
        }
        for kind in FOOTER_KINDS {
            if of_kind(&slide.shapes, &kind).is_none()
                && let Some(para) = wanted(f, &kind)
                && let Some(shape) = self.footer_shape(slide.layout, &kind, para)
            {
                slide.shapes.push(shape);
            }
        }
    }

    /// Gives a slide exactly this date, footer and number. What its layout
    /// has no place for is left out.
    pub fn footer_ops(&mut self, slide: SlideId, f: &Footers) -> Result<Vec<SlideOp>, SlideError> {
        let s = self.slide(slide).ok_or(SlideError::NoSlide(slide))?;
        let now = s.footers();
        let layout = s.layout;
        let mut count = s.shapes.len();
        let mut ops = Vec::new();
        for kind in FOOTER_KINDS {
            let there = self
                .slide(slide)
                .and_then(|s| of_kind(&s.shapes, &kind))
                .map(|x| (x.id, x.text().cloned().unwrap_or_default()));
            let same = match kind {
                PlaceholderKind::Date => now.date == f.date,
                PlaceholderKind::Footer => now.footer == f.footer,
                _ => now.number == f.number,
            };
            match (there, wanted(f, &kind)) {
                (Some((id, old)), Some(para)) if !same => ops.push(SlideOp::SetText {
                    loc: TextLoc::shape(slide, id),
                    body: Some(Box::new(retyped(&old, para))),
                }),
                (Some((id, _)), None) => {
                    count -= 1;
                    ops.push(SlideOp::DeleteShape { slide, shape: id });
                }
                (None, Some(para)) => {
                    let Some(shape) = self.footer_shape(layout, &kind, para) else {
                        continue;
                    };
                    ops.push(SlideOp::InsertShape {
                        slide,
                        index: count,
                        shape: Box::new(shape),
                    });
                    count += 1;
                }
                _ => {}
            }
        }
        Ok(ops)
    }

    /// The same for every slide; a title slide gets none when `not_title`.
    /// Later slides are to do the same, so the choice is kept.
    pub fn footer_ops_for_all(
        &mut self,
        f: &Footers,
        not_title: bool,
    ) -> Result<Vec<SlideOp>, SlideError> {
        let mut ops = Vec::new();
        if self.no_title_footers != not_title {
            ops.push(SlideOp::SetNoTitleFooters(not_title));
        }
        let none = Footers::default();
        for id in self.slide_ids().to_vec() {
            let f = match not_title && self.is_title_slide(id) {
                true => &none,
                false => f,
            };
            ops.extend(self.footer_ops(id, f)?);
        }
        Ok(ops)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::Theme;
    use crate::history::Document;

    fn holder(pres: &mut Presentation, kind: PlaceholderKind, index: u32) -> Shape {
        let id = pres.new_shape_id();
        let mut s = Shape::text_box(id, Transform::new(1, 2, 3, 4), "");
        s.placeholder = Some(Placeholder { kind, index });
        s
    }

    /// A title slide, a slide with places for all three, and one with a
    /// place for the number alone.
    fn deck() -> (Presentation, Vec<SlideId>) {
        let mut p = Presentation::new(SlideSize::WIDESCREEN);
        let master = p.add_master(Master::new(Theme::default()));
        let mut ids = Vec::new();
        for (kind, places) in [("title", 3), ("obj", 3), ("blank", 1)] {
            let mut shapes = vec![holder(&mut p, PlaceholderKind::SlideNumber, 12)];
            if places == 3 {
                shapes.push(holder(&mut p, PlaceholderKind::Date, 10));
                shapes.push(holder(&mut p, PlaceholderKind::Footer, 11));
            }
            let layout = p
                .add_layout(Layout {
                    name: kind.into(),
                    kind: Some(kind.into()),
                    master,
                    background: Background::Inherit,
                    shapes,
                    show_master_shapes: true,
                    color_map: None,
                    source: None,
                })
                .unwrap();
            ids.push(p.push_slide(Slide::new(layout)).unwrap());
        }
        (p, ids)
    }

    fn run(p: &mut Presentation, ops: Vec<SlideOp>) -> Vec<SlideOp> {
        let mut back: Vec<SlideOp> = ops.iter().map(|o| p.apply(o).unwrap()).collect();
        back.reverse();
        back
    }

    #[test]
    fn footers_go_on_every_slide_but_the_title() {
        let (mut p, ids) = deck();
        let before = p.clone();
        let all = Footers {
            date: Some(FooterDate::Updating(DateField::new(3, true))),
            number: true,
            footer: Some("वार्षिक प्रतिवेदन".into()),
        };
        let ops = p.footer_ops_for_all(&all, true).unwrap();
        let back = run(&mut p, ops);
        assert_eq!(p.slide(ids[0]).unwrap().footers(), Footers::default());
        assert_eq!(p.slide(ids[1]).unwrap().footers(), all);
        // The last layout only has a place for the number.
        let third = p.slide(ids[2]).unwrap().footers();
        assert_eq!((third.date, third.number, third.footer), (None, true, None));
        // They take their place from the layout.
        let s = &p.slide(ids[1]).unwrap().shapes[0];
        assert_eq!(s.placeholder.as_ref().unwrap().index, 10);
        assert_eq!(
            p.shape_transform(ids[1], s.id),
            Some(Transform::new(1, 2, 3, 4))
        );
        assert!(p.no_title_footers);
        // Nothing to do the second time.
        assert!(p.footer_ops_for_all(&all, true).unwrap().is_empty());
        run(&mut p, back);
        assert_eq!(p, before);
    }

    #[test]
    fn changing_a_footer_keeps_its_formatting() {
        let (mut p, ids) = deck();
        let mut f = Footers {
            footer: Some("one".into()),
            number: true,
            ..Footers::default()
        };
        let ops = p.footer_ops(ids[1], &f).unwrap();
        run(&mut p, ops);
        let id = p.slide(ids[1]).unwrap().shapes[0].id;
        let loc = TextLoc::shape(ids[1], id);
        let bold = SlideOp::FormatText {
            at: loc.at(0, 0),
            len: 3,
            props: vec![crate::doc::CharProp::Bold(Some(true))],
        };
        run(&mut p, vec![bold]);
        f.footer = Some("two".into());
        f.number = false;
        let ops = p.footer_ops(ids[1], &f).unwrap();
        run(&mut p, ops);
        assert_eq!(p.slide(ids[1]).unwrap().footers(), f);
        assert!(p.char_format(loc.at(0, 0)).unwrap().bold);
        assert_eq!(p.slide(ids[1]).unwrap().shapes.len(), 1);
    }
}
