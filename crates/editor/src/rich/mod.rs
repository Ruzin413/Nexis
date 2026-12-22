//! The Word page's editor: edits a formatted [`Doc`] through
//! [`DocOp`]s with exact undo, lays it out on pages, and paints only what is
//! visible.
//!
//! Each paragraph is shaped once and kept until its text or formatting
//! changes; a keystroke reshapes the one paragraph it changed. Blocks not
//! laid out yet count with an estimated height, so a long document opens at
//! once and page numbers far ahead are estimates until laid out.
//!
//! Positions are block ids and byte offsets ([`Pos`]), so an undo can never
//! put text in another paragraph: operations carry the ids they make.
//! Every change is one [`History`] step that also restores the selection.

mod core;
mod edit;
mod format;
mod paint;
mod para;
mod runs;
#[cfg(test)]
mod tests;

use std::ops::Range;

use ed_model::doc::{Doc, DocError, Pos};
use ed_model::doc_ops::{DocOp, DocTarget};
use ed_model::history::History;
use ed_model::suggest::{Inspect, Proposed};
use ed_render::{DisplayList, Point, Rect};
use ed_text::Shaper;

pub use crate::Motion;
pub use format::{CharState, Clip, ParaState, StyleChoice};

/// Paragraph layout and run styles, shared with the slide editor: shaping
/// by runs, wrapping, alignment, list labels, cursor stops and hit tests.
pub mod text {
    pub use super::para::{Geometry, GlyphRun, Label, Line, Pages, ParaLayout};
    pub use super::runs::{FontCache, ObjectKind, Paint, is_complex, is_devanagari, style_of};
}

use self::core::Core;
use self::edit::Plan;

/// Anchor and head of the selection; the caret is at the head.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Pos,
    pub head: Pos,
}

/// An undoable change: a document operation, or putting the selection
/// back where it was.
#[derive(Clone, Debug, PartialEq)]
pub enum EdOp {
    Doc(Box<DocOp>),
    Select(Selection),
}

/// Why suggested operations were not applied. The document is unchanged.
#[derive(Debug)]
pub enum AcceptError {
    /// This content is not what the suggestion was based on any more.
    Conflict(DocTarget),
    Failed(DocError),
}

impl From<DocError> for AcceptError {
    fn from(e: DocError) -> Self {
        AcceptError::Failed(e)
    }
}

// Undo merge keys: consecutive edits with the same key join one step.
const TYPING: u64 = 1;
const BACKSPACE: u64 = 2;
const DELETE: u64 = 3;

pub struct DocEditor<S: Shaper> {
    core: Core<S>,
    history: History<Core<S>>,
    /// Counts changes to the document, for noticing them from outside.
    changes: u64,
}

impl<S: Shaper> DocEditor<S> {
    pub fn new(shaper: S, doc: Doc) -> Self {
        DocEditor {
            core: Core::new(shaper, doc),
            history: History::new(),
            changes: 0,
        }
    }

    /// Puts another document in the editor, with an empty history.
    pub fn set_document(&mut self, doc: Doc) {
        self.core.load(doc);
        self.history = History::new();
        self.changes += 1;
    }

