//! What each of several views of one document has of its own: where it is
//! scrolled to and, for windows, what is selected.

use ed_model::doc::BlockId;
use ed_text::Shaper;

use super::core::Core;
use super::{DocEditor, PageBox, Selection};

/// The place of a view that is not the one in the editor's fields.
#[derive(Clone, Debug)]
pub struct ViewPlace {
    /// The first block in view and how far it is scrolled beyond, and where
    /// that block was, should it be gone.
    first: Option<BlockId>,
    off: f64,
    near: usize,
    height: f32,
    sel: Selection,
    upstream: bool,
    goal_x: Option<f32>,
}

impl<S: Shaper> Core<S> {
    pub(super) fn place_now(&self) -> ViewPlace {
        let items = self.body.as_ref().map_or(&self.items, |b| &b.items);
        ViewPlace {
            first: items.get(self.scroll_item).map(|i| i.id),
            off: self.scroll_off,
            near: self.scroll_item,
            height: self.view_height,
            sel: self.sel,
            upstream: self.upstream,
            goal_x: self.goal_x,
        }
    }

    /// Shows what another copy of the same document shows, which may have
    /// blocks that this one has not.
    pub(super) fn go_where(&mut self, other: &Self) {
        let (items, heights) = match &other.body {
            Some(b) => (&b.items, &b.heights),
            None => (&other.items, &other.heights),
        };
        let from = other.scroll_item;
        self.sync();
        self.in_body(|c| {
            let mut rest = items.iter().enumerate().skip(from);
            let known = |(k, it): (usize, &super::core::Item)| Some((k, c.item_of(it.id)?));
            let Some((k, i)) = rest.find_map(known) else {
                c.scroll_item = c.items.len().saturating_sub(1);
                c.scroll_off = 0.0;
                return;
            };
            c.scroll_item = i;
            c.scroll_off = other.scroll_off - (heights.prefix(k) - heights.prefix(from));
        });
        self.settle();
    }

    pub(super) fn scroll_to(&mut self, place: &ViewPlace) {
        self.in_body(|c| {
            let last = c.items.len().saturating_sub(1);
            let first = place.first.and_then(|b| c.item_of(b));
            c.scroll_item = first.unwrap_or(place.near.min(last));
            c.scroll_off = match first {
                Some(_) => place.off,
                None => 0.0,
            };
        });
        self.view_height = place.height;
    }
}

impl<S: Shaper> DocEditor<S> {
    /// Where the view is now, to begin another one with.
    pub fn view_place(&self) -> ViewPlace {
        self.face().place_now()
    }

    /// Goes to the place of another part of the same window, and leaves
    /// that of this one in `place`. Both parts have one selection.
    pub fn swap_scroll(&mut self, place: &mut ViewPlace) {
        self.seen(|e| {
            e.core.sync();
            let now = e.core.place_now();
            e.core.scroll_to(place);
            *place = now;
        });
    }

    /// Goes to the place of another window with a selection of its own, and
    /// leaves that of this one in `place`. An open header is left.
    pub fn swap_window(&mut self, place: &mut ViewPlace) {
        self.end_trial();
        self.close_header();
        self.history.end_merge();
        let to = (place.sel, place.upstream, place.goal_x);
        self.swap_scroll(place);
        let c = &mut self.core;
        (c.sel, c.upstream, c.goal_x) = to;
        (c.pending, c.composition) = (None, None);
        // The other window may have deleted what was selected.
        c.repair_positions();
    }

    /// Shows one page and nothing else, as if the view were as high.
    pub fn stand_at(&mut self, page: &PageBox) {
        self.core.view_height = page.height;
        self.core.scroll_by(page.y - self.core.view_top());
    }

    /// Whether what is drawn next is a further part of the same picture, as
    /// the lower part of a window in two.
    pub fn set_further_part(&mut self, on: bool) {
        self.core.view.further = on;
    }
}

#[cfg(test)]
mod tests {
    use ed_model::doc::Pos;

    use super::super::columns_tests::text;
    use super::*;

    #[test]
    fn two_parts_scroll_apart_and_share_the_selection() {
        let mut e = text(400);
        e.set_viewport(600.0);
        let mut other = e.view_place();
        e.scroll_by(3000.0);
        let at = Pos::new(e.core.items[e.core.scroll_item].id, 0);
        e.select_range(at, at);
        // The caret's line was cut off above: selecting it scrolled a little.
        let (down, seen) = (e.scroll_offset(), e.core.items[e.core.scroll_item].id);
        e.swap_scroll(&mut other);
        assert_eq!(e.scroll_offset(), 0.0);
        assert_eq!(e.core.sel.head, at);
        // Lines that come in the one part do not move the text in the other.
        let first = Pos::new(e.doc().body()[0], 0);
        e.select_range(first, first);
        for _ in 0..5 {
            e.newline();
        }
        e.swap_scroll(&mut other);
        assert_eq!(e.core.items[e.core.scroll_item].id, seen);
        assert!(e.scroll_offset() > down + 20.0);
    }

    #[test]
    fn a_window_keeps_its_selection_and_survives_its_text_being_deleted() {
        let mut e = text(50);
        e.set_viewport(600.0);
        let b = e.doc().body().to_vec();
        e.select_range(Pos::new(b[40], 0), Pos::new(b[40], 1));
        let mut other = e.view_place();
        e.swap_window(&mut other);
        e.select_range(Pos::new(b[3], 0), Pos::new(b[3], 1));
        e.swap_window(&mut other);
        assert_eq!(e.core.sel.anchor, Pos::new(b[40], 0));
        e.select_range(Pos::new(b[2], 0), Pos::new(b[5], 0));
        e.backspace();
        e.swap_window(&mut other);
        assert!(e.doc().paragraph(e.core.sel.head.block).is_some());
        e.insert_text("x", "Typing");
    }
}
