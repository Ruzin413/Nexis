//! Another size for all slides, with what is on them.

use super::SlideOp;
use crate::doc::{CharFormat, Emu};
use crate::slides::*;

/// One change of the slides' size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rescale {
    pub from: SlideSize,
    pub to: SlideSize,
    /// What is on the slides fills the new size, and may go over its edges,
    /// instead of fitting in it.
    pub fill: bool,
}

impl Rescale {
    fn across(&self) -> (f64, f64) {
        let of = |new: Emu, old: Emu| new as f64 / old.max(1) as f64;
        (
            of(self.to.width, self.from.width),
            of(self.to.height, self.from.height),
        )
    }

    /// How much larger letters and drawings get.
    pub fn scale(&self) -> f64 {
        let (w, h) = self.across();
        if self.fill { w.max(h) } else { w.min(h) }
    }

    pub fn length(&self, v: Emu) -> Emu {
        (v as f64 * self.scale()).round() as Emu
    }

    /// A size of letters in half points.
    pub fn letters(&self, half_points: u32) -> u32 {
        ((f64::from(half_points) * self.scale()).round() as u32).max(2)
    }

    /// The new left, top, width and height of a box. A placeholder keeps its
    /// share of the slide; anything else keeps its form.
    pub fn place(&self, b: [Emu; 4], placeholder: bool) -> [Emu; 4] {
        let (w, h) = self.across();
        if placeholder {
            let by = |v: Emu, k: f64| (v as f64 * k).round() as Emu;
            return [by(b[0], w), by(b[1], h), by(b[2], w), by(b[3], h)];
        }
        let s = self.scale();
        let at = |v: Emu, old: Emu, new: Emu| {
            ((v as f64 - old as f64 / 2.0) * s + new as f64 / 2.0).round() as Emu
        };
        [
            at(b[0], self.from.width, self.to.width),
            at(b[1], self.from.height, self.to.height),
            self.length(b[2]),
            self.length(b[3]),
        ]
    }

    /// The room beside a text. What has the usual room keeps it.
    pub fn inset(&self, v: Emu, usual: Emu) -> Emu {
        if v == usual { v } else { self.length(v) }
    }

    fn chars(&self, f: &mut CharFormat) {
        if let Some(s) = &mut f.size {
            *s = self.letters(*s);
        }
    }

    fn para(&self, f: &mut SlideParaFormat) {
        for v in [&mut f.margin_left, &mut f.indent].into_iter().flatten() {
            *v = self.length(*v);
        }
        for s in [&mut f.space_before, &mut f.space_after, &mut f.line_spacing] {
            if let Some(Spacing::Points(p)) = s {
                *p = (f64::from(*p) * self.scale()).round() as i32;
            }
        }
    }

    fn list(&self, l: &mut ListStyle) {
        for level in l.levels.iter_mut().flatten() {
            self.para(&mut level.para);
            self.chars(&mut level.chars);
        }
    }

    /// `usual` tells the size that letters of a level have when nothing in
    /// this text says so.
    fn text(&self, t: &mut TextBody, usual: &dyn Fn(u8) -> Option<u32>) {
        let p = &mut t.props;
        for (v, usual) in [
            (&mut p.inset_left, 91_440),
            (&mut p.inset_top, 45_720),
            (&mut p.inset_right, 91_440),
            (&mut p.inset_bottom, 45_720),
        ] {
            if let Some(v) = v {
                *v = self.inset(*v, usual);
            }
        }
        for para in &mut t.paragraphs {
            self.para(&mut para.format);
            let level = para.format.level.unwrap_or(0).min(8);
            let own = t.list_style.levels[usize::from(level)].as_ref();
            let usual = match own.and_then(|l| l.chars.size) {
                Some(_) => None,
                None => usual(level),
            };
            let spans = para.text.spans.iter_mut().map(|s| &mut s.format);
            for f in spans.chain([&mut para.end]) {
                f.size = f.size.or(usual);
                self.chars(f);
            }
        }
        self.list(&mut t.list_style);
    }

