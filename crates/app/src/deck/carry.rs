//! Shapes and slides that go to another presentation, in this window or in
//! another one: as a small file of their own.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ed_model::history::Document;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    FillDetail, LinkTarget, Presentation, Shape, ShapeId, ShapeKind, SlideId, SlideTable, TextBody,
};
use ed_pptx::PptxFile;
use ed_slides::reuse::SlidePlace;
use gpui::{Context, EventEmitter};

use super::{SlidesView, TakeSlides};
use crate::copied;

/// The endings of the files; what is in them cannot tell the two apart.
pub(super) const SHAPES: &str = "shapes.pptx";
pub(super) const SLIDE: &str = "slide.pptx";

/// Asks for a file with a slide, or with some shapes of it, for other windows
/// and presentations. Only who knows the file of this one can write it.
#[derive(Clone)]
pub struct LeaveSlide {
    pub mark: String,
    pub ending: &'static str,
    pub pres: Arc<Presentation>,
    pub slide: SlideId,
    /// All of them when there are none.
    pub shapes: Vec<ShapeId>,
}

impl EventEmitter<LeaveSlide> for SlidesView {}

impl LeaveSlide {
    pub fn write(&self, base: Option<&PptxFile>) -> Option<Vec<u8>> {
        let mut pres = (*self.pres).clone();
        for id in pres.slide_ids().to_vec() {
            if id != self.slide {
                pres.apply(&SlideOp::DeleteSlide { id }).ok()?;
            }
        }
        let slide = self.slide;
        let all = &pres.slide(slide)?.shapes;
        let chosen = |s: &&Shape| self.shapes.iter().any(|id| s.id == *id || holds(s, *id));
        let others = all.iter().filter(|s| !self.shapes.is_empty() && !chosen(s));
        let others: Vec<ShapeId> = others.map(|s| s.id).collect();
        for shape in others {
            pres.apply(&SlideOp::DeleteShape { slide, shape }).ok()?;
        }
        match base {
            Some(base) => base.save(&pres).ok(),
            None => ed_pptx::save_new(&pres).ok(),
        }
    }
}

fn holds(s: &Shape, id: ShapeId) -> bool {
    let mut found = false;
    s.visit(&mut |s| found |= s.id == id);
    found
}

fn clean_text(t: &mut TextBody) {
    for p in &mut t.paragraphs {
        p.format.origin = None;
        p.end.origin = None;
        p.text.spans.iter_mut().for_each(|s| s.format.origin = None);
        p.text.normalize();
    }
}

fn clean_table(t: &mut SlideTable) {
    for c in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
        c.origin = None;
        clean_text(&mut c.text);
    }
}

/// Takes out what points into the file it is from. False for what is nothing
/// without that file, such as a video.
fn cleaned(s: &mut Shape) -> bool {
    let mut fine = true;
    s.visit_mut(&mut |s| {
        let chart = s.chart.is_some();
        if !chart {
            s.origin = None;
        }
        s.placeholder = None;
        if s.link
            .as_ref()
            .is_some_and(|l| matches!(l.target, LinkTarget::Slide(_)))
        {
            s.link = None;
        }
        match &mut s.kind {
            ShapeKind::Auto(a) => a.text.iter_mut().for_each(clean_text),
            ShapeKind::Table(t) => clean_table(t),
            ShapeKind::Picture(p) => fine &= p.clip.is_none(),
            ShapeKind::Opaque(o) => match s.group.is_some() {
                true => o.raw = "".into(),
                false => fine &= chart,
            },
        }
    });
    fine
}

/// The shapes of a file that [`LeaveSlide`] wrote, with the pictures they use.
/// `None` when some of them cannot go anywhere else.
fn shapes_of(bytes: &[u8]) -> Option<(Presentation, Vec<Shape>)> {
    let (pres, _) = ed_pptx::open(bytes).ok()?;
    let slide = *pres.slide_ids().first()?;
    let mut out = Vec::new();
    for s in &pres.slide(slide)?.shapes {
        let mut shape = pres.apart(slide, s.id)?;
        shape.transform = pres.placed_transform(slide, s.id);
        if !cleaned(&mut shape) {
            return None;
        }
        out.push(shape);
    }
    (!out.is_empty()).then_some((pres, out))
}

impl SlidesView {
    /// Gives others the slide, or shapes on it.
    pub(super) fn leave(&self, mark: String, shapes: Vec<ShapeId>, cx: &mut Context<Self>) {
        let Some(slide) = self.editor.current_slide() else {
            return;
        };
        if ed_ui::clipboard::is_private() {
            return;
        }
        cx.emit(LeaveSlide {
            mark,
            ending: if shapes.is_empty() { SLIDE } else { SHAPES },
            pres: Arc::new(self.editor.presentation().clone()),
            slide,
            shapes,
        });
    }

    /// Pastes shapes of another presentation. False when there are none.
    pub(super) fn shapes_from_file(&mut self, there: &ed_ui::clipboard::Copied) -> bool {
        let bytes = copied::left(there, SHAPES);
        let Some((theirs, mut shapes)) = bytes.and_then(|b| shapes_of(&b)) else {
            return false;
        };
        for s in &mut shapes {
            let keys: BTreeSet<String> = s.media().into_iter().map(str::to_string).collect();
            let mut names = BTreeMap::new();
            for key in keys {
                let Some(m) = theirs.media.get(&key) else {
                    return false;
                };
                let own = self.editor.presentation().media.iter();
                let own = own.filter(|o| o.1 == m).map(|o| o.0.clone()).next();
                let new = own.or_else(|| self.editor.add_media(m.bytes.to_vec(), "").ok());
                let Some(new) = new else { return false };
                names.insert(key, new);
            }
            rename(s, &names);
        }
        self.editor.paste_shapes(&shapes).is_ok()
    }

    /// Asks for a slide of another presentation, in the design of this one.
    pub(super) fn slide_from_file(
        &mut self,
        there: &ed_ui::clipboard::Copied,
        keep_design: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(bytes) = copied::left(there, SLIDE) else {
            return false;
        };
        cx.emit(TakeSlides {
            name: "the copy".into(),
            file: Arc::new(bytes),
            which: vec![0],
            keep_design,
            place: SlidePlace::Here,
        });
        true
    }
}

fn rename(s: &mut Shape, names: &BTreeMap<String, String>) {
    s.visit_mut(&mut |s| {
        if let ShapeKind::Picture(p) = &mut s.kind
            && let Some(new) = names.get(&p.media)
        {
            p.media.clone_from(new);
        }
        if let Some(FillDetail::Picture(p)) = &mut s.fill_detail
            && let Some(new) = names.get(&p.media)
        {
            p.media.clone_from(new);
        }
    });
}

#[cfg(test)]
#[path = "carry_tests.rs"]
mod tests;
