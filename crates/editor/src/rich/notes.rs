//! Footnotes at the bottom of the page and endnotes after the text.
//!
//! Every note is a flow of its own, laid out like a header. A line that
//! refers to a footnote takes the note's height from the bottom of its
//! page: see [`Pages::foot`]. What does not fit there goes on at the bottom
//! of the next pages: see [`Pages::note`].

use std::sync::Arc;

use ed_model::doc::{BlockId, Container, NoteId, NoteKind, NoteRef, NoteSetup, OBJECT, Pos};
use ed_model::doc_ops::DocOp;
use ed_render::{Item, Point};
use ed_text::Shaper;

use super::core::{Core, Geom};
use super::edit::Plan;
use super::pages::{Anchor, Editing, Flow, Part, Place};
use super::paint::{Layers, SEPARATOR, fade};
use super::para::{Foot, NoteSpan, Pages};
use super::{DocEditor, Selection};

/// Above the first note, with the line that sets it apart.
pub(crate) const NOTE_GAP: f64 = 14.0;
const LINE_WIDTH: f32 = 192.0;

/// An endnote's place: absolute top, and height.
pub(crate) type Placed = (NoteId, f64, f64);

/// Where the lines of a note end, from its top, when it is on one page.
pub(crate) type NoteLines = Arc<[f32]>;

/// A footnote where it is on the pages.
#[derive(Clone)]
pub(crate) struct NoteBox {
    pub id: NoteId,
    /// Absolute.
    pub top: f64,
    pub height: f64,
    /// The pages it is laid out on.
    pub part: Part,
}

/// The footnotes of one page.
struct PageFoot {
    page: usize,
    /// What notes of the pages before it take.
    before: Foot,
    foot: Foot,
    /// Referred to on this page, and their height on one page.
    notes: Vec<(NoteId, f64)>,
    /// How many of them end on this page.
    whole: usize,
}

fn tall(notes: &[NoteLines]) -> f64 {
    notes
        .iter()
        .map(|n| f64::from(n.last().copied().unwrap_or(0.0)))
        .sum()
}

/// The height of the tallest line.
fn tallest(notes: &[NoteLines]) -> f64 {
    let line = |n: &NoteLines| {
        let starts = std::iter::once(&0.0).chain(n.iter());
        starts
            .zip(n.iter())
            .fold(0.0, |l, (a, b)| f32::max(l, b - a))
    };
    notes.iter().map(line).fold(0.0, f32::max).into()
}

impl Pages {
    /// The room taken on page `p` when `notes` are added to it under text
    /// that ends at `below`; `None` when not even a line of them fits.
    fn with_notes(&self, p: usize, below: f64, notes: &[NoteLines]) -> Option<Foot> {
        let mut f = self.foot_on(p);
        let all = tall(notes);
        if f.over > 0.0 {
            f.over += all;
            f.open += notes.len();
            return Some(f);
        }
        let gap = if f.held > 0.0 { 0.0 } else { NOTE_GAP };
        let room = self.page_bottom(p) - f.held - gap - below;
        if all <= room + 1e-6 {
            f.held += gap + all;
            return Some(f);
        }
        let (mut fits, mut whole, mut above) = (0.0, 0, 0.0);
        for n in notes {
            let ends = |y: &&f32| above + f64::from(**y) <= room;
            let last = n.iter().take_while(ends).last();
            fits = last.map_or(fits, |y| above + f64::from(*y));
            whole += usize::from(last == n.last());
            above += tall(std::slice::from_ref(n));
        }
        (fits > 0.0).then_some(Foot {
            page: p,
            held: f.held + gap + fits,
            over: all - fits,
            line: tallest(notes),
            open: notes.len() - whole,
        })
    }
}

/// Puts `notes` on page `p` under text that ends at `below`, or on the pages
/// after it if there is no room. Returns how many end on the page.
pub(crate) fn hold(pages: &mut Pages, p: usize, below: f64, notes: &[NoteLines]) -> usize {
    let before = pages.foot_on(p);
    pages.foot = pages.with_notes(p, below, notes).unwrap_or(Foot {
        over: tall(notes),
        line: tallest(notes),
        open: notes.len(),
        ..before
    });
    match before.over > 0.0 {
        true => 0,
        false if pages.foot.over > 0.0 => notes.len() - pages.foot.open,
        false => notes.len(),
    }
}

