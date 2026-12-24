//! Steps of the caret by a view or a paragraph.

use ed_model::doc::Pos;
use ed_text::Shaper;

use super::core::Core;
use super::{DocEditor, Motion};

/// So much of the view is still seen after a page down.
const KEPT: f32 = 40.0;

impl<S: Shaper> Core<S> {
    /// Moves the caret as far as the view is high; it stays where it is on
    /// the screen.
    fn move_view(&mut self, down: bool) {
        let (x, y, h) = self.caret(self.sel.head, self.upstream);
        let x = self.goal_x.unwrap_or(x);
        let top = self.view_top();
        let step = f64::from((self.view_height - KEPT).max(self.view_height * 0.5));
        self.scroll_by(if down { step } else { -step });
        let moved = self.view_top() - top;
        let all = f64::from(self.view_height);
        // From out of view it goes to the middle of what is seen.
        let at = match (0.0..=all).contains(&(y - top)) {
            true => y + moved,
            false => self.view_top() + all / 2.0,
        };
        // At the ends there is nothing left to scroll.
        let (head, upstream) = match moved.abs() < 1.0 {
            true if down => self.hit(f32::MAX, self.content_height()),
            true => self.hit(f32::MIN, 0.0),
            false => self.hit(x, at + f64::from(h) / 2.0),
        };
        (self.sel.head, self.upstream) = (head, upstream);
        self.goal_x = Some(x);
    }

    /// The start of the next paragraph, or of this one and then the one
    /// before.
    fn para_step(&self, down: bool) -> Pos {
        let head = self.sel.head;
        match down {
            true => match self.next_para(head.block) {
                Some(b) => Pos::new(b, 0),
                None => Pos::new(head.block, self.para_text(head.block).len()),
            },
            false if head.offset > 0 => Pos::new(head.block, 0),
            false => Pos::new(self.prev_para(head.block).unwrap_or(head.block), 0),
        }
    }
}

impl<S: Shaper> DocEditor<S> {
    /// Page Up and Page Down.
    pub fn move_by_view(&mut self, down: bool, extend: bool) {
        if self.follow() {
            let before = self.core.sel;
            self.press(|e| e.move_by_view(down, extend));
            // In a long proposal there is no place to go to.
            if self.core.sel != before {
                return;
            }
            return self.behind(|e| e.move_by_view(down, extend));
        }
        self.leave_equation(down);
        self.history.end_merge();
        self.core.settle();
        self.core.move_view(down);
        self.after_step(extend);
    }

    /// To the start of the next paragraph or the one before.
    pub fn move_by_paragraph(&mut self, down: bool, extend: bool) {
        self.leave_equation(down);
        self.history.end_merge();
        self.core.sel.head = self.core.para_step(down);
        self.core.upstream = false;
        self.core.goal_x = None;
        self.after_step(extend);
    }

    /// Deletes from the caret to the end of the word, or to its start.
    pub fn delete_word(&mut self, forward: bool) {
        if self.in_equation() {
            self.equation_delete(forward);
            return;
        }
        if !self.has_selection() {
            let motion = if forward {
                Motion::WordRight
            } else {
                Motion::WordLeft
            };
            self.move_cursor(motion, true);
        }
        self.history.end_merge();
        if self.has_selection() {
            self.delete_forward();
        }
        self.history.end_merge();
    }

    fn after_step(&mut self, extend: bool) {
        let c = &mut self.core;
        if !extend {
            c.sel.anchor = c.sel.head;
        }
        (c.pending, c.composition) = (None, None);
        c.reveal();
    }
}

#[cfg(test)]
mod tests {
    use super::super::columns_tests::text;
    use super::*;

    #[test]
    fn page_down_and_up_keep_the_caret_where_it_is_on_the_screen() {
        let mut e = text(300);
        e.set_viewport(600.0);
        e.lay_out_all();
        let first = e.doc().body()[0];
        let at = Pos::new(e.doc().body()[5], 2);
        e.select_range(at, at);
        let y = e.caret_box().y;
        e.move_by_view(true, false);
        // Within a line: the text is not at the same place on every page.
        assert!((e.caret_box().y - y).abs() < 60.0);
        assert!(e.scroll_offset() > 400.0);
        assert!(!e.has_selection());
        e.move_by_view(false, false);
        assert!(e.scroll_offset() < 60.0);
        for _ in 0..3 {
            e.move_by_view(false, true);
        }
        assert_eq!(e.core.sel.head, Pos::new(first, 0));
        assert!(e.has_selection());
        for _ in 0..200 {
            e.move_by_view(true, false);
        }
        let last = *e.doc().body().last().unwrap();
        assert_eq!(e.core.sel.head.block, last);
    }

    #[test]
    fn a_word_goes_at_once() {
        let mut e = text(1);
        e.select_all();
        e.insert_text("one दो three", "Typing");
        let id = e.doc().body()[0];
        let said = |e: &super::super::columns_tests::Ed| {
            let id = e.doc().body()[0];
            e.doc().paragraph(id).unwrap().text.text.clone()
        };
        e.delete_word(false);
        assert_eq!(said(&e), "one दो ");
        e.delete_word(false);
        assert_eq!(said(&e), "one ");
        e.undo();
        assert_eq!(said(&e), "one दो ");
        e.select_range(Pos::new(id, 0), Pos::new(id, 0));
        e.delete_word(true);
        assert_eq!(said(&e), "दो ");
    }

    #[test]
    fn paragraph_steps_go_to_their_starts() {
        let mut e = text(4);
        let b = e.doc().body().to_vec();
        let at = Pos::new(b[1], 2);
        e.select_range(at, at);
        e.move_by_paragraph(false, false);
        assert_eq!(e.core.sel.head, Pos::new(b[1], 0));
        e.move_by_paragraph(false, false);
        assert_eq!(e.core.sel.head, Pos::new(b[0], 0));
        e.move_by_paragraph(false, false);
        assert_eq!(e.core.sel.head, Pos::new(b[0], 0));
        e.move_by_paragraph(true, true);
        assert_eq!(e.core.sel.head, Pos::new(b[1], 0));
        assert_eq!(e.core.sel.anchor, Pos::new(b[0], 0));
    }
}
