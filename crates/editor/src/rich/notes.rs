//! Footnotes at the bottom of the page and endnotes after the text.
//!
//! Every note is a flow of its own, laid out like a header. A line that
//! refers to a footnote takes the note's height from the bottom of its
//! page: see [`Pages::foot`].

use ed_model::doc::{BlockId, Container, NoteId, NoteKind, Pos};
use ed_model::doc_ops::DocOp;
use ed_render::{Item, Point};
use ed_text::Shaper;

use super::core::{Core, Geom};
use super::edit::Plan;
use super::pages::{Anchor, Editing, Flow, Part, Place};
use super::paint::{Layers, SEPARATOR, fade};
use super::para::Pages;
use super::{DocEditor, Selection};

/// Above the first note, with the line that sets it apart.
pub(crate) const NOTE_GAP: f64 = 14.0;
const LINE_WIDTH: f32 = 192.0;

/// A note's place on the page: absolute top, and height.
pub(crate) type Placed = (NoteId, f64, f64);

/// The place of a box `h` tall at `y` with notes `foot` tall; `pages` then
/// has them at the bottom of the page it went to.
pub(crate) fn fit_with_notes(pages: &mut Pages, y: f64, h: f64, foot: f64) -> f64 {
    if foot <= 0.0 {
        return pages.fit(y, h);
    }
    let with = |p: usize| {
        let held = if pages.foot.0 == p { pages.foot.1 } else { 0.0 };
        let gap = if held > 0.0 { 0.0 } else { NOTE_GAP };
        // Notes taller than that run off the page rather than push the text
        // that refers to them away for good.
        let most = (pages.height - pages.top - pages.bottom) * 0.6;
        let foot = (p, (held + gap + foot).min(most.max(held)));
        Pages { foot, ..*pages }
    };
    let here = with(pages.page_of(y));
    let at = here.fit(y, h);
    let page = pages.page_of(at);
    *pages = with(page);
    at
}

impl<S: Shaper> Core<S> {
    pub(crate) fn has_notes(&self, kind: NoteKind) -> bool {
        self.note_refs.iter().any(|(id, _)| id.kind == kind)
    }

    /// Runs `f` with a note in the fields, laid out as `part` says.
    pub(crate) fn in_note<R>(
        &mut self,
        id: NoteId,
        part: &Part,
        top: f64,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let mut flow = self.note_flows.remove(&id).unwrap_or_else(|| {
            let sheet = part.sheet;
            Flow::new(Container::Note(id), sheet.left, sheet.column)
        });
        if flow.parts[0] != *part {
            flow.parts = vec![part.clone()];
            flow.items.iter_mut().for_each(|i| i.placed = None);
        }
        flow.anchor = Anchor::Top(top);
        self.swap_flow(&mut flow);
        if self.items.is_empty() {
            self.lay_out_story();
        } else {
            (0..self.items.len()).for_each(|i| self.ensure_item(i));
        }
        let r = f(self);
        self.swap_flow(&mut flow);
        self.note_flows.insert(id, flow);
        r
    }

    fn note_height(&mut self, id: NoteId, column: f32) -> f64 {
        if let Some(f) = self.note_flows.get(&id)
            && f.parts[0].sheet.column == column
        {
            return f.heights.total();
        }
        let part = Part::endless(0.0, column);
        self.in_note(id, &part, 0.0, |c| c.heights.total())
    }

    /// The footnotes paragraph `id` refers to: where, and how tall they are.
    pub(crate) fn feet(&mut self, id: BlockId, column: f32) -> Vec<(usize, f64)> {
        let Some(p) = self.doc.paragraph(id) else {
            return Vec::new();
        };
        if p.text.objects.is_empty() || self.note_refs.is_empty() {
            return Vec::new();
        }
        let notes = footnotes(p).collect::<Vec<_>>();
        notes
            .into_iter()
            .map(|(at, id)| (at, self.note_height(id, column)))
            .collect()
    }

    /// Lays out what is above the first visible line on its page, whose
    /// notes may be in view.
    pub(crate) fn settle_page(&mut self) {
        if !self.has_notes(NoteKind::Footnote) {
            return;
        }
        for _ in 0..2 {
            let page = self.page_of(self.view_top());
            let first = self
                .heights
                .find((self.page_top(page) - self.base()).max(0.0));
            let first = first.saturating_sub(1);
            (first..self.scroll_item).for_each(|i| self.ensure_item(i));
        }
    }