/// The place of a box `h` tall at `y` that refers to `notes`; `pages` then
/// has them at the bottom of the page it went to.
pub(crate) fn fit_with_notes(pages: &mut Pages, y: f64, h: f64, notes: &[NoteLines]) -> f64 {
    let at = pages.fit(y, h);
    if notes.is_empty() {
        return at;
    }
    let p = pages.page_of(at);
    let next = pages.text_top(p + 1);
    // Text and at least one line of its notes belong together.
    let moves = pages.with_notes(p, at + h, notes).is_none()
        && at > pages.text_top(p) + 1e-6
        && pages.with_notes(p + 1, next + h, notes).is_some();
    let (p, at) = if moves { (p + 1, next) } else { (p, at) };
    hold(pages, p, at + h, notes);
    at
}

impl<S: Shaper> Core<S> {
    /// Whether there are footnotes, and pages to have them at the bottom of.
    fn has_feet(&self) -> bool {
        let pages = &self.body_parts()[0].sheet.pages;
        pages.height.is_finite() && self.has_notes(NoteKind::Footnote)
    }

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

    /// The lines of a note in a column, as if it was on one page.
    fn note_lines(&mut self, id: NoteId, column: f32) -> NoteLines {
        if let Some((width, lines)) = self.note_sizes.get(&id)
            && *width == column
        {
            return lines.clone();
        }
        let part = Part::endless(0.0, column);
        let lines: Vec<f32> = self.in_note(id, &part, 0.0, |c| {
            let mut out = Vec::new();
            for i in 0..c.items.len() {
                let top = c.item_top(i) as f32;
                let ends = match &c.items[i].geom {
                    Some(Geom::Table(g)) => g.rows.iter().map(|r| r.top + r.height).collect(),
                    Some(Geom::Para) => {
                        let l = c.layouts.get(&c.items[i].id);
                        let lines = l.map_or(&[][..], |l| &l.lines);
                        lines.iter().map(|l| l.top + l.height).collect()
                    }
                    _ => Vec::new(),
                };
                out.extend(ends.into_iter().map(|y| top + y));
            }
            // The last has the space after the note.
            out.pop();
            out.push(c.heights.total() as f32);
            out
        });
        let lines: NoteLines = lines.into();
        self.note_sizes.insert(id, (column, lines.clone()));
        lines
    }

    /// The footnotes paragraph `id` refers to: where, and their lines.
    pub(crate) fn feet(&mut self, id: BlockId, column: f32) -> Vec<(usize, NoteLines)> {
        if self.story == Container::Body && !self.has_feet() {
            return Vec::new();
        }
        let Some(p) = self.doc.paragraph(id) else {
            return Vec::new();
        };
        if p.text.objects.is_empty() || self.note_refs.is_empty() || self.story != Container::Body {
            return Vec::new();
        }
        let notes = footnotes(p).collect::<Vec<_>>();
        notes
            .into_iter()
            .map(|(at, id)| (at, self.note_lines(id, column)))
            .collect()
    }

    /// Lays out what is above the first visible line on its page and the
    /// one before, whose notes may be in view.
    pub(crate) fn settle_page(&mut self) {
        if !self.has_feet() {
            return;
        }
        for _ in 0..2 {
            let page = self.page_of(self.view_top()).saturating_sub(1);
            let first = self
                .heights
                .find((self.page_top(page) - self.base()).max(0.0));
            let first = first.saturating_sub(1);
            (first..self.scroll_item).for_each(|i| self.ensure_item(i));
        }
    }

