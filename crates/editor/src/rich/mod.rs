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

mod borders;
mod captions;
mod carry;
#[cfg(test)]
mod carry_tests;
mod case;
mod chapters;
mod clip;
mod columns;
#[cfg(test)]
mod columns_tests;
mod contents;
mod core;
mod edit;
mod equation;
mod equation_art;
mod equation_edit;
#[cfg(test)]
mod equation_tests;
mod figures;
mod find;
mod format;
#[cfg(test)]
mod header_tests;
mod headers;
mod home;
mod hyphens;
#[cfg(test)]
mod hyphens_tests;
mod index;
mod keep;
#[cfg(test)]
mod keep_tests;
mod line_numbers;
#[cfg(test)]
mod line_numbers_tests;
#[cfg(test)]
mod list_tests;
mod lists;
mod look;
mod markup;
#[cfg(test)]
mod markup_tests;
mod moves;
mod narrow;
#[cfg(test)]
mod nepali_tests;
#[cfg(test)]
mod note_tests;
mod notes;
mod objects;
mod objects_arrange;
mod objects_caps;
mod objects_charts;
mod objects_covers;
mod objects_design;
mod objects_diagrams;
mod objects_edit;
mod objects_effects;
mod objects_fancy;
mod objects_form;
#[cfg(test)]
mod objects_group_tests;
mod objects_many;
#[cfg(test)]
mod objects_many_tests;
mod objects_page;
mod objects_paint;
mod objects_special;
#[cfg(test)]
mod objects_tests;
mod objects_text;
mod objects_wrap;
mod outside;
mod pages;
mod paint;
mod para;
mod paragraph;
mod proposals;
mod refs;
mod refs_authorities;
mod refs_merge;
mod refs_parts;
mod refs_sources;
mod review;
mod review_access;
#[cfg(test)]
mod review_access_tests;
mod review_list;
mod review_protect;
#[cfg(test)]
mod review_tests;
mod ruler;
mod runs;
mod setup;
mod signs;
#[cfg(test)]
mod speed_tests;
mod spell;
mod spell_aloud;
mod steps;
#[cfg(test)]
mod style_tests;
mod styles;
mod symbols;
#[cfg(test)]
mod tab_tests;
mod table;
mod table_design;
mod table_edit;
#[cfg(test)]
mod table_tests;
mod take_look;
#[cfg(test)]
mod take_look_tests;
#[cfg(test)]
mod tests;
mod tools;
mod trial;
mod underline;
mod view_kinds;
mod view_outline;
mod view_place;
mod word_marks;

use std::ops::Range;

use ed_model::doc::{
    CharFormat, Container, Doc, DocError, HeaderKind, PageField, Paragraph, Pos, RichText,
};
use ed_model::doc_ops::{DocOp, DocTarget};
use ed_model::history::{Document, History};
use ed_model::suggest::{Inspect, Proposed};
use ed_render::{DisplayList, Point, Rect};
use ed_text::Shaper;

pub use crate::Motion;
pub use borders::{ParaFrame, ParaLines};
pub use captions::CaptionFor;
pub use carry::{has_stories, part_to_save};
pub use case::{LetterCase, changes as case_changes};
pub use chapters::chapter_end;
pub use ed_math as math;
pub use equation::EquationBox;
pub use equation_art::{EquationArt, EquationPainter};
pub use equation_edit::EquationState;
pub use figures::Figure;
pub use find::{FindOptions, FindState};
pub use format::{CharState, Clip, ParaState, StyleChoice};
pub use headers::{HeaderLook, NumberLook, NumberPlace};
pub use home::SortBy;
pub use hyphens::Divide;
pub use lists::{BULLETS, Counting, ListChoice, ListState, MULTILEVELS, NUMBERINGS};
pub use look::VAlign;
pub use objects_arrange::{Order, Side};
pub use objects_covers::{Cover, CoverText};
pub use objects_design::{PARA_SPACINGS, style_sets};
pub use objects_diagrams::{DocDiagram, MOST_ENTRIES};
pub use objects_edit::{Drag, ObjectSort, ObjectState};
pub use objects_effects::LetterEffect;
pub use objects_many::ListedObject;
pub use objects_special::Drawn;
pub use outside::{PasteLook, content_of_part};
pub use pages::PageBox;
pub use paragraph::ParaLook;
pub use proposals::{PROPOSED, PROPOSER, ProposalLook, ProposalSpot, Waiting, blocks_of, proposer};
pub use refs::RefKind;
pub use refs_merge::readable_code;
pub use review::{CommentCard, CommentText, Markup, ShowChanges, author_color, change_label};
pub use review_access::{AccessFinding, AccessKind};
pub use review_list::{ReviewEntry, ReviewWhat};
pub use ruler::{Ruler, RulerMark};
pub use setup::SetupScope;
pub use spell::{ProofText, UNCHECKED};
pub use styles::StyleLook;
pub use table_design::{TableDesign, TablePart};
pub use table_edit::{BorderPen, CellBorders, ColumnLine, TableState};
pub use take_look::{
    LookOf, Looked, StyleUse, is_page_word, look_of, ready_to_copy, take_look, with_own_nepali,
};
pub use tools::{Brush, Counts, LinkState, link_address};
pub use underline::UnderlineLook;
pub use view_kinds::PageView;
pub use view_place::ViewPlace;
pub use word_marks::WordMark;

