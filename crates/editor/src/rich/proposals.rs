//! What is proposed and not accepted yet, on the page.
//!
//! The document never has any of it. A second copy of it has the proposals
//! in it, marked like tracked changes of [`PROPOSER`], and that copy is
//! what is painted, scrolled and clicked, while every command, saving,
//! printing, copying and searching go on with the document. What is edited
//! beside the proposals is done in the copy as well, key by key; an edit of
//! something proposed makes the copy stale, and the document itself shows
//! until there is a new one.

use ed_model::doc::{BlockId, CharFormat, Doc, Pos, Revision};
use ed_model::doc_ops::{DocOp, DocTarget};
use ed_model::history::Document;
use ed_model::suggest::{Inspect, Proposed};
use ed_render::Point;
use ed_text::Shaper;

use super::core::Core;
use super::pages::Place;
use super::spell::ProofText;
use super::view_kinds::PageView;
use super::{DocEditor, EdOp, Selection};

/// Whose the marks of proposals are. No file can hold this name, so that
/// nobody else has it.
pub const PROPOSER: &str = "\u{1}";

/// The colour of what is proposed, which no person's changes have.
pub const PROPOSED: u32 = 0x6929C4;

/// What marks something as proposed, for [`Doc::marked_since`].
pub fn proposer() -> Revision {
    Revision::new(PROPOSER, "")
}

/// The blocks a proposed operation changes, makes or deletes.
pub fn blocks_of(p: &Proposed<Doc>) -> Vec<BlockId> {
    let mut out = match &p.op {
        DocOp::InsertBlocks { blocks, .. } => blocks.top.clone(),
        DocOp::Split { new_id, .. } => vec![*new_id],
        _ => Vec::new(),
    };
    out.extend(p.changes.iter().filter_map(|c| match c.target {
        DocTarget::Block(b) => Some(b),
        _ => None,
    }));
    out
}

/// How the page shows what is proposed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProposalLook {
    /// With marks on what is new and what goes.
    #[default]
    Marked,
    /// The document as it is.
    Before,
    /// As if all were accepted.
    After,
}

/// A copy of the document with the proposals marked in it, and the blocks
/// each of them changes, in reading order.
pub struct Waiting {
    pub doc: Doc,
    pub cards: Vec<(u64, Vec<BlockId>)>,
}

/// A proposal in view.
#[derive(Clone, Debug, PartialEq)]
pub struct ProposalSpot {
    pub card: u64,
    /// Where its first line in view starts, from the top of the viewport.
    pub y: f32,
    /// Top and bottom of each of its paragraphs and tables in view.
    pub parts: Vec<(f32, f32)>,
}

pub(super) struct Proposals<S: Shaper> {
    core: Core<S>,
    cards: Vec<(u64, Vec<BlockId>)>,
    look: ProposalLook,
    /// The selection of the document that the copy has, too.
    sel: Selection,
    /// The copy is what shows.
    open: bool,
    /// Pages stand side by side, which only the document can do.
    held: bool,
    stale: bool,
    /// Where the caret was drawn last, from the top of the viewport.
    caret: f64,
}

fn is_new(f: &CharFormat) -> bool {
    f.inserted.as_ref().is_some_and(|r| r.author == PROPOSER)
}

impl<S: Shaper> Core<S> {
    /// Where a place of the document is in this copy.
    fn shown_at(&self, p: Pos) -> Pos {
        if !self.marked.contains(&p.block) {
            return p;
        }
        let Some(para) = self.doc.paragraph(p.block) else {
            return p;
        };
        let (mut at, mut left) = (0, p.offset);
        for s in &para.text.spans {
            if !is_new(&s.format) {
                if left <= s.len {
                    return Pos::new(p.block, at + left);
                }
                left -= s.len;
            }
            at += s.len;
        }
        Pos::new(p.block, at)
    }

    /// Where a place of this copy is in the paragraph of the document.
    fn real_at(&self, p: Pos) -> Pos {
        if !self.marked.contains(&p.block) {
            return p;
        }
        let Some(para) = self.doc.paragraph(p.block) else {
            return p;
        };
        let (mut at, mut real) = (0, 0);
        for s in &para.text.spans {
            let new = is_new(&s.format);
            if p.offset <= at + s.len {
                let more = if new { 0 } else { p.offset - at };
                return Pos::new(p.block, real + more);
            }
            at += s.len;
            real += if new { 0 } else { s.len };
        }
        Pos::new(p.block, real)
    }

    fn caret_top(&mut self) -> f64 {
        self.caret(self.sel.head, self.upstream).1 - self.view_top()
    }

