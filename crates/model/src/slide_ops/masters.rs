//! Changing the layout of a slide, and putting its placeholders back in
//! their places.

use super::SlideOp;
use crate::doc::CharFormat;
use crate::slides::*;

/// A placeholder of a layout, for a slide's shape to take.
struct Slot {
    name: String,
    placeholder: Placeholder,
    /// Its place on the layout, else on the master.
    place: Option<Transform>,
}

fn is_empty(s: &Shape) -> bool {
    let ShapeKind::Auto(a) = &s.kind else {
        return false;
    };
    let empty = |t: &TextBody| {
        let mut all = t.paragraphs.iter();
        all.all(|p| p.text.is_empty())
    };
    a.text.as_ref().is_none_or(empty)
}

/// Whether what `s` holds may be in a placeholder of this kind.
fn fits(slot: &PlaceholderKind, s: &Shape) -> bool {
    use PlaceholderKind::*;
    let Some(own) = s.placeholder.as_ref().map(|p| &p.kind) else {
        return false;
    };
    if own == slot {
        return true;
    }
    if own.is_footer() || own.master_kind() != slot.master_kind() {
        return false;
    }
    match (&s.kind, slot) {
        (_, Title | CenteredTitle | Object) => true,
        (ShapeKind::Auto(_), Subtitle | Body) => true,
        (ShapeKind::Picture(_), Picture | ClipArt) => true,
        (ShapeKind::Table(_), Table) => true,
        (ShapeKind::Opaque(o), Chart) => o.kind == "chart",
        (ShapeKind::Opaque(o), Diagram) => o.kind == "diagram",
        _ => false,
    }
}

/// Pairs of `a` things with `b` places that keep the order of both and are
/// worth the most together; `None` is a pair that cannot be.
fn in_order(
    a: usize,
    b: usize,
    worth: impl Fn(usize, usize) -> Option<u32>,
) -> Vec<(usize, usize)> {
    // The best for what is left from `i` and `n` on.
    let mut best = vec![vec![0; b + 1]; a + 1];
    for i in (0..a).rev() {
        for n in (0..b).rev() {
            let pair = worth(i, n).map_or(0, |w| w + best[i + 1][n + 1]);
            best[i][n] = pair.max(best[i + 1][n]).max(best[i][n + 1]);
        }
    }
    let (mut i, mut n, mut pairs) = (0, 0, Vec::new());
    while i < a && n < b {
        if worth(i, n).is_some_and(|w| w + best[i + 1][n + 1] == best[i][n]) {
            pairs.push((i, n));
            (i, n) = (i + 1, n + 1);
        } else if best[i][n + 1] == best[i][n] {
            n += 1;
        } else {
            i += 1;
        }
    }
    pairs
}

/// The largest place of this shape's proportions in the middle of `slot`.
fn fitted(old: &Transform, slot: &Transform) -> Transform {
    let (w, h) = (old.width.max(1) as f64, old.height.max(1) as f64);
    let scale = (slot.width as f64 / w).min(slot.height as f64 / h);
    let (width, height) = ((w * scale) as i64, (h * scale) as i64);
    Transform {
        x: slot.x + (slot.width - width) / 2,
        y: slot.y + (slot.height - height) / 2,
        width,
        height,
        ..*old
    }
}

/// Puts a shape in the place of its placeholder.
fn settle(s: &mut Shape, slot: &Slot, old: Option<Transform>) {
    s.transform = match (&s.kind, slot.place, old) {
        // It takes the place from the layout, also when that changes.
        (ShapeKind::Auto(_), ..) => None,
        (ShapeKind::Picture(_), Some(to), Some(old)) => Some(fitted(&old, &to)),
        // A table is as high as its rows.
        (ShapeKind::Table(_), Some(to), Some(old)) => Some(Transform {
            x: to.x,
            y: to.y,
            ..old
        }),
        (_, Some(to), _) => Some(to),
        (_, None, old) => old,
    };
}

/// Takes the formatting given by hand off the text. Links and the levels of
/// lists stay: they say something.
fn plain(text: &mut TextBody) {
    let bare = |f: &CharFormat| CharFormat {
        link: f.link.clone(),
        origin: f.origin.clone(),
        ..CharFormat::default()
    };
    text.props = BodyProps::default();
    text.list_style = ListStyle::default();
    for p in &mut text.paragraphs {
        p.format = SlideParaFormat {
            level: p.format.level,
            origin: p.format.origin.clone(),
            ..SlideParaFormat::default()
        };
        p.end = bare(&p.end);
        for s in &mut p.text.spans {
            s.format = bare(&s.format);
        }
        p.text.normalize();
    }
}

