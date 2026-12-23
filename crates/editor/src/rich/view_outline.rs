//! The document as an outline: every paragraph stands as far in as its
//! heading is deep, and what is under a heading can be folded away. What is
//! folded has no height and is not laid out.

use std::collections::{HashMap, HashSet};

use ed_model::doc::{BlockId, Container, Pos, Style};
use ed_model::doc_ops::DocOp;
use ed_render::{Color, Item as Drawn, Point, Rect};
use ed_text::Shaper;

use super::core::Core;
use super::paint::Layers;
use super::view_kinds::PageView;
use super::{DocEditor, Selection};

/// Pixels a level stands further in than the one above it.
const STEP: f32 = 28.0;
/// Room for the marks left of the text.
const MARKS: f32 = 22.0;
/// Side of the box with the plus or minus.
const BOX: f32 = 11.0;
const INK: Color = Color(0x7A7F87FF);
const NORMAL: &str = "Normal";

/// The headings of the body in order, and what is folded away.
#[derive(Clone, Debug, Default)]
pub(crate) struct Outline {
    heads: Vec<(BlockId, u8)>,
    levels: HashMap<BlockId, u8>,
    /// Blocks of the body.
    hidden: HashSet<BlockId>,
    /// The headings have to be read again.
    stale: bool,
}

impl<S: Shaper> Core<S> {
    pub(crate) fn in_outline(&self) -> bool {
        self.view.kind == PageView::Outline
    }

    /// Whether the body's block `id` is folded away.
    pub(crate) fn is_folded(&self, id: BlockId) -> bool {
        self.in_outline() && self.outline.hidden.contains(&id)
    }

    /// The same for any paragraph.
    pub(crate) fn is_in_folded(&self, id: BlockId) -> bool {
        self.in_outline()
            && !self.outline.hidden.is_empty()
            && self.owner.get(&id).is_some_and(|o| self.is_folded(o.0))
    }

    /// Notes that `op` may have changed the headings.
    pub(crate) fn note_outline(&mut self, op: &DocOp) {
        if !self.in_outline() {
            return;
        }
        let o = &mut self.outline;
        o.stale |= match op {
            DocOp::InsertText { .. }
            | DocOp::DeleteText { .. }
            | DocOp::FormatText { .. }
            | DocOp::SetSpans { .. } => false,
            DocOp::Split { at, .. } => o.levels.contains_key(&at.block),
            DocOp::Join { first } => o.levels.contains_key(first),
            _ => true,
        };
    }

    /// Reads the headings again if they may have changed.
    pub(crate) fn refresh_outline(&mut self) {
        if !std::mem::take(&mut self.outline.stale) {
            return;
        }
        let heads = self.doc.headings();
        let heads: Vec<_> = heads.iter().map(|h| (h.block, h.level)).collect();
        if heads != self.outline.heads {
            self.outline.levels = heads.iter().copied().collect();
            self.outline.heads = heads;
            self.sheets_rev += 1;
        }
    }

    /// Place among the headings of the last one at or above item `i`.
    fn head_above(&self, i: usize) -> Option<usize> {
        let mut gone = false;
        let heads = &self.outline.heads;
        let k = heads.partition_point(|h| {
            let at = self.item_of(h.0);
            gone |= at.is_none();
            at.is_some_and(|at| at <= i)
        });
        if !gone {
            return k.checked_sub(1);
        }
        // One was deleted a moment ago.
        heads
            .iter()
            .rposition(|h| self.item_of(h.0).is_some_and(|at| at <= i))
    }

    /// How deep paragraph `id` stands in the outline, from 0.
    pub(crate) fn outline_depth(&self, id: BlockId) -> Option<u8> {
        if !self.in_outline() || self.story != Container::Body {
            return None;
        }
        if let Some(level) = self.outline.levels.get(&id) {
            return Some(level - 1);
        }
        let above = self.item_of(id).and_then(|i| self.head_above(i));
        Some(above.map_or(0, |k| self.outline.heads[k].1))
    }

    /// Where the text of a paragraph `depth` deep begins, from the column's
    /// left.
    pub(crate) fn outline_left(depth: u8) -> f32 {
        MARKS + f32::from(depth) * STEP
    }