    /// Scrolls so that the caret is at `top` again, if it was in view.
    fn keep_caret_at(&mut self, top: f64) {
        if !(0.0..f64::from(self.view_height)).contains(&top) {
            return;
        }
        // What is laid out on the way there has other heights than thought.
        for _ in 0..8 {
            self.settle();
            let off = self.caret_top() - top;
            if off.abs() < 0.5 {
                break;
            }
            self.scroll_by(off);
        }
    }
}

impl<S: Shaper> DocEditor<S> {
    /// Shows these proposals instead of those before. `waiting` was made
    /// from the document as it is now.
    pub fn show_proposals(&mut self, waiting: Waiting, shaper: impl FnOnce() -> S) {
        let Waiting { doc, cards } = waiting;
        self.end_trial();
        self.follow();
        let caret = match self.proposed.as_ref().filter(|p| p.open) {
            Some(p) => p.caret,
            None => self.core.caret_top(),
        };
        let place = self.face().place_now();
        let before = self.proposed.take();
        let (look, held) = before
            .as_ref()
            .map_or_else(Default::default, |p| (p.look, p.held));
        let mut core = match before {
            Some(p) => {
                let mut core = p.core;
                core.load(doc);
                core
            }
            None => Core::new(shaper(), doc),
        };
        let c = &mut self.core;
        core.marked = cards.iter().flat_map(|c| c.1.iter().copied()).collect();
        core.divide = c.divide.clone();
        core.view = c.view;
        core.view_height = c.view_height;
        core.set_page();
        core.place_endnotes(false);
        core.scroll_to(&place);
        let to = |p| core.valid(core.shown_at(p));
        core.sel = Selection {
            anchor: to(c.sel.anchor),
            head: to(c.sel.head),
        };
        c.log = Some(Vec::new());
        self.laid = (self.changes, 0);
        self.proposed = Some(Box::new(Proposals {
            core,
            cards,
            look,
            sel: c.sel,
            open: true,
            held,
            stale: false,
            caret,
        }));
        if self.follow()
            && let Some(p) = &mut self.proposed
        {
            p.core.keep_caret_at(caret);
        }
    }

    /// The page shows the document again.
    pub fn hide_proposals(&mut self) {
        self.follow();
        self.core.log = None;
        if let Some(p) = self.proposed.take()
            && p.open
        {
            self.core.go_where(&p.core);
            self.core.keep_caret_at(p.caret);
            self.laid = (self.changes, 0);
        }
    }

    pub fn has_proposals(&self) -> bool {
        self.proposed.is_some()
    }

    /// An edit met a proposal: [`Self::show_proposals`] has to make those
    /// that still fit anew, or [`Self::hide_proposals`].
    pub fn proposals_are_stale(&mut self) -> bool {
        self.follow();
        self.proposed.as_ref().is_some_and(|p| p.stale)
    }

    pub fn proposal_look(&self) -> ProposalLook {
        self.proposed.as_ref().map(|p| p.look).unwrap_or_default()
    }

    pub fn set_proposal_look(&mut self, look: ProposalLook) {
        if let Some(p) = &mut self.proposed {
            p.look = look;
            self.follow();
        }
    }

    /// While pages stand side by side only the document itself shows.
    pub fn hold_proposals(&mut self, held: bool) {
        if let Some(p) = &mut self.proposed {
            p.held = held;
        }
    }

    /// The document as it shows: with what is proposed, for its pictures.
    pub fn shown_doc(&self) -> &Doc {
        &self.face().doc
    }

    /// What shows.
    pub(super) fn face(&self) -> &Core<S> {
        match &self.proposed {
            Some(p) if p.open => &p.core,
            _ => &self.core,
        }
    }