impl Presentation {
    fn slots(&self, layout: LayoutId) -> Result<Vec<Slot>, SlideError> {
        let l = self
            .layouts
            .get(&layout)
            .ok_or(SlideError::NoLayout(layout))?;
        let master = self.masters.get(&l.master);
        let slot = |s: &Shape| {
            let placeholder = s.placeholder.clone()?;
            let above = || self.master_placeholder(master?, &placeholder)?.transform;
            Some(Slot {
                name: s.name.clone(),
                place: s.transform.or_else(above),
                placeholder,
            })
        };
        let mut all: Vec<Slot> = l.shapes.iter().filter_map(slot).collect();
        all.sort_by_key(|s| s.placeholder.index);
        Ok(all)
    }

    fn empty_placeholder(&mut self, slot: &Slot) -> Shape {
        let kind = ShapeKind::Auto(AutoShape {
            geometry: Geometry::Rect,
            text: Some(TextBody::default()),
            text_box: false,
            connector: false,
        });
        let mut s = Shape::new(self.new_shape_id(), &slot.name, kind);
        s.placeholder = Some(slot.placeholder.clone());
        s
    }

    /// The one operation that gives a slide these shapes, which are those it
    /// has in their order without some, with some changed, and new ones.
    fn shapes_op(&self, slide: SlideId, new: Vec<Shape>) -> Result<Option<SlideOp>, SlideError> {
        let old = &self.slide(slide).ok_or(SlideError::NoSlide(slide))?.shapes;
        let same = |s: &Shape| new.iter().find(|n| n.id == s.id) == Some(s);
        let remove: Vec<ShapeId> = old.iter().filter(|s| !same(s)).map(|s| s.id).collect();
        let changed = |s: &Shape| old.iter().find(|o| o.id == s.id) != Some(s);
        let insert: Vec<(usize, Shape)> = new
            .iter()
            .enumerate()
            .filter(|(_, s)| changed(s))
            .map(|(i, s)| (i, s.clone()))
            .collect();
        let op = SlideOp::ReplaceShapes {
            slide,
            remove: remove.clone(),
            insert: insert.clone(),
        };
        Ok((!remove.is_empty() || !insert.is_empty()).then_some(op))
    }