    /// Goes up with every change to the document: edits, undo, redo, a new
    /// document.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    pub fn doc(&self) -> &Doc {
        &self.core.doc
    }

    pub fn shaper(&self) -> &S {
        &self.core.shaper
    }

    // ---- History ----

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub fn undo(&mut self) -> bool {
        let done = self.history.undo(&mut self.core).unwrap_or(false);
        self.changes += u64::from(done);
        self.after_history();
        done
    }

    pub fn redo(&mut self) -> bool {
        let done = self.history.redo(&mut self.core).unwrap_or(false);
        self.changes += u64::from(done);
        self.after_history();
        done
    }

    fn after_history(&mut self) {
        self.core.composition = None;
        self.core.pending = None;
        self.core.reveal();
    }

    pub fn is_modified(&self) -> bool {
        self.history.is_modified()
    }

    pub fn mark_saved(&mut self) {
        self.history.mark_saved();
    }

    pub fn mark_unsaved(&mut self) {
        self.history.mark_unsaved();
    }

    /// The next edit starts a new undo step.
    pub fn end_merge(&mut self) {
        self.history.end_merge();
    }

    /// Applies `plan` as one undo step; a plan without operations only
    /// moves the selection.
    pub(crate) fn run(
        &mut self,
        label: &str,
        merge: Option<u64>,
        plan: Plan,
    ) -> Result<(), DocError> {
        if plan.ops.is_empty() {
            self.core.sel = plan.after;
            self.core.upstream = false;
            self.core.goal_x = None;
            self.core.reveal();
            return Ok(());
        }
        let before = self.core.sel;
        let body = |tx: &mut ed_model::history::Transaction<'_, Core<S>>| {
            tx.apply(&EdOp::Select(before))?;
            for op in &plan.ops {
                tx.apply(&EdOp::Doc(Box::new(op.clone())))?;
            }
            tx.apply(&EdOp::Select(plan.after))
        };
        let r = match merge {
            Some(key) => self
                .history
                .transact_merging(&mut self.core, label, key, body),
            None => self.history.transact(&mut self.core, label, body),
        };
        if r.is_ok() {
            self.changes += 1;
        }
        self.core.goal_x = None;
        self.core.upstream = false;
        self.core.reveal();
        r
    }

    /// Applies operations made elsewhere (by formatting commands or the AI)
    /// as one undo step, keeping the selection where it can.
    pub fn apply_ops(&mut self, label: &str, ops: Vec<DocOp>) -> Result<(), DocError> {
        let after = self.core.sel;
        self.history.end_merge();
        let r = self.run(label, None, Plan { ops, after });
        self.history.end_merge();
        r
    }

    /// Applies suggested operations as one undo step, comparing the content
    /// each was based on with the document as it is by then. On a conflict
    /// or an error nothing changes.
    pub fn accept_proposed(
        &mut self,
        label: &str,
        ops: &[&Proposed<Doc>],
    ) -> Result<(), AcceptError> {
        let before = self.core.sel;
        self.core.composition = None;
        self.history.end_merge();
        let r = self.history.transact(&mut self.core, label, |tx| {
            tx.apply(&EdOp::Select(before))?;
            for p in ops {
                for change in &p.changes {
                    if !Doc::same(&change.old, &tx.doc().doc.read(&change.target)) {
                        return Err(AcceptError::Conflict(change.target.clone()));
                    }
                }
                tx.apply(&EdOp::Doc(Box::new(p.op.clone())))?;
            }
            let after = tx.doc().sel;
            tx.apply(&EdOp::Select(after))?;
            Ok(())
        });
        self.changes += u64::from(r.is_ok());
        self.core.pending = None;
        self.core.goal_x = None;
        self.core.upstream = false;
        self.core.reveal();
        r
    }

    // ---- Typing and deleting ----

    /// Types `text` over the selection (or the composition) and ends
    /// composition. `\n` starts a new paragraph.
    pub fn type_text(&mut self, text: &str) {
        if self.core.sel.anchor != self.core.sel.head && self.core.composition.is_none() {
            self.history.end_merge();
        }
        let (a, b) = self.core.target();
        let plan = self.core.plan_replace(a, b, text);
        let _ = self.run("Typing", Some(TYPING), plan);
        self.core.composition = None;
    }

    /// Pastes or inserts text as its own undo step.
    pub fn insert_text(&mut self, text: &str, label: &str) {
        self.history.end_merge();
        let (a, b) = self.core.ordered();
        let plan = self.core.plan_replace(a, b, text);
        let _ = self.run(label, None, plan);
        self.core.composition = None;
    }

    pub fn delete_selection(&mut self, label: &str) {
        let (a, b) = self.core.ordered();
        if a == b {
            return;
        }
        self.history.end_merge();
        let plan = Plan::at(self.core.delete_range(a, b), a);
        let _ = self.run(label, None, plan);
    }

    pub fn backspace(&mut self) {
        if let Some(plan) = self.core.plan_list_backspace() {
            self.history.end_merge();
            let _ = self.run("Remove from list", None, plan);
            return;
        }
        let plan = self.core.plan_backspace();
        let _ = self.run("Delete", Some(BACKSPACE), plan);
        self.core.pending = None;
    }

    pub fn delete_forward(&mut self) {
        let plan = self.core.plan_delete();
        let _ = self.run("Delete", Some(DELETE), plan);
        self.core.pending = None;
    }

    /// Enter: a new paragraph.
    pub fn newline(&mut self) {
        self.history.end_merge();
        let plan = self.core.plan_newline();
        let _ = self.run("New paragraph", None, plan);
    }

    /// Shift+Enter: a line break in the paragraph.
    pub fn line_break(&mut self) {
        self.history.end_merge();
        let (a, b) = self.core.ordered();
        let format = self.core.typing_format(a);
        let mut ops = self.core.delete_range(a, b);
        ops.push(DocOp::InsertText {
            at: a,
            text: ed_model::doc::RichText::plain("\n", format),
        });
        let after = Pos::new(a.block, a.offset + 1);
        let _ = self.run("Line break", None, Plan::at(ops, after));
    }

    // ---- Selection and movement ----

    pub fn selection(&self) -> Selection {
        self.core.sel
    }

    pub fn has_selection(&self) -> bool {
        self.core.sel.anchor != self.core.sel.head
    }

    /// Sets the selection, as after a search or an AI answer.
    pub fn select(&mut self, sel: Selection) {
        self.core.sel = Selection {
            anchor: self.core.valid(sel.anchor),
            head: self.core.valid(sel.head),
        };
        self.after_move();
    }

    fn after_move(&mut self) {
        self.history.end_merge();
        self.core.pending = None;
        self.core.composition = None;
        self.core.goal_x = None;
        self.core.reveal();
    }

    pub fn move_cursor(&mut self, motion: Motion, extend: bool) {
        self.history.end_merge();
        self.core.move_cursor(motion, extend);
    }

    /// A click at `at`: x from the page's left edge, y from the viewport's
    /// top.
    pub fn click(&mut self, at: Point, extend: bool) {
        self.core.settle();
        let y = self.core.view_top() + at.y as f64;
        let (p, up) = self.core.hit(at.x, y);
        self.core.sel.head = p;
        if !extend {
            self.core.sel.anchor = p;
        }
        self.core.upstream = up;
        self.after_move();
        self.core.upstream = up;
    }

    pub fn select_word_at(&mut self, at: Point) {
        self.core.settle();
        let y = self.core.view_top() + at.y as f64;
        let (p, _) = self.core.hit(at.x, y);
        self.core.select_word(p);
        self.after_move();
    }

    pub fn select_all(&mut self) {
        self.core.select_all();
        self.after_move();
    }

    /// The selected text, paragraphs ending with `\n`.
    pub fn selected_text(&self) -> String {
        let (a, b) = self.core.ordered();
        self.core.text_between(a, b)
    }

    /// The whole text, paragraphs ending with `\n`, tables cell by cell,
    /// without object characters.
    pub fn text(&self) -> String {
        let mut out = String::new();
        let mut cur = self.core.first_para();
        let mut first = true;
        while let Some(b) = cur {
            if !first {
                out.push('\n');
            }
            first = false;
            out.extend(
                self.core
                    .para_text(b)
                    .chars()
                    .filter(|c| *c != ed_model::doc::OBJECT),
            );
            cur = self.core.next_para(b);
        }
        out
    }

    pub fn word_count(&self) -> usize {
        self.core.words
    }

    // ---- Input method, in UTF-16 offsets over the whole text ----

    pub fn replace_utf16(&mut self, range: Option<Range<usize>>, text: &str) {
        if let Some(r) = range {
            let (a, b) = self.range_from_utf16(r);
            self.core.composition = None;
            self.core.sel = Selection { anchor: a, head: b };
        }
        self.type_text(text);
    }

    pub fn compose_utf16(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) {
        if let Some(r) = range {
            let (a, b) = self.range_from_utf16(r);
            self.core.composition = None;
            self.core.sel = Selection { anchor: a, head: b };
        }
        let text: String = ed_model::doc::clean_text(text).replace('\n', " ");
        let (a, b) = self.core.target();
        if self.core.sel.anchor != self.core.sel.head && self.core.composition.is_none() {
            self.history.end_merge();
        }
        let plan = self.core.plan_replace(a, b, &text);
        let _ = self.run("Typing", Some(TYPING), plan);
        if text.is_empty() {
            self.core.composition = None;
        } else {
            self.core.composition = Some((a.block, a.offset..a.offset + text.len()));
            if let Some(s) = selected {
                let byte = |u: usize| a.offset + self::core::utf16_to_byte(&text, u);
                self.core.sel = Selection {
                    anchor: Pos::new(a.block, byte(s.start)),
                    head: Pos::new(a.block, byte(s.end)),
                };
            }
        }
    }

    pub fn end_composition(&mut self) {
        self.core.composition = None;
    }

    pub fn composition_utf16(&self) -> Option<Range<usize>> {
        let (b, r) = self.core.composition.as_ref()?;
        Some(self.core.to_utf16(Pos::new(*b, r.start))..self.core.to_utf16(Pos::new(*b, r.end)))
    }

    pub fn selection_utf16(&self) -> (Range<usize>, bool) {
        let (a, b) = self.core.ordered();
        let reversed = self.core.sel.head == a && a != b;
        (self.core.to_utf16(a)..self.core.to_utf16(b), reversed)
    }

    fn range_from_utf16(&self, r: Range<usize>) -> (Pos, Pos) {
        let a = self.core.pos_at_utf16(r.start);
        let b = self.core.pos_at_utf16(r.end);
        if self.core.key(a) <= self.core.key(b) {
            (a, b)
        } else {
            (b, a)
        }
    }

    pub fn text_utf16(&self, range: Range<usize>) -> String {
        let (a, b) = self.range_from_utf16(range);
        self.core.text_between(a, b)
    }

    /// Viewport coordinates of the start of `range`, for the candidate
    /// window: x from the page's left edge.
    pub fn bounds_utf16(&mut self, range: Range<usize>) -> Option<Rect> {
        let (a, b) = self.range_from_utf16(range);
        let up = self.core.upstream && a == self.core.sel.head;
        let (x0, y, h) = self.core.caret(a, up);
        let x1 = if b.block == a.block {
            self.core.caret(b, false).0.max(x0)
        } else {
            x0
        };
        let top = self.core.view_top();
        Some(Rect {
            x: x0,
            y: (y - top) as f32,
            w: x1 - x0,
            h,
        })
    }

    pub fn offset_utf16_at(&mut self, at: Point) -> usize {
        let y = self.core.view_top() + at.y as f64;
        let (p, _) = self.core.hit(at.x, y);
        self.core.to_utf16(p)
    }

    // ---- View ----

    /// The viewport's height in pixels. Its width does not matter: text
    /// wraps to the page.
    pub fn set_viewport(&mut self, height: f32) {
        self.core.view_height = height.max(0.0);
    }

    pub fn set_cursor_visible(&mut self, visible: bool) {
        self.core.show_cursor = visible;
    }

    /// Width of a page in pixels.
    pub fn page_width(&self) -> f32 {
        self.core.page_width
    }

    pub fn scroll_by(&mut self, dy: f32) {
        self.core.scroll_by(dy as f64);
    }

    /// From the top of the content to the top of the viewport.
    pub fn scroll_offset(&self) -> f64 {
        self.core.view_top()
    }

    pub fn content_height(&self) -> f64 {
        self.core.content_height()
    }

    /// Everything visible, x from the page's left edge, y from the
    /// viewport's top.
    pub fn display_list(&mut self) -> DisplayList {
        self.core.display_list()
    }

    /// The page holding the caret and the number of pages, both from 1.
    /// Pages far beyond what was laid out are estimated.
    pub fn page_info(&mut self) -> (usize, usize) {
        let (_, y, _) = self.core.caret(self.core.sel.head, self.core.upstream);
        let total = self.core.pages_total();
        ((self.core.pages.page_of(y) + 1).min(total), total)
    }

    /// Paragraphs shaped since the document was loaded.
    pub fn shaped_paragraphs(&self) -> usize {
        self.core.shaped
    }

    /// Fonts the document asks for that are drawn with a stand-in, among
    /// those laid out so far.
    pub fn substituted_fonts(&self) -> Vec<String> {
        self.core.fonts.substituted()
    }
}