    fn shape(&self, s: &mut Shape, outermost: bool, usual: &dyn Fn(u8) -> Option<u32>) {
        let placeholder = s.placeholder.is_some();
        // What is in a group moves with it.
        if let (Some(t), true) = (&mut s.transform, outermost) {
            [t.x, t.y, t.width, t.height] = self.place([t.x, t.y, t.width, t.height], placeholder);
        }
        let none = |_: u8| None;
        match &mut s.kind {
            ShapeKind::Auto(a) => {
                if let Some(t) = &mut a.text {
                    self.text(t, if placeholder { &none } else { usual });
                }
            }
            ShapeKind::Table(t) => {
                for c in &mut t.columns {
                    *c = self.length(*c);
                }
                for r in &mut t.rows {
                    r.height = self.length(r.height);
                    for c in &mut r.cells {
                        self.text(&mut c.text, usual);
                    }
                }
            }
            _ => {}
        }
        for inner in s.group.iter_mut().flat_map(|g| &mut g.shapes) {
            self.shape(inner, false, usual);
        }
    }
}

/// Everything that another slide size changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Resized {
    pub(super) size: SlideSize,
    pub(super) rescales: Vec<Rescale>,
    pub(super) slides: Vec<(SlideId, Vec<Shape>)>,
    pub(super) layouts: Vec<(LayoutId, Vec<Shape>)>,
    pub(super) masters: Vec<(MasterId, Vec<Shape>, [ListStyle; 2])>,
}

impl Presentation {
    /// Gives all slides another size. What is on them, on their layouts and
    /// masters follows, as large as fits or, with `fill`, as large as needed
    /// to cover the slide.
    pub fn resize_op(&self, to: SlideSize, fill: bool) -> Result<SlideOp, SlideError> {
        if !to.is_valid() {
            return Err(SlideError::BadSize(to.width, to.height));
        }
        let r = Rescale {
            from: self.size,
            to,
            fill,
        };
        let none = |_: u8| None;
        let slides = self.order.iter().filter_map(|id| {
            let slide = self.slides.get(id)?;
            let master = self.layouts.get(&slide.layout);
            let master = master.and_then(|l| self.masters.get(&l.master));
            let usual = |level: u8| {
                let size = |l: &ListStyle| l.level(level)?.chars.size;
                let own = master.and_then(|m| size(&m.other_style));
                own.or_else(|| size(&self.default_text)).or(Some(36))
            };
            let mut shapes = slide.shapes.clone();
            for s in &mut shapes {
                r.shape(s, true, &usual);
            }
            Some((*id, shapes))
        });
        let layouts = self.layouts.iter().map(|(id, l)| {
            let mut shapes = l.shapes.clone();
            for s in &mut shapes {
                r.shape(s, true, &none);
            }
            (*id, shapes)
        });
        let masters = self.masters.iter().map(|(id, m)| {
            let mut shapes = m.shapes.clone();
            for s in &mut shapes {
                r.shape(s, true, &none);
            }
            let mut styles = [m.title_style.clone(), m.body_style.clone()];
            for l in &mut styles {
                r.list(l);
            }
            (*id, shapes, styles)
        });
        let mut rescales = self.rescales.clone();
        rescales.push(r);
        Ok(SlideOp::Resize(Box::new(Resized {
            size: to,
            rescales,
            slides: slides.collect(),
            layouts: layouts.collect(),
            masters: masters.collect(),
        })))
    }

    pub(super) fn resize(&mut self, to: &Resized) -> Result<SlideOp, SlideError> {
        if let Some((id, _)) = to.slides.iter().find(|x| !self.slides.contains_key(&x.0)) {
            return Err(SlideError::NoSlide(*id));
        }
        if let Some((id, _)) = to.layouts.iter().find(|x| !self.layouts.contains_key(&x.0)) {
            return Err(SlideError::NoLayout(*id));
        }
        let mut old = to.clone();
        std::mem::swap(&mut old.size, &mut self.size);
        std::mem::swap(&mut old.rescales, &mut self.rescales);
        for (id, shapes) in &mut old.slides {
            let s = self.slides.get_mut(id).expect("checked above");
            std::mem::swap(shapes, &mut s.shapes);
        }
        for (id, shapes) in &mut old.layouts {
            let l = self.layouts.get_mut(id).expect("checked above");
            std::mem::swap(shapes, &mut l.shapes);
        }
        old.masters.retain(|m| self.masters.contains_key(&m.0));
        for (id, shapes, [title, body]) in &mut old.masters {
            let m = self.masters.get_mut(id).expect("just checked");
            std::mem::swap(shapes, &mut m.shapes);
            std::mem::swap(title, &mut m.title_style);
            std::mem::swap(body, &mut m.body_style);
        }
        Ok(SlideOp::Resize(Box::new(old)))
    }
}

#[cfg(test)]
#[path = "size_tests.rs"]
mod tests;
