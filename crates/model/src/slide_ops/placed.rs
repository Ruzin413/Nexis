//! Where a suggested slide goes when others were added, moved or refused
//! meanwhile: after the same slides, known by their ids, not by number.

use super::{SlideOp, SlideTarget, SlideValue};
use crate::slides::Presentation;
use crate::suggest::Proposed;

impl Presentation {
    /// Whether an operation would do harm when `target` is no longer as it
    /// was. A slide finds its place in any order, and a design changes no
    /// content of slides.
    pub fn minds(op: &SlideOp, target: &SlideTarget) -> bool {
        match op {
            SlideOp::InsertSlide { .. } | SlideOp::DeleteSlide { .. } => {
                *target != SlideTarget::Order
            }
            SlideOp::SetPages(_) | SlideOp::SetTheme { .. } => false,
            _ => true,
        }
    }

    /// The operation as it has to be here and now.
    pub fn placed(&self, p: &Proposed<Presentation>) -> SlideOp {
        let SlideOp::InsertSlide { id, slide, .. } = &p.op else {
            return p.op.clone();
        };
        let change = p.changes.iter().find(|c| c.target == SlideTarget::Order);
        let Some(change) = change else {
            return p.op.clone();
        };
        if let SlideValue::Order(then, _) = &change.old
            && then == self.slide_ids()
        {
            return p.op.clone();
        }
        let SlideValue::Order(order, _) = &change.new else {
            return p.op.clone();
        };
        let at = order.iter().position(|x| x == id).unwrap_or(0);
        let before = order[..at].iter().rev();
        let after = order.iter().skip(at + 1);
        let index = match before.filter_map(|x| self.slide_index(*x)).next() {
            Some(i) => i + 1,
            None if at == 0 => 0,
            None => {
                let next = after.filter_map(|x| self.slide_index(*x)).next();
                next.unwrap_or(self.slide_ids().len())
            }
        };
        SlideOp::InsertSlide {
            index,
            section: self.section_for_insert(index),
            id: *id,
            slide: slide.clone(),
        }
    }
}