    /// Brings the copy up to what happened to the document. Whether the
    /// copy is what shows.
    pub(super) fn follow(&mut self) -> bool {
        let Some(p) = &mut self.proposed else {
            return false;
        };
        let c = &mut self.core;
        let f = &mut p.core;
        let log = c.log.as_mut().map(std::mem::take).unwrap_or_default();
        for op in &log {
            if p.stale {
                break;
            }
            let marked = |t: &DocTarget| match t {
                DocTarget::Block(b) | DocTarget::Following(b) => f.marked.contains(b),
                _ => false,
            };
            let meets = f.doc.targets(op).iter().any(marked);
            p.stale = meets || f.apply(&EdOp::Doc(Box::new(op.clone()))).is_err();
        }
        let elsewhere = c.editing.is_some()
            || c.body.is_some()
            || c.shown_theme.is_some()
            || c.objects.grab.is_some()
            || c.open_equation().is_some();
        let kind = matches!(
            c.view.kind,
            PageView::Print | PageView::Web | PageView::Draft
        );
        let open = kind && !elsewhere && !p.stale && !p.held && p.look != ProposalLook::Before;
        if open {
            f.sync();
            (f.show_cursor, f.guide) = (c.show_cursor, c.guide);
            (f.symbols, f.grid, f.merge_shade) = (c.symbols, c.grid, c.merge_shade);
            f.view.further = c.view.further;
            f.view_height = c.view_height;
            f.word_marks.follow(&c.word_marks);
            let by_width = c.view.kind == PageView::Web && f.view.width != c.view.width;
            f.view.width = c.view.width;
            if f.view.kind != c.view.kind || by_width {
                f.view.kind = c.view.kind;
                f.set_page();
                f.place_endnotes(false);
            }
            let taken = p.look == ProposalLook::After;
            if f.markup.taken != taken || !f.markup.same_but_taken(&c.markup) {
                f.markup = c.markup.clone();
                f.markup.taken = taken;
                f.touch_all();
                f.sync();
            }
            let spoken = c.spoken.clone();
            f.spoken = spoken.filter(|s| !f.marked.contains(&s.0));
        }
        if open != p.open {
            p.open = open;
            if open {
                f.go_where(c);
            } else {
                c.go_where(f);
                match elsewhere {
                    true => c.reveal(),
                    false => c.keep_caret_at(p.caret),
                }
            }
        }
        if open {
            let moved = p.sel != c.sel;
            if moved || !log.is_empty() {
                p.sel = c.sel;
                f.sel = Selection {
                    anchor: f.valid(f.shown_at(c.sel.anchor)),
                    head: f.valid(f.shown_at(c.sel.head)),
                };
                (f.upstream, f.goal_x) = (c.upstream, None);
            }
            let written = c.composition.clone();
            f.composition = written.filter(|w| !f.marked.contains(&w.0));
            if moved {
                f.reveal();
            }
        }
        open
    }