/// Paragraph layout and run styles, shared with the slide editor: shaping
/// by runs, wrapping, alignment, list labels, cursor stops and hit tests.
pub mod text {
    pub use super::para::{Geometry, GlyphRun, Label, Line, Pages, ParaLayout};
    pub use super::runs::{FontCache, ObjectKind, Paint, is_complex, is_devanagari, style_of};
    pub use super::signs::{has_signs, is_sign_font};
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
    trial: Option<trial::Trial<S>>,
    /// What waits to be accepted, on a copy that shows instead.
    proposed: Option<Box<proposals::Proposals<S>>>,
    /// Counts changes to the document, for noticing them from outside.
    changes: u64,
    /// So many blocks are laid out since the change with that number.
    laid: (u64, usize),
    /// [`DocEditor::changes`] right after opening made a header.
    made_header: Option<u64>,
    /// Number of the selected match, and the changes and selection it was
    /// counted for.
    find_number: Option<((u64, Selection), Option<usize>)>,
    /// What the edit being made is, for a protected document.
    edit_kind: review_protect::Kind,
    /// The protection refused an edit.
    refused: bool,
    /// A table of contents is old only because suggestions wait.
    contents_wait: bool,
}

impl<S: Shaper> DocEditor<S> {
    pub fn new(shaper: S, doc: Doc) -> Self {
        DocEditor {
            core: Core::new(shaper, doc),
            history: History::new(),
            trial: None,
            proposed: None,
            changes: 0,
            laid: (0, 0),
            made_header: None,
            find_number: None,
            edit_kind: Default::default(),
            refused: false,
            contents_wait: false,
        }
    }

    /// Puts another document in the editor, with an empty history.
    pub fn set_document(&mut self, mut doc: Doc) {
        // Dates that go with the clock; this is no change by the user.
        for op in doc.update_dates(&self.core.reviewer.now()) {
            if doc.apply(&op).is_err() {
                break;
            }
        }
        self.core.load(doc);
        self.history = History::new();
        self.trial = None;
        self.proposed = None;
        self.core.log = None;
        self.refused = false;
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
        self.can_edit() && self.steps().can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.can_edit() && self.steps().can_redo()
    }

    pub fn undo(&mut self) -> bool {
        if self.check_protection().is_err() {
            return false;
        }
        self.end_trial();
        self.core.equation.before_history();
        let done = self.history.undo(&mut self.core).unwrap_or(false);
        self.changes += u64::from(done);
        self.after_history();
        done
    }

    pub fn redo(&mut self) -> bool {
        if self.check_protection().is_err() {
            return false;
        }
        self.end_trial();
        self.core.equation.before_history();
        let done = self.history.redo(&mut self.core).unwrap_or(false);
        self.changes += u64::from(done);
        self.after_history();
        done
    }

    fn after_history(&mut self) {
        self.core.composition = None;
        self.core.pending = None;
        self.core.reveal();
        self.equation_after_history();
    }

    pub fn is_modified(&self) -> bool {
        self.steps().is_modified()
    }

    pub fn mark_saved(&mut self) {
        self.end_trial();
        self.history.mark_saved();
    }