    /// Gives a slide another layout, or the same once more. What the
    /// placeholders hold goes to the new places in the same order; empty ones
    /// go away, and content without a place stays where it is.
    pub fn layout_ops(
        &mut self,
        slide: SlideId,
        layout: LayoutId,
    ) -> Result<Vec<SlideOp>, SlideError> {
        let slots = self.slots(layout)?;
        let s = self.slide(slide).ok_or(SlideError::NoSlide(slide))?;
        let same_layout = s.layout == layout;
        let mut shapes = s.shapes.clone();
        let mut order: Vec<usize> = (0..shapes.len())
            .filter(|i| shapes[*i].placeholder.is_some())
            .collect();
        order.sort_by_key(|i| shapes[*i].placeholder.as_ref().map(|p| p.index));
        let mut taken: Vec<Option<usize>> = vec![None; slots.len()];
        let itself = |slot: &Slot, s: &Shape| s.placeholder.as_ref() == Some(&slot.placeholder);
        let empty: Vec<usize> = order
            .iter()
            .copied()
            .filter(|i| is_empty(&shapes[*i]))
            .collect();
        let full: Vec<usize> = order
            .iter()
            .copied()
            .filter(|i| !is_empty(&shapes[*i]))
            .collect();
        let claim =
            |taken: &mut [Option<usize>], who: &[usize], test: &dyn Fn(&Slot, &Shape) -> bool| {
                for &i in who {
                    let free = |n: &usize| taken[*n].is_none() && test(&slots[*n], &shapes[i]);
                    let place = (0..slots.len()).find(free);
                    if let Some(n) = place.filter(|_| !taken.contains(&Some(i))) {
                        taken[n] = Some(i);
                    }
                }
            };
        // In another layout, equal numbers mean nothing.
        if same_layout {
            claim(&mut taken, &full, &itself);
        }
        // Titles, dates and numbers know their place by their kind.
        claim(&mut taken, &full, &|slot, s| {
            slot.placeholder.kind.master_kind() != PlaceholderKind::Body
                && fits(&slot.placeholder.kind, s)
        });
        let body = |k: &PlaceholderKind| k.master_kind() == PlaceholderKind::Body;
        let content: Vec<usize> = full
            .iter()
            .copied()
            .filter(|i| !taken.contains(&Some(*i)))
            .filter(|i| {
                shapes[*i]
                    .placeholder
                    .as_ref()
                    .is_some_and(|p| body(&p.kind))
            })
            .collect();
        let free: Vec<usize> = (0..slots.len())
            .filter(|n| taken[*n].is_none() && body(&slots[*n].placeholder.kind))
            .collect();
        for (i, n) in in_order(content.len(), free.len(), |i, n| {
            let (s, slot) = (&shapes[content[i]], &slots[free[n]].placeholder.kind);
            let alike = s.placeholder.as_ref().is_some_and(|p| p.kind == *slot);
            fits(slot, s).then_some(100 + u32::from(alike))
        }) {
            taken[free[n]] = Some(content[i]);
        }
        claim(&mut taken, &empty, &itself);
        let used: Vec<u32> = slots.iter().map(|s| s.placeholder.index).collect();
        let mut next = shapes
            .iter()
            .filter_map(|s| Some(s.placeholder.as_ref()?.index))
            .chain(used.iter().copied())
            .max()
            .map_or(1, |n| n.saturating_add(1));
        let mut gone = Vec::new();
        for &i in &order {
            let place = self.shape_transform(slide, shapes[i].id);
            let slot = taken.iter().position(|t| *t == Some(i));
            let empty = is_empty(&shapes[i]);
            let x = &mut shapes[i];
            let Some(p) = &mut x.placeholder else {
                continue;
            };
            if let Some(n) = slot {
                *p = slots[n].placeholder.clone();
                settle(x, &slots[n], place);
            } else if p.kind.is_footer() || empty {
                gone.push(i);
            } else {
                if used.contains(&p.index) {
                    p.index = next;
                    next = next.saturating_add(1);
                }
                x.transform = place;
            }
        }
        let mut n = 0;
        shapes.retain(|_| {
            n += 1;
            !gone.contains(&(n - 1))
        });
        for (slot, t) in slots.iter().zip(&taken) {
            if t.is_none() && !slot.placeholder.kind.is_footer() {
                shapes.push(self.empty_placeholder(slot));
            }
        }
        let mut ops = Vec::new();
        if !same_layout {
            ops.push(SlideOp::SetLayout { slide, layout });
        }
        ops.extend(self.shapes_op(slide, shapes)?);
        Ok(ops)
    }

    /// Puts a slide's placeholders back in the layout's places with the
    /// layout's look, and brings back those deleted.
    pub fn reset_ops(&mut self, slide: SlideId) -> Result<Vec<SlideOp>, SlideError> {
        let s = self.slide(slide).ok_or(SlideError::NoSlide(slide))?;
        let slots = self.slots(s.layout)?;
        let mut shapes = s.shapes.clone();
        let mut there = vec![false; slots.len()];
        for x in &mut shapes {
            let Some(p) = &x.placeholder else { continue };
            let Some(n) = slots.iter().position(|s| s.placeholder == *p) else {
                continue;
            };
            there[n] = true;
            let place = self.shape_transform(slide, x.id).map(|t| Transform {
                rotation: 0,
                flip_h: false,
                flip_v: false,
                ..t
            });
            settle(x, &slots[n], place);
            if let ShapeKind::Auto(a) = &mut x.kind {
                a.geometry = Geometry::Rect;
                if let Some(t) = &mut a.text {
                    plain(t);
                }
                x.form = Form::default();
                x.fill = None;
                x.fill_detail = None;
                x.outline = None;
                x.shadow = None;
            }
        }
        for (slot, there) in slots.iter().zip(there) {
            if !there && !slot.placeholder.kind.is_footer() {
                shapes.push(self.empty_placeholder(slot));
            }
        }
        Ok(self.shapes_op(slide, shapes)?.into_iter().collect())
    }
}

#[cfg(test)]
#[path = "masters_tests.rs"]
mod tests;