    /// The items under the heading at place `k`, without itself.
    fn under_head(&self, k: usize) -> std::ops::Range<usize> {
        let heads = &self.outline.heads;
        let Some(first) = self.item_of(heads[k].0) else {
            return 0..0;
        };
        let next = heads[k + 1..].iter().find(|h| h.1 <= heads[k].1);
        let end = next.and_then(|h| self.item_of(h.0));
        first + 1..end.unwrap_or(self.items.len())
    }

    /// Folds or unfolds items; the text gets or loses its height.
    fn fold_items(&mut self, items: std::ops::Range<usize>, fold: bool) {
        for i in items {
            let id = self.items[i].id;
            let changed = match fold {
                true => self.outline.hidden.insert(id),
                false => self.outline.hidden.remove(&id),
            };
            if !changed {
                continue;
            }
            let height = if fold { 0.0 } else { self.estimate(id) };
            self.heights.set(i, height);
            let item = &mut self.items[i];
            (item.geom, item.placed, item.flowed_at) = (None, None, None);
        }
    }

    /// Has all of the body laid out again as an outline or not as one. Only
    /// what is folded away has no height.
    pub(crate) fn lay_out_folded(&mut self) {
        for i in 0..self.items.len() {
            let id = self.items[i].id;
            self.layouts.remove(&id);
            let item = &mut self.items[i];
            (item.geom, item.placed, item.flowed_at) = (None, None, None);
            if self.is_folded(id) {
                self.heights.set(i, 0.0);
            } else if self.heights.get(i) == 0.0 {
                let height = self.estimate(id);
                self.heights.set(i, height);
            }
        }
    }

    /// Unfolds what hides `block`: undo, a search or a link led there.
    pub(crate) fn unfold_for(&mut self, block: BlockId) {
        if !self.is_in_folded(block) {
            return;
        }
        let Some(i) = self.item_of(block) else { return };
        let Some(mut k) = self.head_above(i) else {
            return self.fold_items(0..i + 1, false);
        };
        let mut level = u8::MAX;
        let mut nearest = true;
        loop {
            let head = self.outline.heads[k];
            if head.1 < level {
                level = head.1;
                let at = self.item_of(head.0).unwrap_or(0);
                // Of the nearest heading its text, of those above it only
                // themselves.
                let end = match nearest {
                    true => {
                        let under = self.under_head(k).end;
                        let next = self.outline.heads.get(k + 1);
                        let next = next.and_then(|h| self.item_of(h.0));
                        next.unwrap_or(under).min(under)
                    }
                    false => at + 1,
                };
                nearest = false;
                self.fold_items(at..end.max(at + 1), false);
            }
            if level == 1 || k == 0 {
                break;
            }
            k -= 1;
        }
    }

    /// Whether something under the heading at item `i` is folded away; `None`
    /// when there is nothing under it.
    fn folded_under(&self, i: usize) -> Option<bool> {
        let id = self.items[i].id;
        self.outline.levels.get(&id)?;
        let k = self.head_above(i)?;
        let under = self.under_head(k);
        if under.is_empty() {
            return None;
        }
        // Next to the heading: a lower heading may be folded for itself.
        Some(self.is_folded(self.items[under.start].id))
    }

    /// The mark left of item `i`: a plus or minus at a heading with
    /// something under it, a dot at text.
    pub(crate) fn paint_outline_mark(&self, i: usize, top: f32, out: &mut Layers) {
        let id = self.items[i].id;
        let Some(depth) = self.outline_depth(id) else {
            return;
        };
        let Some(line) = self.layouts.get(&id).and_then(|l| l.lines.first()) else {
            return;
        };
        let y = top + line.top + line.height / 2.0;
        let x = self.sheet(i).left + Self::outline_left(depth) - MARKS;
        let head = self.outline.levels.contains_key(&id);
        let rect = |x: f32, y: f32, w: f32, h: f32| Drawn::Rect {
            rect: Rect::new(x, y, w, h),
            color: INK,
        };
        let Some(folded) = self.folded_under(i) else {
            let side = if head { 6.0 } else { 3.0 };
            let at = (x + (BOX - side) / 2.0, y - side / 2.0);
            return out.text.push(rect(at.0, at.1, side, side));
        };
        let (l, t) = (x.round(), (y - BOX / 2.0).round());
        out.text.push(rect(l, t, BOX, 1.0));
        out.text.push(rect(l, t + BOX - 1.0, BOX, 1.0));
        out.text.push(rect(l, t, 1.0, BOX));
        out.text.push(rect(l + BOX - 1.0, t, 1.0, BOX));
        let middle = (BOX - 1.0) / 2.0;
        out.text.push(rect(l + 3.0, t + middle, BOX - 6.0, 1.0));
        if folded {
            out.text.push(rect(l + middle, t + 3.0, 1.0, BOX - 6.0));
        }
    }