    /// The footnotes at the bottom of `page`, from the body.
    fn page_notes(&mut self, page: usize) -> Vec<NoteId> {
        let (from, to) = (
            self.page_top(page),
            self.page_top(page) + { self.page_sheet(page).pages.height },
        );
        let first = self.heights.find((from - self.base()).max(0.0));
        let mut out = Vec::new();
        for i in first.saturating_sub(1)..self.items.len() {
            let top = self.item_top(i);
            if top >= to {
                break;
            }
            let id = self.items[i].id;
            let mut add = |b: BlockId, line: &dyn Fn(usize) -> f64| {
                let Some(p) = self.doc.paragraph(b).filter(|p| !p.text.objects.is_empty()) else {
                    return;
                };
                for (at, note) in footnotes(p) {
                    let y = line(at);
                    if y >= from && y < to {
                        out.push(note);
                    }
                }
            };
            match &self.items[i].geom {
                Some(Geom::Para) => {
                    if let Some(l) = self.layouts.get(&id) {
                        add(id, &|at| top + l.lines[l.line_index(at, false)].top as f64);
                    }
                }
                Some(Geom::Table(g)) => {
                    for b in self.table_paras(id) {
                        let row = g.places.get(&b).map_or(0, |p| p.0);
                        add(b, &|_| top + g.rows[row].top as f64);
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// The footnotes on `page` and where they are.
    pub(crate) fn page_feet(&mut self, page: usize) -> Vec<Placed> {
        if !self.has_notes(NoteKind::Footnote) {
            return Vec::new();
        }
        let sheet = self.page_sheet(page);
        self.in_body(|c| {
            let notes = c.page_notes(page);
            let mut out: Vec<Placed> = Vec::new();
            let mut y = 0.0;
            for id in notes {
                let h = c.note_height(id, sheet.column);
                out.push((id, y, h));
                y += h;
            }
            let top = sheet.pages.text_bottom(page) - y;
            out.iter_mut().for_each(|n| n.1 += top);
            out
        })
    }

    /// How endnotes are laid out: like the text at the end.
    fn end_part(&self) -> Part {
        let parts = self.body_parts();
        let items = self.body.as_ref().map_or(&self.items, |b| &b.items);
        let mut part = parts[parts.len() - 1].clone();
        part.sheet.pages.foot = items.last().map_or((0, 0.0), |i| i.foot);
        part
    }

    /// Finds where the endnotes are, when the end is near the view or
    /// `all` is to be known.
    pub(crate) fn place_endnotes(&mut self, all: bool) {
        if !self.has_notes(NoteKind::Endnote) {
            self.endnotes.clear();
            self.tail = 0.0;
            return;
        }
        let end = self.body_base() + self.body_heights().total();
        if !all && !self.endnotes.is_empty() && end > self.view_top() + self.view_height as f64 {
            return;
        }
        let part = self.end_part();
        let kind = |n: &&(NoteId, BlockId)| n.0.kind == NoteKind::Endnote;
        let ids: Vec<NoteId> = self.note_refs.iter().filter(kind).map(|n| n.0).collect();
        let mut y = part.sheet.pages.fit(end, NOTE_GAP + 20.0) + NOTE_GAP;
        self.endnotes.clear();
        for id in ids {
            let h = self.in_note(id, &part, y, |c| c.heights.total());
            self.endnotes.push((id, y, h));
            y += h;
        }
        self.tail = y - end;
    }

    /// The note at absolute `y`.
    pub(crate) fn note_space(&mut self, y: f64) -> Option<(NoteId, usize)> {
        let holds = |n: &&Placed| n.1 <= y && y < n.1 + n.2;
        if let Some(n) = self.endnotes.iter().find(holds) {
            return Some((n.0, self.page_of(y)));
        }
        let page = self.page_of(y);
        if page >= self.pages_total() || self.header_space(y).is_some() {
            return None;
        }
        let feet = self.page_feet(page);
        feet.iter().find(holds).map(|n| (n.0, page))
    }

    /// The page a note is on, and its top.
    pub(crate) fn note_place(&mut self, id: NoteId) -> Option<(usize, f64)> {
        if id.kind == NoteKind::Endnote {
            self.place_endnotes(self.endnotes.is_empty());
            let found = self.endnotes.iter().find(|n| n.0 == id)?;
            return Some((self.page_of(found.1), found.1));
        }
        let block = self.note_refs.iter().find(|n| n.0 == id)?.1;
        let at = footnotes(self.doc.paragraph(block)?).find(|n| n.1 == id)?.0;
        let y = self.in_body(|c| c.caret(Pos::new(block, at), false).1);
        let page = self.page_of(y);
        // In a table the notes are where the row starts.
        [page, page.saturating_sub(1)].into_iter().find_map(|p| {
            let feet = self.page_feet(p);
            feet.iter().find(|n| n.0 == id).map(|n| (p, n.1))
        })
    }

    /// The sheet the note being edited is on.
    pub(crate) fn note_part(&self, id: NoteId, page: usize) -> Part {
        match id.kind {
            NoteKind::Footnote => {
                let sheet = self.page_sheet(page);
                Part::endless(sheet.left, sheet.column)
            }
            NoteKind::Endnote => self.end_part(),
        }
    }

    pub(crate) fn enter_note(&mut self, id: NoteId) -> bool {
        self.sync();
        self.leave_header();
        self.settle();
        let Some((page, top)) = self.note_place(id) else {
            return false;
        };
        let part = self.note_part(id, page);
        let mut flow = Flow::new(Container::Note(id), part.sheet.left, part.sheet.column);
        flow.parts = vec![part];
        flow.anchor = Anchor::Top(top);
        self.swap_flow(&mut flow);
        self.lay_out_story();
        let place = Place::Note(id);
        self.start_editing(flow, Editing { place, page });
        true
    }

    /// The footnotes of `page` and the endnotes in view.
    pub(crate) fn paint_notes(&mut self, pages: &[usize], view_top: f64, out: &mut Layers) {
        if self.note_refs.is_empty() {
            return;
        }
        let bottom = view_top + self.view_height as f64;
        for &p in pages {
            let feet = self.page_feet(p);
            if let Some(first) = feet.first() {
                self.paint_separator(p, first.1 - NOTE_GAP * 0.5 - view_top, out);
            }
            for (id, y, h) in feet {
                if y < bottom && y + h > view_top {
                    self.paint_note(id, p, y, view_top, out);
                }
            }
        }
        let ends = self.endnotes.clone();
        if let Some(first) = ends.first().filter(|n| n.1 - NOTE_GAP < bottom) {
            let page = self.page_of(first.1 - NOTE_GAP);
            self.paint_separator(page, first.1 - NOTE_GAP * 0.5 - view_top, out);
        }
        for (id, y, h) in ends {
            if y < bottom && y + h > view_top {
                self.paint_note(id, self.page_of(y), y, view_top, out);
            }
        }
    }

    fn paint_separator(&self, page: usize, y: f64, out: &mut Layers) {
        let sheet = self.page_sheet(page);
        let (x, y) = (sheet.left, y as f32);
        out.back.push(Item::Line {
            from: Point { x, y },
            to: Point {
                x: x + LINE_WIDTH.min(sheet.column),
                y,
            },
            width: 1.0,
            color: SEPARATOR,
        });
    }

    fn paint_note(&mut self, id: NoteId, page: usize, y: f64, view_top: f64, out: &mut Layers) {
        if self.story == Container::Note(id) {
            return self.paint_flow(0, view_top, true, out);
        }
        let mut layers = Layers::default();
        let part = self.note_part(id, page);
        self.in_note(id, &part, y, |c| {
            c.paint_flow(0, view_top, false, &mut layers)
        });
        if self.editing.is_some() && !self.printing {
            fade(&mut layers.text);
        }
        out.append(layers);
    }
}

fn footnotes(p: &ed_model::doc::Paragraph) -> impl Iterator<Item = (usize, NoteId)> {
    p.text.objects_at().filter_map(|(at, o)| match o.anchor()? {
        ed_model::doc::Anchor::Note(id) if id.kind == NoteKind::Footnote => Some((at, id)),
        _ => None,
    })
}

impl<S: Shaper> DocEditor<S> {
    /// The note whose text is being edited.
    pub fn note_open(&self) -> Option<NoteId> {
        match self.core.editing?.place {
            Place::Note(id) => Some(id),
            Place::Header(_) => None,
        }
    }

    /// Whether a note can refer to the place of the caret.
    pub fn can_add_note(&self) -> bool {
        self.core.story == Container::Body
    }

    /// Puts a note at the caret, or after the selection, and goes to its
    /// text.
    pub fn add_note(&mut self, kind: NoteKind) -> Option<NoteId> {
        if !self.can_add_note() {
            return None;
        }
        self.history.end_merge();
        let at = self.core.ordered().1;
        let (id, mut ops) = self.core.doc.add_note(kind, at, "").ok()?;
        for op in &mut ops {
            if let DocOp::InsertText { text, .. } = op {
                for s in &mut text.spans {
                    s.format = self.core.fresh(&s.format);
                }
            }
        }
        let after = Pos::new(at.block, at.offset + ed_model::doc::OBJECT.len_utf8());
        let label = match kind {
            NoteKind::Footnote => "Footnote",
            NoteKind::Endnote => "Endnote",
        };
        self.run(label, None, Plan::at(ops, after)).ok()?;
        self.core.sync();
        self.go_to_note(id);
        Some(id)
    }

    /// Edits the text of a note.
    pub fn go_to_note(&mut self, id: NoteId) -> bool {
        self.close_header();
        if !self.core.enter_note(id) {
            return false;
        }
        self.history.end_merge();
        if let Some(last) = self.core.last_para() {
            let p = Pos::new(last, self.core.para_text(last).len());
            self.core.sel = Selection { anchor: p, head: p };
        }
        self.core.reveal();
        true
    }

    /// Goes from a note's text back to where it is referred to.
    pub fn go_to_reference(&mut self) -> bool {
        let Some(id) = self.note_open() else {
            return false;
        };
        self.close_header();
        let refs = self.core.doc.note_refs(id.kind);
        let Some(r) = refs.iter().find(|r| r.id == id) else {
            return false;
        };
        let after = Pos::new(r.at.block, r.at.offset + ed_model::doc::OBJECT.len_utf8());
        self.select_range(after, after);
        self.core.reveal();
        true
    }
}