    /// Runs `f` on what shows. It may look, scroll and select, not edit.
    pub(super) fn seen<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        if !self.follow() {
            return f(self);
        }
        self.core.search_stale();
        let Some(mut p) = self.proposed.take() else {
            return f(self);
        };
        // What was found is that of the document.
        let find = self.core.find.take();
        std::mem::swap(&mut self.core, &mut p.core);
        self.core.find = find;
        let r = f(self);
        let find = self.core.find.take();
        std::mem::swap(&mut self.core, &mut p.core);
        self.core.find = find;
        self.proposed = Some(p);
        r
    }

    /// Runs `f` on the document, scrolled to where the copy is.
    pub(super) fn behind(&mut self, f: impl FnOnce(&mut Self)) {
        let p = self.proposed.take();
        if let Some(p) = &p {
            self.core.go_where(&p.core);
            self.core.settle();
        }
        f(self);
        self.proposed = p;
    }

    /// A place of what shows in the document: one in something new is at
    /// the end of what is before it.
    pub(super) fn place_behind(&self, p: Pos) -> Pos {
        let face = self.face();
        let mut at = p;
        while self.core.doc.paragraph(at.block).is_none() {
            let Some(b) = face.prev_para(at.block) else {
                break;
            };
            at = Pos::new(b, face.para_text(b).len());
        }
        self.core.valid(face.real_at(at))
    }

    /// The object of the document at a place of what shows; none when it is
    /// only proposed.
    pub(super) fn object_behind(&self, p: Pos) -> Option<Pos> {
        let face = self.face();
        let new = face.doc.paragraph(p.block)?.text.format_at(p.offset);
        if new.is_some_and(is_new) {
            return None;
        }
        let at = face.real_at(p);
        self.core.object(at).is_some().then_some(at)
    }

    pub(super) fn place_shown(&self, p: Pos) -> Pos {
        let face = self.face();
        match self.proposed.as_ref().is_some_and(|p| p.open) {
            true => face.valid(face.shown_at(p)),
            false => p,
        }
    }

    /// Does with what shows what a click does, `f`, and goes to the same
    /// place in the document.
    pub(super) fn press(&mut self, f: impl Fn(&mut Self)) {
        let (sel, upstream, opened, formula) = self.seen(|e| {
            f(e);
            let now = (e.core.sel, e.core.upstream, e.core.editing, e.in_equation());
            if e.core.editing.is_some() {
                e.core.leave_header();
            }
            e.core.equation.close();
            now
        });
        let inside = match opened.map(|o| o.place) {
            _ if formula => return self.behind(f),
            Some(Place::Header(_)) => return self.behind(f),
            Some(Place::Note(id)) => self.core.enter_note(id),
            Some(Place::Box(id)) => self.core.enter_box(id),
            None => false,
        };
        if inside {
            self.core.sel = Selection {
                anchor: self.core.valid(sel.anchor),
                head: self.core.valid(sel.head),
            };
            self.after_move();
            return;
        }
        self.core.sel = Selection {
            anchor: self.place_behind(sel.anchor),
            head: self.place_behind(sel.head),
        };
        self.after_move();
        self.core.upstream = upstream;
        // It is in view already.
        let to = |p| self.place_shown(p);
        let shown = Selection {
            anchor: to(self.core.sel.anchor),
            head: to(self.core.sel.head),
        };
        if let Some(p) = &mut self.proposed {
            p.sel = self.core.sel;
            (p.core.sel, p.core.upstream) = (shown, upstream);
        }
    }

    /// A double click in the space of a header or footer of what shows.
    pub(super) fn header_behind(&mut self, at: Point) -> bool {
        let found = self.seen(|e| {
            e.core.settle();
            let y = e.core.view_top() + f64::from(at.y);
            let other = e.core.box_under(at).is_some() || e.core.note_space(at.x, y).is_some();
            e.core.header_space(y).filter(|_| !other)
        });
        let Some((page, kind)) = found else {
            return false;
        };
        self.behind(|e| {
            let last = e.core.pages_total().saturating_sub(1);
            e.edit_header(page.min(last), kind);
            e.core.reveal();
        });
        true
    }

    /// Notes where the caret is drawn, so that its line stays there when
    /// the copy goes or comes.
    pub(super) fn note_caret(&mut self) {
        if let Some(p) = self.proposed.as_mut().filter(|p| p.open) {
            p.caret = p.core.caret_top();
        }
    }

    // ---- What the page puts beside the text ----

    /// The proposals in view, by their place.
    pub fn proposal_spots(&mut self) -> Vec<ProposalSpot> {
        if !self.follow() {
            return Vec::new();
        }
        let Some(p) = &mut self.proposed else {
            return Vec::new();
        };
        let c = &mut p.core;
        c.settle();
        let (top, high) = (c.view_top(), f64::from(c.view_height));
        let mut out = Vec::new();
        for (card, blocks) in &p.cards {
            let mut parts: Vec<(f32, f32)> = Vec::new();
            let mut y = None;
            for b in blocks {
                let Some(i) = c.item_of(*b) else { continue };
                let (from, to) = match c.columned {
                    // The place of an item is that in one long column.
                    true if !parts.is_empty() => break,
                    true => {
                        let (_, y, h) = c.caret(Pos::new(*b, 0), false);
                        (y - top, y - top + f64::from(h))
                    }
                    false => {
                        let from = c.item_top(i) - top;
                        (from, from + c.heights.get(i))
                    }
                };
                if from >= high {
                    break;
                }
                if to <= 0.0 || c.is_unseen(*b) {
                    continue;
                }
                if y.is_none() {
                    let line = match c.doc.paragraph(*b) {
                        Some(_) => c.caret(Pos::new(*b, 0), false).1 - top,
                        None => from,
                    };
                    y = Some(line.max(0.0) as f32);
                }
                let part = (from as f32, to as f32);
                if parts.last() != Some(&part) {
                    parts.push(part);
                }
            }
            if let Some(y) = y {
                out.push(ProposalSpot {
                    card: *card,
                    y,
                    parts,
                });
            }
        }
        out.sort_by(|a, b| a.y.total_cmp(&b.y));
        out
    }

    /// Scrolls to a proposal. False when it has no place on the page.
    pub fn go_to_proposal(&mut self, card: u64) -> bool {
        let shows = self.follow();
        let Some(p) = &self.proposed else {
            return false;
        };
        let blocks = p.cards.iter().find(|c| c.0 == card).map(|c| c.1.clone());
        let go = |c: &mut Core<S>, blocks: &[BlockId]| {
            c.sync();
            let there = blocks.iter().find(|b| c.item_of(**b).is_some());
            let Some(b) = there.copied() else {
                return false;
            };
            let high = f64::from(c.view_height);
            // What is laid out on the way there has other heights than
            // thought, and may move it out of view again.
            for _ in 0..6 {
                c.settle();
                let y = match c.doc.paragraph(b) {
                    Some(_) => c.caret(Pos::new(b, 0), false).1,
                    None => c.item_of(b).map_or(0.0, |i| c.item_top(i)),
                };
                let now = y - c.view_top();
                if now >= 0.0 && now + 60.0 <= high {
                    break;
                }
                c.scroll_by(now - high / 4.0);
            }
            true
        };
        let blocks = blocks.unwrap_or_default();
        match &mut self.proposed {
            Some(p) if shows => go(&mut p.core, &blocks),
            _ => go(&mut self.core, &blocks),
        }
    }

    /// The text of a paragraph as it shows, and what to check of it.
    pub fn proof_shown(&mut self, block: BlockId) -> Option<(String, ProofText)> {
        self.seen(|e| {
            let raw = e.core.doc.paragraph(block)?.text.text.clone();
            Some((raw, e.proof_text(block)?))
        })
    }
}

#[cfg(test)]
#[path = "proposals_tests.rs"]
mod tests;