    /// The item whose plus or minus is at `at` in the view.
    fn outline_mark_at(&self, at: Point) -> Option<usize> {
        if !self.in_outline() || self.story != Container::Body {
            return None;
        }
        let y = self.view_top() + f64::from(at.y) - self.base();
        let i = self.heights.find(y.max(0.0));
        let id = self.items.get(i)?.id;
        let depth = self.outline_depth(id)?;
        let x = at.x - self.sheet(i).left - Self::outline_left(depth) + MARKS;
        let hit = (-4.0..BOX + 4.0).contains(&x);
        (hit && self.folded_under(i).is_some()).then_some(i)
    }

    /// The style for a level of the outline, and what makes it if it is not
    /// there. No level is normal text.
    fn level_style(&self, level: Option<u8>) -> Option<(String, Option<DocOp>)> {
        let Some(level) = level else {
            let normal = self.doc.style_named(NORMAL)?;
            return Some((normal.id.clone(), None));
        };
        let known = self.doc.styles.iter();
        let mut known = known.filter(|(_, s)| s.heading() == Some(level));
        if let Some((id, _)) = known.next() {
            return Some((id.clone(), None));
        }
        let style = self.doc.builtin_style(&format!("heading {level}"))?;
        let id = style.id.clone();
        let make = DocOp::SetStyle {
            id: id.clone(),
            style: Some(Style {
                in_gallery: true,
                ..style
            }),
        };
        Some((id, Some(make)))
    }

    /// The items of the selection with what is folded away under the last.
    fn moved_items(&self) -> Option<(usize, usize)> {
        let (a, b) = self.ordered();
        let (first, mut last) = (self.item_of(a.block)?, self.item_of(b.block)?);
        if b.offset == 0 && last > first {
            last -= 1;
        }
        while last + 1 < self.items.len() && self.is_folded(self.items[last + 1].id) {
            last += 1;
        }
        Some((first, last))
    }
}

impl<S: Shaper> DocEditor<S> {
    /// The level of the paragraph at the caret: `None` for text.
    pub fn outline_level(&self) -> Option<u8> {
        let p = self.core.doc.paragraph(self.core.sel.head.block)?;
        self.core.doc.outline_level(&p.format)
    }

    /// Makes the selected paragraphs headings of a level, or text.
    pub fn set_outline_level(&mut self, level: Option<u8>) -> bool {
        let Some((id, make)) = self.core.level_style(level.map(|l| l.clamp(1, 9))) else {
            return false;
        };
        let new = self.core.restyle(&id);
        let mut ops: Vec<DocOp> = make.into_iter().collect();
        ops.extend(self.core.track_formats(new));
        self.apply_ops("Outline level", ops).is_ok()
    }

    /// One level up or down. Text becomes a heading like the one above it,
    /// and a heading takes along what is folded away under it.
    pub fn shift_outline(&mut self, deeper: bool) -> bool {
        self.core.sync();
        let block = self.core.sel.head.block;
        let level = self.outline_level();
        let here = self.core.item_of(block);
        let folded = here.and_then(|i| self.core.folded_under(i)) == Some(true);
        match level {
            Some(_) if folded && !self.has_selection() => self.shift_chapter(block, deeper),
            Some(l) if deeper => l < 9 && self.set_outline_level(Some(l + 1)),
            Some(l) => l > 1 && self.set_outline_level(Some(l - 1)),
            None if deeper => false,
            None => {
                let above = here.and_then(|i| self.core.head_above(i));
                let level = above.map_or(1, |k| self.core.outline.heads[k].1);
                self.set_outline_level(Some(level))
            }
        }
    }