    /// The footnotes that page `page` of the body, which is in the fields,
    /// refers to and has.
    fn page_foot(&mut self, page: usize) -> PageFoot {
        let mut pages = self.strip_sheet(page).pages;
        let from = pages.page_top(page);
        let to = from + pages.height;
        let at = from - self.base();
        let start = match at >= self.heights.total() {
            true => self.items.len(),
            false => self.heights.find(at.max(0.0)),
        };
        if let Some(i) = start.checked_sub(1) {
            self.ensure_item(i);
            pages.foot = self.items[i].foot;
        }
        let mut before = None;
        let mut notes = Vec::new();
        let mut whole = 0;
        for i in start..self.items.len() {
            self.ensure_item(i);
            let top = self.item_top(i);
            if top >= to {
                break;
            }
            for (ids, lines, p, below) in self.item_notes(i, top, &pages) {
                if p > page {
                    break;
                }
                if p == page {
                    before.get_or_insert_with(|| pages.foot_on(page));
                }
                let done = hold(&mut pages, p, below, &lines);
                if p == page {
                    whole += done;
                    let heights = lines.iter().map(|l| tall(std::slice::from_ref(l)));
                    notes.extend(ids.into_iter().zip(heights));
                }
            }
        }
        let foot = pages.foot_on(page);
        PageFoot {
            page,
            before: before.unwrap_or(foot),
            foot,
            notes,
            whole,
        }
    }

    /// What of item `i` refers to footnotes: these, their lines, and the
    /// page and the bottom of the text they are under.
    fn item_notes(
        &self,
        i: usize,
        top: f64,
        pages: &Pages,
    ) -> Vec<(Vec<NoteId>, Vec<NoteLines>, usize, f64)> {
        let id = self.items[i].id;
        let mut out: Vec<(Vec<NoteId>, Vec<NoteLines>, usize, f64)> = Vec::new();
        let ids = |b: BlockId| self.doc.paragraph(b).into_iter().flat_map(footnotes);
        match &self.items[i].geom {
            Some(Geom::Para) => {
                let Some(l) = self.layouts.get(&id).filter(|l| !l.feet.is_empty()) else {
                    return out;
                };
                let mut last = None;
                for ((at, note), (_, lines)) in ids(id).zip(&l.feet) {
                    let k = l.line_index(at, false);
                    if last != Some(k) {
                        let y = top + l.lines[k].top as f64;
                        let below = y + l.lines[k].height as f64;
                        out.push((Vec::new(), Vec::new(), pages.page_of(y), below));
                        last = Some(k);
                    }
                    if let Some(o) = out.last_mut() {
                        o.0.push(note);
                        o.1.push(lines.clone());
                    }
                }
            }
            Some(Geom::Table(g)) if !g.feet.is_empty() => {
                let mut rows = vec![Vec::new(); g.rows.len()];
                for b in self.table_paras(id) {
                    if let Some(p) = g.places.get(&b) {
                        rows[p.0].extend(ids(b).map(|n| n.1));
                    }
                }
                for ((r, ids), lines) in rows.into_iter().enumerate().zip(&g.feet) {
                    if !ids.is_empty() {
                        let y = top + g.rows[r].top as f64;
                        let below = y + g.rows[r].height as f64;
                        let on = if g.rows[r].split { below - 1e-6 } else { y };
                        out.push((ids, lines.clone(), pages.page_of(on), below));
                    }
                }
            }
            _ => {}
        }
        out
    }

    /// The footnotes on `page`, those from the pages before it first.
    pub(crate) fn page_feet(&mut self, page: usize) -> Vec<NoteBox> {
        if !self.has_feet() {
            return Vec::new();
        }
        let pages = self.strip_sheet(page).pages;
        let from = pages.page_top(page);
        let to = from + pages.height;
        let mut out = self.in_body(|c| c.note_boxes(page));
        out.retain(|n| n.top < to && n.top + n.height > from);
        out
    }