    pub fn mark_unsaved(&mut self) {
        self.end_trial();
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
        if plan.ops.is_empty() && plan.then.is_empty() {
            self.core.sel = plan.after;
            self.core.upstream = false;
            self.core.goal_x = None;
            self.core.reveal();
            return Ok(());
        }
        self.check_protection()?;
        let before = self.core.sel;
        let body = |tx: &mut ed_model::history::Transaction<'_, Core<S>>| {
            tx.apply(&EdOp::Select(before))?;
            for op in &plan.ops {
                tx.apply(&EdOp::Doc(Box::new(op.clone())))?;
            }
            tx.apply(&EdOp::Select(plan.after))?;
            for op in &plan.then {
                tx.apply(&EdOp::Doc(Box::new(op.clone())))?;
            }
            Ok(())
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
        self.core.sync();
        self.core.repair_positions();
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
        // The selection follows the text around it.
        let plan = Plan {
            then: ops,
            ..Plan::new(Vec::new(), after)
        };
        let r = self.run(label, None, plan);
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
        self.check_protection()?;
        let before = self.core.sel;
        self.core.composition = None;
        self.history.end_merge();
        // Tracked, it is a change of the user, who accepts it.
        let tracked = self.is_tracking().then(|| self.core.doc.clone());
        let by = self.signature();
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
            if let Some(old) = &tracked {
                let touched: Vec<_> = ops.iter().flat_map(|p| proposals::blocks_of(p)).collect();
                for op in tx.doc().doc.ops_to_mark(old, &touched, &by) {
                    tx.apply(&EdOp::Doc(Box::new(op)))?;
                }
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
        if self.equation_type(text) {
            return;
        }
        if self.core.sel.anchor != self.core.sel.head && self.core.composition.is_none() {
            self.history.end_merge();
        }
        let (a, b) = self.core.target();
        let plan = self.core.plan_replace(a, b, text);
        let _ = self.run("Typing", Some(TYPING), plan);
        self.core.composition = None;
        if text == " " {
            self.begin_list();
        }
    }

    /// Pastes or inserts text as its own undo step.
    pub fn insert_text(&mut self, text: &str, label: &str) {
        if self.equation_paste(text) {
            return;
        }
        self.history.end_merge();
        let (a, b) = self.core.ordered();
        let plan = self.core.plan_replace(a, b, text);
        let _ = self.run(label, None, plan);
        self.core.composition = None;
    }

    pub fn delete_selection(&mut self, label: &str) {
        if self.equation_cut() || self.delete_many() {
            return;
        }
        let (a, b) = self.core.ordered();
        if a == b {
            return;
        }
        self.history.end_merge();
        let plan = self.core.deletion(a, b, a);
        let _ = self.run(label, None, plan);
    }

    pub fn backspace(&mut self) {
        if self.equation_delete(false) || self.delete_many() {
            return;
        }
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
        if self.equation_delete(true) || self.delete_many() {
            return;
        }
        let plan = self.core.plan_delete();
        let _ = self.run("Delete", Some(DELETE), plan);
        self.core.pending = None;
    }

    /// Enter: a new paragraph.
    pub fn newline(&mut self) {
        if self.equation_newline() {
            return;
        }
        self.history.end_merge();
        let plan = self.core.plan_newline();
        let _ = self.run("New paragraph", None, plan);
    }

    /// Shift+Enter: a line break in the paragraph.
    pub fn line_break(&mut self) {
        if self.equation_line_break() {
            return;
        }
        self.put("Line break", |format| RichText::plain("\n", format));
    }

    /// Puts `text`, made in the format at the caret, over the selection.
    fn put(&mut self, label: &str, text: impl FnOnce(CharFormat) -> RichText) {
        self.history.end_merge();
        let (a, b) = self.core.ordered();
        let text = text(self.core.typing_format(a));
        let plan = self.core.plan_put(a, b, text);
        let _ = self.run(label, None, plan);
    }

    /// Ctrl+Enter: what follows goes on the next page. A header has only
    /// one page.
    pub fn page_break(&mut self) {
        if self.core.editing.is_some() {
            return;
        }
        let text = ed_model::doc::PAGE_BREAK.to_string();
        self.put("Page break", |format| RichText::plain(&text, format));
    }

    /// Ctrl+Shift+Enter: what follows goes to the top of the next column, or
    /// of the next page.
    pub fn column_break(&mut self) {
        if self.core.story == ed_model::doc::Container::Body {
            let text = ed_model::doc::COLUMN_BREAK.to_string();
            self.put("Column break", |format| RichText::plain(&text, format));
        }
    }

    /// A line break after which the text goes on below the objects beside it.
    pub fn wrap_break(&mut self) {
        let text = ed_model::doc::WRAP_BREAK.to_string();
        self.put("Line break", |format| RichText::plain(&text, format));
    }

    /// Ctrl+Hyphen: a hyphen that shows only where a line ends at it.
    pub fn soft_hyphen(&mut self) {
        let text = hyphens::SOFT_HYPHEN.to_string();
        self.put("Hyphen", |format| RichText::plain(&text, format));
    }

    // ---- Selection and movement ----

    pub fn selection(&self) -> Selection {
        self.core.sel
    }

    pub fn has_selection(&self) -> bool {
        let inside = self.equation_has_selection();
        inside.unwrap_or(self.core.sel.anchor != self.core.sel.head)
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
        self.core.equation.close();
        self.history.end_merge();
        self.core.pending = None;
        self.core.composition = None;
        self.core.goal_x = None;
        self.core.reveal();
    }

    pub fn move_cursor(&mut self, motion: Motion, extend: bool) {
        if self.equation_move(motion, extend) {
            return;
        }
        self.history.end_merge();
        self.core.move_cursor(motion, extend);
    }

    /// A click at `at`: x from the page's left edge, y from the viewport's
    /// top.
    pub fn click(&mut self, at: Point, extend: bool) {
        if self.follow() {
            return self.press(|e| e.click(at, extend));
        }
        if self.press_outline(at) {
            return;
        }
        self.core.settle();
        let at = self.point_in_text(at, extend);
        let y = self.core.view_top() + at.y as f64;
        if !extend && self.header_open().is_none() && self.box_open().is_none() {
            let note = self.core.note_space(at.x, y).map(|n| n.0);
            if note != self.note_open() {
                self.close_header();
                if let Some(id) = note {
                    self.core.enter_note(id);
                    self.history.end_merge();
                }
            }
        }
        let (p, up) = self.core.hit(at.x, y);
        if self.equation_click(at.x, y, p, extend) {
            return;
        }
        self.core.sel.head = p;
        if !extend {
            self.core.sel.anchor = p;
        }
        self.core.upstream = up;
        self.after_move();
        self.core.upstream = up;
    }

    /// A double click: selects the word, or goes to the header or footer
    /// that was clicked, or back to the text from one. A header that is not
    /// there yet is made.
    pub fn double_click(&mut self, at: Point) {
        if self.follow() {
            if !self.header_behind(at) {
                self.press(|e| e.double_click(at));
            }
            return;
        }
        self.core.settle();
        if self.box_open().is_some() || self.core.box_under(at).is_some() {
            return self.select_word_at(at);
        }
        let y = self.core.view_top() + at.y as f64;
        let space = self.core.header_space(y);
        if self.core.note_space(at.x, y).is_some() {
            return self.select_word_at(at);
        }
        let header = |e: pages::Editing| Some((e.page, e.header()?.kind));
        let editing = self.core.editing.and_then(header);
        if space == editing {
            return self.select_word_at(at);
        }
        match space {
            Some((page, kind)) => self.edit_header(page, kind),
            None => self.close_header(),
        }
        self.click(at, false);
    }

    /// The header or footer being edited.
    pub fn header_open(&self) -> Option<HeaderKind> {
        self.core.editing?.header().map(|h| h.kind)
    }

    /// Edits the header or footer of the page the caret is on.
    pub fn open_header(&mut self, kind: HeaderKind) {
        self.set_page_view(PageView::Print);
        let page = self.page_info().0 - 1;
        self.edit_header(page, kind);
        self.core.reveal();
    }

    fn edit_header(&mut self, page: usize, kind: HeaderKind) {
        self.close_header();
        let place = match self.core.header_at(page, kind) {
            Some(place) => place,
            None => {
                // Sections without one of their own show that of the first.
                let mut place = self.core.header_place(page, kind);
                if let Some(first) = self.core.doc.sections().first() {
                    place.section = *first;
                }
                let id = self.core.doc.new_block_id();
                let parent = Container::Header(place);
                let op = DocOp::insert_paragraph(parent, None, id, Paragraph::default());
                let after = self.core.sel;
                let label = match kind {
                    HeaderKind::Header => "Header",
                    HeaderKind::Footer => "Footer",
                };
                self.history.end_merge();
                let plan = Plan::new(vec![op], after);
                if self.run(label, None, plan).is_err() {
                    return;
                }
                self.made_header = Some(self.changes);
                place
            }
        };
        self.core.enter_header(place, page);
        self.history.end_merge();
    }

    /// Goes back from a header or footer to the text. One that was made by
    /// opening it and got no text is taken away again.
    pub fn close_header(&mut self) {
        if self.core.editing.is_none() {
            return;
        }
        self.core.leave_header();
        self.history.end_merge();
        if self.made_header.take() == Some(self.changes) {
            let _ = self.history.undo(&mut self.core);
            self.core.sync();
        }
    }

    /// Inserts the page number or the number of pages at the caret. It
    /// stays right by itself.
    pub fn insert_page_field(&mut self, field: PageField) {
        self.put("Page number", |format| {
            let mut text = RichText::default();
            text.push_object(field.inline(), format);
            text
        });
    }

    // ---- Pages ----

    /// Every sheet of paper, in order. Pages far from what was shown are
    /// estimates until [`DocEditor::lay_out_all`].
    pub fn page_list(&mut self) -> Vec<PageBox> {
        self.core.settle();
        (0..self.core.pages_total())
            .map(|p| {
                let sheet = self.core.page_sheet(p);
                PageBox {
                    x: sheet.x,
                    y: self.core.page_top(p),
                    width: sheet.width,
                    height: sheet.pages.height as f32,
                }
            })
            .collect()
    }

    /// Lays out the whole document, so that no page is an estimate.
    pub fn lay_out_all(&mut self) {
        self.core.sync();
        self.core.in_body(|c| {
            // Page fields that show the page count may change it.
            for _ in 0..2 {
                (0..c.items.len()).for_each(|i| c.ensure_item(i));
            }
        });
        self.core.place_endnotes(true);
    }

    /// Whether the number of pages is still an estimate, in a document of up
    /// to `most` blocks.
    pub fn is_page_count_open(&self, most: usize) -> bool {
        let blocks = self.core.doc.body().len();
        blocks <= most && (self.laid.0 != self.changes || self.laid.1 < blocks)
    }

    /// Lays out more of the document, for about as long as `time`. True when
    /// all of it is done.
    pub fn lay_out_some(&mut self, time: std::time::Duration) -> bool {
        let start = std::time::Instant::now();
        if self.laid.0 != self.changes {
            self.laid = (self.changes, 0);
        }
        self.seen(|e| {
            e.core.sync();
            let mut i = e.laid.1;
            let done = e.core.in_body(|c| {
                while i < c.items.len() && start.elapsed() < time {
                    c.ensure_item(i);
                    i += 1;
                }
                i >= c.items.len()
            });
            e.laid.1 = if done { usize::MAX } else { i };
            if done {
                e.core.place_endnotes(true);
            }
            done
        })
    }

    /// What is printed on `page`, from the paper's top left corner, without
    /// the paper, the caret and the selection.
    pub fn print_page(&mut self, page: &PageBox) -> DisplayList {
        let height = self.core.view_height;
        let offset = self.core.view_top();
        self.core.printing = true;
        self.core.view_height = page.height;
        self.core.scroll_by(page.y - offset);
        let to_page = ed_render::Scale {
            s: 1.0,
            dx: -page.x,
            dy: (self.core.view_top() - page.y) as f32,
        };
        let list = self.core.display_list();
        self.core.printing = false;
        self.core.view_height = height;
        DisplayList {
            items: to_page.items(&list.items),
        }
    }

    pub fn select_word_at(&mut self, at: Point) {
        if self.follow() {
            return self.press(|e| e.select_word_at(at));
        }
        self.core.settle();
        let at = self.point_in_text(at, false);
        let y = self.core.view_top() + at.y as f64;
        let (p, _) = self.core.hit(at.x, y);
        if self.equation_double_click(at.x, y, p) {
            return;
        }
        self.core.select_word(p);
        self.after_move();
    }

    /// Three clicks: selects the whole paragraph, with its mark when
    /// another one follows.
    pub fn select_paragraph_at(&mut self, at: Point) {
        if self.follow() {
            return self.press(|e| e.select_paragraph_at(at));
        }
        self.core.settle();
        let at = self.point_in_text(at, false);
        let y = self.core.view_top() + at.y as f64;
        let (p, _) = self.core.hit(at.x, y);
        if self.equation_double_click(at.x, y, p) {
            return;
        }
        self.core.select_paragraph(p);
        self.after_move();
    }

    pub fn select_all(&mut self) {
        if self.equation_select_all() {
            return;
        }
        self.core.select_all();
        self.after_move();
    }

    /// The selected text, paragraphs ending with `\n`.
    pub fn selected_text(&self) -> String {
        if let Some(clip) = self.equation_copy() {
            return clip.map_or_else(String::new, |c| c.text);
        }
        self.core.selected_text()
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
        self.core.body_words()
    }

    // ---- Input method, in UTF-16 offsets over the whole text ----

    pub fn replace_utf16(&mut self, range: Option<Range<usize>>, text: &str) {
        if self.equation_type(text) {
            return;
        }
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
        if self.equation_compose(text) {
            return;
        }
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
            // Behind text that stays although it is deleted.
            let end = self.core.sel.head;
            let a = Pos::new(end.block, end.offset.saturating_sub(text.len()));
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
        self.equation_end_composition();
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
        if self.in_equation() {
            return Some(self.caret_box());
        }
        let (a, b) = self.range_from_utf16(range);
        let up = self.core.upstream && a == self.core.sel.head;
        if self.follow() {
            let (a, b) = (self.place_shown(a), self.place_shown(b));
            return self.seen(|e| e.bounds_between(a, b, up));
        }
        self.bounds_between(a, b, up)
    }

    fn bounds_between(&mut self, a: Pos, b: Pos, up: bool) -> Option<Rect> {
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
        let p = self.seen(|e| {
            let y = e.core.view_top() + at.y as f64;
            e.core.hit(at.x, y).0
        });
        self.core.to_utf16(self.place_behind(p))
    }

    // ---- View ----

    /// The viewport's height in pixels. Its width does not matter: text
    /// wraps to the page.
    pub fn set_viewport(&mut self, height: f32) {
        let kept = height < self.core.view_height && self.core.sees_object();
        let old = std::mem::replace(&mut self.core.view_height, height.max(0.0));
        if self.page_view() == PageView::Read && (old - height).abs() > 0.5 {
            self.core.set_page();
        }
        if kept {
            // As when the numbers of a chart open below the page.
            self.core.show_object();
        }
    }

    pub fn set_cursor_visible(&mut self, visible: bool) {
        self.core.show_cursor = visible;
    }

    /// Width of a page in pixels.
    pub fn page_width(&self) -> f32 {
        self.face().page_width()
    }

    pub fn scroll_by(&mut self, dy: f32) {
        self.seen(|e| e.core.scroll_by(dy as f64));
    }

    /// From the top of the content to the top of the viewport.
    pub fn scroll_offset(&self) -> f64 {
        self.face().view_top()
    }

    pub fn content_height(&self) -> f64 {
        self.face().content_height()
    }

    /// Everything visible, x from the page's left edge, y from the
    /// viewport's top.
    pub fn display_list(&mut self) -> DisplayList {
        let list = self.seen(|e| e.core.display_list());
        self.note_caret();
        list
    }

    /// The box of a caret at the selection's head: x from the page's left
    /// edge, y from the viewport's top.
    pub fn caret_box(&mut self) -> Rect {
        self.seen(|e| {
            let inside = e.equation_caret();
            let (x, y, h) =
                inside.unwrap_or_else(|| e.core.caret(e.core.sel.head, e.core.upstream));
            Rect::new(x, (y - e.core.view_top()) as f32, 1.0, h)
        })
    }

    /// The page holding the caret and the number of pages, both from 1.
    /// Pages far beyond what was laid out are estimated.
    pub fn page_info(&mut self) -> (usize, usize) {
        self.seen(|e| e.count_pages())
    }

    fn count_pages(&mut self) -> (usize, usize) {
        let (_, y, _) = self.core.caret(self.core.sel.head, self.core.upstream);
        let total = self.core.pages_total();
        match self.core.on_paper() {
            true => ((self.core.page_of(y) + 1).min(total), total),
            false => (1, self.core.view.sheets.max(1)),
        }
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