    /// Moves the selected paragraphs, with what is folded away under them,
    /// above the one before or below the one after.
    pub fn move_paragraphs(&mut self, down: bool) -> bool {
        self.close_header();
        self.core.sync();
        let c = &self.core;
        let Some((first, last)) = c.moved_items() else {
            return false;
        };
        let to = match down {
            true => {
                let mut next = last + 1;
                if next >= c.items.len() {
                    return false;
                }
                while next + 1 < c.items.len() && c.is_folded(c.items[next + 1].id) {
                    next += 1;
                }
                Some(c.items[next].id)
            }
            false => {
                let Some(mut before) = first.checked_sub(1) else {
                    return false;
                };
                while before > 0 && c.is_folded(c.items[before].id) {
                    before -= 1;
                }
                before.checked_sub(1).map(|i| c.items[i].id)
            }
        };
        let op = DocOp::MoveBlocks {
            first: c.items[first].id,
            count: last - first + 1,
            parent: Container::Body,
            after: to,
        };
        self.apply_ops("Move paragraphs", vec![op]).is_ok()
    }

    /// Whether what is under the caret's heading is folded away; `None`
    /// where there is nothing to fold.
    pub fn outline_folded(&self) -> Option<bool> {
        if !self.core.in_outline() {
            return None;
        }
        let i = self.core.item_of(self.core.sel.head.block)?;
        self.core.folded_under(i)
    }

    /// Folds away all that is under the caret's heading, or shows it.
    pub fn fold_outline(&mut self, fold: bool) {
        self.core.sync();
        let Some(i) = self.core.item_of(self.core.sel.head.block) else {
            return;
        };
        if let Some(k) = self.core.head_above(i) {
            self.fold_under(k, fold);
        }
    }

    fn fold_under(&mut self, k: usize, fold: bool) {
        let under = self.core.under_head(k);
        self.core.fold_items(under, fold);
        self.leave_folded(self.core.outline.heads[k].0);
    }

    /// A caret in what is folded away goes to `head`.
    fn leave_folded(&mut self, head: BlockId) {
        let c = &mut self.core;
        let at = Pos::new(head, 0);
        if c.is_in_folded(c.sel.head.block) || c.is_in_folded(c.sel.anchor.block) {
            c.sel = Selection {
                anchor: at,
                head: at,
            };
        }
        c.settle();
    }

    /// Shows the headings down to a level only, or everything.
    pub fn show_outline_levels(&mut self, most: Option<u8>) {
        self.core.sync();
        let c = &mut self.core;
        let highest = c.outline.heads.iter().map(|h| h.1).min();
        // Nothing would be left.
        let most = most.map(|m| m.max(highest.unwrap_or(u8::MAX)));
        let shown = |c: &Core<S>, i: usize| match most {
            None => true,
            Some(m) => {
                let level = c.outline.levels.get(&c.items[i].id);
                highest.is_none() || level.is_some_and(|l| *l <= m)
            }
        };
        for i in 0..c.items.len() {
            let fold = !shown(c, i);
            c.fold_items(i..i + 1, fold);
        }
        let here = c.item_of(c.sel.head.block);
        let mut k = here.and_then(|i| c.head_above(i)).unwrap_or(0);
        while k > 0 && c.is_folded(c.outline.heads[k].0) {
            k -= 1;
        }
        let head = c.outline.heads.get(k).map(|h| h.0);
        let first = head.unwrap_or(c.items[0].id);
        self.leave_folded(first);
        self.core.reveal();
    }

    /// A press on the plus or minus of a heading; `false` elsewhere.
    pub fn press_outline(&mut self, at: Point) -> bool {
        self.core.settle();
        let Some(i) = self.core.outline_mark_at(at) else {
            return false;
        };
        let fold = self.core.folded_under(i) == Some(false);
        if let Some(k) = self.core.head_above(i) {
            self.fold_under(k, fold);
        }
        true
    }

    /// Begins or ends the outline: everything is laid out in the other way.
    pub(crate) fn outline_changed(&mut self) {
        let c = &mut self.core;
        c.outline.hidden.clear();
        c.outline.stale = true;
        c.refresh_outline();
        c.lay_out_folded();
    }
}

#[cfg(test)]
mod tests {
    use ed_model::doc::{Block, Doc, ParaFormat, Paragraph};
    use ed_text::FakeShaper;

    use super::*;

    const BOOK: [(u8, &str); 8] = [
        (0, "before"),
        (1, "One"),
        (0, "a"),
        (2, "One and one"),
        (0, "b"),
        (0, "c"),
        (1, "दो"),
        (0, "d"),
    ];