    /// The footnotes on `page` and all that `page` refers to, which may
    /// begin on later pages, below longer ones.
    fn note_boxes(&mut self, page: usize) -> Vec<NoteBox> {
        let mut chain = vec![self.page_foot(page)];
        // Back to where the notes start that go on here.
        while chain[0].page > 0 && {
            let first = &chain[0];
            let goes_on = first.before.held > 0.0;
            goes_on && (first.page == page || first.before.over > 0.0)
        } {
            chain.insert(0, self.page_foot(chain[0].page - 1));
        }
        let start = &chain[0];
        if chain
            .iter()
            .all(|p| p.foot.held <= 0.0 && p.notes.is_empty())
        {
            return Vec::new();
        }
        let pages = self.strip_sheet(start.page).pages;
        // Where the notes a page refers to begin, below those from before.
        let begin = |p: &PageFoot| {
            let above = (p.before.held - NOTE_GAP).max(0.0);
            pages.page_bottom(p.page) - (p.foot.held - NOTE_GAP).max(0.0) + above
        };
        let mut y = begin(start);
        let skipped = if start.page < page { start.whole } else { 0 };
        y += start.notes[..skipped].iter().map(|n| n.1).sum::<f64>();
        let sheet = self.strip_sheet(page);
        let mut out = Vec::new();
        let mut k = 0;
        while k < chain.len() && chain[k].page <= page {
            let (on, whole) = (chain[k].page, chain[k].whole);
            let notes = chain[k].notes.clone();
            // The same place whichever page is asked for: the room for notes
            // from before is not exactly what they take.
            if k > 0 && chain[k].before.over <= 0.0 {
                y = begin(&chain[k]);
            }
            for (n, (id, _)) in notes.into_iter().enumerate() {
                if k == 0 && n < skipped {
                    continue;
                }
                let mut last = k;
                if n >= whole {
                    // Up to the page where all that is left has room.
                    last += 1;
                    loop {
                        if last == chain.len() {
                            let next = self.page_foot(chain[last - 1].page + 1);
                            chain.push(next);
                        }
                        if chain[last].before.over <= 0.0 {
                            break;
                        }
                        last += 1;
                    }
                }
                let last = &chain[last];
                let mut part = Part::endless(sheet.left, sheet.column);
                part.sheet.pages = Pages {
                    foot: Foot::default(),
                    note: Some(NoteSpan {
                        first: pages.page_of(y - 1e-3).max(on),
                        last: last.page,
                        held: last.foot.held,
                    }),
                    ..self.strip_sheet(page).pages
                };
                let height = self.in_note(id, &part, y, |c| c.heights.total());
                out.push(NoteBox {
                    id,
                    top: y,
                    height,
                    part,
                });
                y += height;
            }
            k += 1;
        }
        out
    }