    fn book() -> DocEditor<FakeShaper> {
        let mut doc: Doc = ed_docx::blank();
        for (level, text) in BOOK {
            let format = ParaFormat {
                style: (level > 0).then(|| format!("Heading{level}")),
                ..ParaFormat::default()
            };
            let p = Paragraph::new(text, format);
            doc.append(Container::Body, Block::Paragraph(p)).unwrap();
        }
        let mut e = DocEditor::new(FakeShaper, doc);
        e.set_viewport(400.0);
        e.set_view_width(900.0);
        let none = e.doc().body()[0];
        if e.doc().paragraph(none).is_some_and(|p| p.text.is_empty()) {
            e.delete_forward();
        }
        e.set_page_view(PageView::Outline);
        e
    }

    fn seen(e: &mut DocEditor<FakeShaper>) -> Vec<String> {
        e.lay_out_all();
        let c = &e.core;
        let shown = (0..c.items.len()).filter(|i| c.heights.get(*i) > 0.0);
        shown
            .map(|i| c.para_text(c.items[i].id).to_string())
            .collect()
    }

    fn put(e: &mut DocEditor<FakeShaper>, i: usize) {
        let at = Pos::new(e.doc().body()[i], 0);
        e.select_range(at, at);
    }

    #[test]
    fn paragraphs_stand_as_deep_as_their_heading() {
        let mut e = book();
        let ids = e.doc().body().to_vec();
        let depth: Vec<u8> = ids
            .iter()
            .filter_map(|b| e.core.outline_depth(*b))
            .collect();
        assert_eq!(depth, [0, 0, 1, 1, 2, 2, 0, 1]);
        e.lay_out_all();
        let left = |e: &DocEditor<FakeShaper>, i: usize| e.core.layouts[&ids[i]].lines[0].left;
        assert_eq!(left(&e, 4) - left(&e, 1), 2.0 * STEP);
        // Text under it goes along when a heading changes.
        put(&mut e, 3);
        assert!(e.shift_outline(true));
        assert_eq!(e.outline_level(), Some(3));
        e.lay_out_all();
        assert_eq!(left(&e, 4) - left(&e, 1), 3.0 * STEP);
        e.undo();
        e.lay_out_all();
        assert_eq!(left(&e, 4) - left(&e, 1), 2.0 * STEP);
    }

    #[test]
    fn folding_hides_what_is_under_a_heading() {
        let mut e = book();
        put(&mut e, 4);
        e.fold_outline(true);
        assert_eq!(
            seen(&mut e),
            ["before", "One", "a", "One and one", "दो", "d"]
        );
        // The caret is not left behind.
        assert_eq!(e.core.sel.head.block, e.doc().body()[3]);
        assert_eq!(e.outline_folded(), Some(true));
        e.move_cursor(super::super::Motion::Down, false);
        assert_eq!(e.core.sel.head.block, e.doc().body()[6]);
        e.show_outline_levels(Some(1));
        assert_eq!(seen(&mut e), ["One", "दो"]);
        // What a search finds is shown.
        put(&mut e, 5);
        e.core.reveal();
        assert_eq!(seen(&mut e), ["One", "One and one", "b", "c", "दो"]);
        e.show_outline_levels(None);
        assert_eq!(seen(&mut e).len(), 8);
        e.show_outline_levels(Some(1));
        e.set_page_view(PageView::Print);
        assert_eq!(seen(&mut e).len(), 8);
    }

    #[test]
    fn a_folded_heading_moves_with_what_is_under_it() {
        let mut e = book();
        put(&mut e, 6);
        e.fold_outline(true);
        assert!(e.move_paragraphs(false));
        e.show_outline_levels(None);
        assert_eq!(
            seen(&mut e),
            ["before", "One", "a", "One and one", "b", "दो", "d", "c"]
        );
        e.undo();
        put(&mut e, 7);
        assert!(!e.move_paragraphs(true));
        put(&mut e, 0);
        assert!(!e.move_paragraphs(false));
        assert!(e.move_paragraphs(true));
        assert_eq!(seen(&mut e)[..2], ["One", "before"]);
    }

    #[test]
    fn text_becomes_a_heading_and_text_again() {
        let mut e = book();
        put(&mut e, 5);
        assert!(!e.shift_outline(true));
        assert!(e.shift_outline(false));
        assert_eq!(e.outline_level(), Some(2));
        assert!(e.set_outline_level(None));
        assert_eq!(e.outline_level(), None);
    }
}