    /// How endnotes are laid out: like the text at the end.
    fn end_part(&self) -> Part {
        let parts = self.body_parts();
        let items = self.body.as_ref().map_or(&self.items, |b| &b.items);
        let mut part = parts[parts.len() - 1].clone();
        part.sheet.pages.foot = items.last().map_or(Foot::default(), |i| i.foot);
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
        if !all
            && !self.columned
            && !self.endnotes.is_empty()
            && end > self.view_top() + self.view_height as f64
        {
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

    /// The note at a place on the paper, absolute `y`.
    pub(crate) fn note_space(&mut self, x: f32, y: f64) -> Option<(NoteId, usize)> {
        let none = self.page_of(y) >= self.pages_total() || self.header_space(y).is_some();
        let y = self.to_flow(x, y).1;
        let holds = |n: &&Placed| n.1 <= y && y < n.1 + n.2;
        if let Some(n) = self.endnotes.iter().find(holds) {
            return Some((n.0, self.strip_of(y)));
        }
        let page = self.strip_of(y);
        if none {
            return None;
        }
        if !self.has_feet() {
            return None;
        }
        let foot = self.in_body(|c| c.page_foot(page)).foot;
        if y < self.strip_sheet(page).pages.page_bottom(page) - foot.held {
            return None;
        }
        let feet = self.page_feet(page);
        let holds = |n: &&NoteBox| n.top <= y && y < n.top + n.height;
        feet.iter().find(holds).map(|n| (n.id, page))
    }

    /// The page a note starts on, its top, and the pages it is laid out on.
    pub(crate) fn note_place(&mut self, id: NoteId) -> Option<(usize, f64, Part)> {
        if id.kind == NoteKind::Endnote {
            self.place_endnotes(self.endnotes.is_empty());
            let found = self.endnotes.iter().find(|n| n.0 == id)?;
            return Some((self.strip_of(found.1), found.1, self.end_part()));
        }
        let block = self.note_refs.iter().find(|n| n.0 == id)?.1;
        let at = footnotes(self.doc.paragraph(block)?).find(|n| n.1 == id)?.0;
        let y = self.in_body(|c| c.flow_caret(Pos::new(block, at), false).1);
        let page = self.strip_of(y);
        // In a table the notes are where the row ends.
        [page, page + 1].into_iter().find_map(|p| {
            let feet = self.in_body(|c| c.note_boxes(p));
            let found = feet.into_iter().find(|n| n.id == id)?;
            Some((self.strip_of(found.top), found.top, found.part))
        })
    }

    pub(crate) fn enter_note(&mut self, id: NoteId) -> bool {
        self.sync();
        self.leave_header();
        self.settle();
        let Some((page, top, part)) = self.note_place(id) else {
            return false;
        };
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
        let (seen, bottom) = self.seen(view_top);
        let mut painted = Vec::new();
        for &p in pages {
            let feet = self.page_feet(p);
            if feet.is_empty() {
                continue;
            }
            let here = self.in_body(|c| c.page_foot(p));
            if here.foot.held > 0.0 {
                let bottom = self.strip_sheet(p).pages.page_bottom(p);
                let y = bottom - here.foot.held + NOTE_GAP * 0.5 - view_top;
                // A line across the text says that they go on.
                self.paint_separator(p, y, here.before.held > 0.0, out);
            }
            for n in feet {
                let in_view = n.top < bottom && n.top + n.height > seen;
                if in_view && !painted.contains(&n.id) {
                    painted.push(n.id);
                    self.paint_note(n.id, n.part, n.top, view_top, out);
                }
            }
        }
        let ends = self.endnotes.clone();
        if let Some(first) = ends
            .first()
            .filter(|n| n.1 - NOTE_GAP < bottom && n.1 >= seen)
        {
            let page = self.strip_of(first.1 - NOTE_GAP);
            self.paint_separator(page, first.1 - NOTE_GAP * 0.5 - view_top, false, out);
        }
        for (id, y, h) in ends {
            if y < bottom && y + h > seen {
                self.paint_note(id, self.end_part(), y, view_top, out);
            }
        }
    }

    fn paint_separator(&self, page: usize, y: f64, across: bool, out: &mut Layers) {
        let sheet = self.strip_sheet(page);
        let (x, y) = (sheet.left, y as f32);
        let wide = if across { sheet.column } else { LINE_WIDTH };
        out.back.push(Item::Line {
            from: Point { x, y },
            to: Point {
                x: x + wide.min(sheet.column),
                y,
            },
            width: 1.0,
            color: SEPARATOR,
        });
    }

    fn paint_note(&mut self, id: NoteId, part: Part, y: f64, view_top: f64, out: &mut Layers) {
        if self.story == Container::Note(id) {
            return self.paint_flow(0, view_top, true, out);
        }
        let mut layers = Layers::default();
        self.in_note(id, &part, y, |c| {
            c.paint_flow(0, view_top, false, &mut layers)
        });
        if self.fades() {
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
            Place::Header(_) | Place::Box(_) => None,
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
        self.set_page_view(super::PageView::Print);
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

    /// Numbers all notes in another way.
    pub fn set_note_numbers(&mut self, new: NoteSetup) -> bool {
        let same = self.core.doc.note_numbers == new;
        let op = DocOp::SetNoteNumbers(Box::new(new));
        !same && self.apply_ops("Note numbers", vec![op]).is_ok()
    }

    /// Selects the number of the next note of a kind in the text, or of the
    /// one before, and begins again at the other end.
    pub fn next_note(&mut self, kind: NoteKind, forward: bool) -> bool {
        self.go_to_reference();
        let refs = self.core.doc.note_refs(kind);
        let head = self.core.sel.head;
        let behind = |r: &NoteRef| Pos::new(r.at.block, r.at.offset + OBJECT.len_utf8());
        let here = self.core.key(head);
        let next = match forward {
            true => refs.iter().find(|r| self.core.key(behind(r)) > here),
            false => refs.iter().rev().find(|r| self.core.key(behind(r)) < here),
        };
        let end = if forward { refs.first() } else { refs.last() };
        let Some(r) = next.or(end) else {
            return false;
        };
        self.core.go_to_story_of(r.at.block);
        self.core.sync();
        self.select_range(r.at, behind(r));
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
