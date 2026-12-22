//! Sheets of paper: the geometry of each section, and the headers and
//! footers on its pages.
//!
//! The text being edited is a *flow*: the body, or one header or footer.
//! [`Core`]'s own fields hold the flow being edited. While that is a header,
//! the body waits in [`Core::body`]; [`Core::in_body`] swaps it in for the
//! length of a call, and headers are laid out and painted the same way.

use std::collections::HashMap;

use ed_model::doc::{BlockId, Container, HeaderKind, HeaderPages, HeaderPlace, PageSetup, Section};
use ed_text::Shaper;

use super::Selection;
use super::core::{Core, Item, PAGE_GAP};
use super::para::{Pages, ParaLayout};
use super::runs::twips;
use crate::fenwick::Fenwick;

/// Laid out headers kept, to scroll without laying them out again.
const HEADERS_KEPT: usize = 24;

/// The paper of a section. x is from the left edge of the widest sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sheet {
    pub pages: Pages,
    /// Left edge of the paper.
    pub x: f32,
    pub width: f32,
    /// Left edge of the text.
    pub left: f32,
    pub column: f32,
}

/// A section as it is laid out. A section that only repeats the one before
/// it is part of that one: the model does not say how a section starts, and
/// one that changes nothing is most often a continuous one.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Part {
    /// Items before this one belong to this part or an earlier one.
    pub end: usize,
    pub sheet: Sheet,
    /// The first page has its own header and footer.
    first_page: bool,
    even_pages: bool,
    /// By kind, then pages: see [`slot`].
    places: [[Option<HeaderPlace>; 3]; 2],
    sections: [Section; 2],
    /// Header from the top of the page, footer from its bottom.
    offsets: [f64; 2],
}

fn slot(pages: HeaderPages) -> usize {
    match pages {
        HeaderPages::Default => 0,
        HeaderPages::First => 1,
        HeaderPages::Even => 2,
    }
}

const SLOTS: [HeaderPages; 3] = [HeaderPages::Default, HeaderPages::First, HeaderPages::Even];
const KINDS: [HeaderKind; 2] = [HeaderKind::Header, HeaderKind::Footer];

fn kind_index(kind: HeaderKind) -> usize {
    usize::from(kind == HeaderKind::Footer)
}

impl Part {
    /// One endless page for a story that does not break across pages.
    fn endless(left: f32, column: f32) -> Part {
        Part {
            end: usize::MAX,
            sheet: Sheet {
                pages: Pages::ENDLESS,
                x: 0.0,
                width: 0.0,
                left,
                column,
            },
            first_page: false,
            even_pages: false,
            places: [[None; 3]; 2],
            sections: [Section::Last; 2],
            offsets: [0.0; 2],
        }
    }

    /// Which of the headers the page at `index` shows.
    fn pages_at(&self, index: usize) -> HeaderPages {
        if self.first_page && index == self.sheet.pages.first {
            HeaderPages::First
        } else if self.even_pages && index % 2 == 1 {
            HeaderPages::Even
        } else {
            HeaderPages::Default
        }
    }
}

/// Where a flow's first item is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Anchor {
    /// At the top of the text on the first page.
    Body,
    Top(f64),
    /// The flow ends here.
    Bottom(f64),
}

/// A flow that is not the one in [`Core`]'s fields.
pub(crate) struct Flow {
    pub story: Container,
    pub anchor: Anchor,
    pub items: Vec<Item>,
    pub owner: HashMap<BlockId, (BlockId, usize)>,
    pub drift: usize,
    pub layouts: HashMap<BlockId, ParaLayout>,
    pub units: Fenwick<i64>,
    pub heights: Fenwick<f64>,
    pub words: usize,
    pub labels: HashMap<BlockId, String>,
    pub parts: Vec<Part>,
    pub shown: Option<(usize, usize)>,
    pub dirty: bool,
    pub stale_tables: Vec<BlockId>,
}

impl Flow {
    pub fn new(story: Container, left: f32, column: f32) -> Self {
        Flow {
            story,
            anchor: Anchor::Top(0.0),
            items: Vec::new(),
            owner: HashMap::new(),
            drift: 0,
            layouts: HashMap::new(),
            units: Fenwick::default(),
            heights: Fenwick::default(),
            words: 0,
            labels: HashMap::new(),
            parts: vec![Part::endless(left, column)],
            shown: None,
            dirty: false,
            stale_tables: Vec::new(),
        }
    }
}

/// The header or footer being edited and the page it is edited on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Editing {
    pub place: HeaderPlace,
    pub page: usize,
}

/// A sheet of paper in the document, from [`super::DocEditor::page_list`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageBox {
    /// Left edge, from the left edge of the widest page.
    pub x: f32,
    /// Top edge, from the top of the content like
    /// [`super::DocEditor::scroll_offset`].
    pub y: f64,
    pub width: f32,
    pub height: f32,
}

impl<S: Shaper> Core<S> {
    pub(crate) fn swap_flow(&mut self, f: &mut Flow) {
        use std::mem::swap;
        swap(&mut self.story, &mut f.story);
        swap(&mut self.anchor, &mut f.anchor);
        swap(&mut self.items, &mut f.items);
        swap(&mut self.owner, &mut f.owner);
        swap(&mut self.drift, &mut f.drift);
        swap(&mut self.layouts, &mut f.layouts);
        swap(&mut self.units, &mut f.units);
        swap(&mut self.heights, &mut f.heights);
        swap(&mut self.words, &mut f.words);
        swap(&mut self.labels, &mut f.labels);
        swap(&mut self.parts, &mut f.parts);
        swap(&mut self.shown, &mut f.shown);
        swap(&mut self.dirty, &mut f.dirty);
        swap(&mut self.stale_tables, &mut f.stale_tables);
    }

    /// Runs `f` with the body in the fields.
    pub(crate) fn in_body<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let Some(mut body) = self.body.take() else {
            return f(self);
        };
        self.swap_flow(&mut body);
        let r = f(self);
        self.swap_flow(&mut body);
        self.body = Some(body);
        r
    }

    pub(crate) fn body_parts(&self) -> &[Part] {
        self.body.as_ref().map_or(&self.parts, |b| &b.parts)
    }

    pub(crate) fn body_heights(&self) -> &Fenwick<f64> {
        self.body.as_ref().map_or(&self.heights, |b| &b.heights)
    }

    pub(crate) fn body_words(&self) -> usize {
        self.body.as_ref().map_or(self.words, |b| b.words)
    }

    /// Absolute y of the body's first item.
    pub(crate) fn body_base(&self) -> f64 {
        self.body_parts()[0].sheet.pages.text_top(0)
    }

    // ---- Pages ----

    pub(crate) fn part_index(&self, item: usize) -> usize {
        self.parts
            .partition_point(|p| p.end <= item)
            .min(self.parts.len() - 1)
    }

    pub(crate) fn sheet(&self, item: usize) -> Sheet {
        self.parts[self.part_index(item)].sheet
    }

    /// The part a page is in.
    fn part_of_page(&self, page: usize) -> &Part {
        let parts = self.body_parts();
        let k = parts.partition_point(|p| p.sheet.pages.first <= page);
        &parts[k.saturating_sub(1)]
    }

    /// The page absolute `y` is on, or the one above it between pages.
    pub(crate) fn page_of(&self, y: f64) -> usize {
        let parts = self.body_parts();
        let k = parts.partition_point(|p| p.sheet.pages.start <= y);
        parts[k.saturating_sub(1)].sheet.pages.page_of(y)
    }

    pub(crate) fn page_top(&self, page: usize) -> f64 {
        self.part_of_page(page).sheet.pages.page_top(page)
    }

    pub(crate) fn page_sheet(&self, page: usize) -> Sheet {
        self.part_of_page(page).sheet
    }

    pub(crate) fn page_width(&self) -> f32 {
        self.body_parts()
            .iter()
            .fold(96.0, |w, p| p.sheet.width.max(w))
    }

    pub(crate) fn pages_total(&self) -> usize {
        let parts = self.body_parts();
        let last = parts[parts.len() - 1].sheet.pages;
        let end = self.body_base() + self.body_heights().total();
        last.page_of(end - 1e-6).max(last.first) + 1
    }

    /// Reads the sections, their paper and their headers from the document.
    pub(crate) fn set_page(&mut self) {
        self.in_body(|c| {
            let parts = c.read_parts();
            c.parts = parts;
            c.place_parts(1, true);
        });
        self.shown_headers.clear();
        self.place_editing();
    }

    fn read_parts(&mut self) -> Vec<Part> {
        let sections = self.doc.sections();
        let even_pages = self.doc.page.even_and_odd;
        let setups: Vec<PageSetup> = sections
            .iter()
            .map(|s| self.doc.section_page(*s).copied().unwrap_or_default())
            .collect();
        let width = |p: &PageSetup| twips(p.width).max(96.0);
        let widest = setups.iter().map(width).fold(0.0, f32::max);
        let mut out: Vec<Part> = Vec::new();
        let mut places = [[None; 3]; 2];
        let mut before: Option<PageSetup> = None;
        for (section, setup) in sections.iter().zip(&setups) {
            let end = match section {
                Section::Last => usize::MAX,
                Section::EndedBy(b) => match self.item_of(*b) {
                    Some(i) => i + 1,
                    None => continue,
                },
            };
            let mut own = false;
            for kind in KINDS {
                for pages in SLOTS {
                    let place = HeaderPlace::new(*section, kind, pages);
                    if self.doc.children(Container::Header(place)).is_some() {
                        places[kind_index(kind)][slot(pages)] = Some(place);
                        own = true;
                    }
                }
            }
            let same = PageSetup {
                even_and_odd: false,
                ..*setup
            };
            let repeats = !own && before.is_some_and(|b| b == same);
            before = Some(same);
            let started = out.last().map_or(0, |p| p.end);
            if let Some(last) = out.last_mut()
                && (repeats || started >= self.items.len())
            {
                last.end = end;
                continue;
            }
            out.push(self.read_part(*section, setup, end, places, even_pages, widest));
        }
        if let Some(last) = out.last_mut() {
            last.end = usize::MAX;
        }
        out
    }

    fn read_part(
        &mut self,
        section: Section,
        p: &PageSetup,
        end: usize,
        places: [[Option<HeaderPlace>; 3]; 2],
        even_pages: bool,
        widest: f32,
    ) -> Part {
        let (w, h) = (twips(p.width), twips(p.height).max(48.0));
        let left = twips(p.left + p.gutter).min(w / 3.0);
        let right = twips(p.right).min(w / 3.0);
        let column = (w - left - right).max(48.0);
        let paper = w.max(96.0);
        let x = (widest - paper) / 2.0;
        let offsets = [twips(p.header), twips(p.footer)].map(|o| o.min(h / 3.0) as f64);
        // A tall header or footer pushes the text; a negative margin says
        // it must not.
        let mut margins = [(0.0, 0.0); 3];
        for (k, m) in margins.iter_mut().enumerate() {
            let mut side = |kind: usize, margin: i32| {
                let fixed = twips(margin.abs()).min(h / 3.0) as f64;
                match places[kind][k] {
                    Some(place) if margin >= 0 => {
                        let tall = offsets[kind] + self.header_height(place, column);
                        fixed.max(tall.min(h as f64 * 0.42))
                    }
                    _ => fixed,
                }
            };
            *m = (side(0, p.top), side(1, p.bottom));
        }
        Part {
            end,
            sheet: Sheet {
                pages: Pages {
                    gap: PAGE_GAP as f64,
                    height: h as f64,
                    top: margins[0].0,
                    bottom: margins[0].1,
                    first: 0,
                    start: PAGE_GAP as f64,
                    first_margins: p.first_page.then_some(margins[1]),
                    even_margins: even_pages.then_some(margins[2]),
                },
                x,
                width: paper,
                left: x + left,
                column,
            },
            first_page: p.first_page,
            even_pages,
            places,
            sections: [section; 2],
            offsets,
        }
    }

    /// Finds where the parts from `from` on start, from the heights before
    /// them. Stops at the first that has not moved unless `all`.
    pub(crate) fn place_parts(&mut self, from: usize, all: bool) {
        for k in from.max(1)..self.parts.len() {
            let end = self.base() + self.heights.prefix(self.parts[k - 1].end);
            let before = self.parts[k - 1].sheet.pages;
            let last = before.page_of(end - 1e-6).max(before.first);
            let start = before.page_top(last) + before.stride();
            let pages = &mut self.parts[k].sheet.pages;
            if !all && pages.first == last + 1 && pages.start == start {
                return;
            }
            pages.first = last + 1;
            pages.start = start;
        }
    }

    // ---- Headers and footers ----

    /// The header or footer on a page.
    pub(crate) fn header_at(&self, page: usize, kind: HeaderKind) -> Option<HeaderPlace> {
        let part = self.part_of_page(page);
        part.places[kind_index(kind)][slot(part.pages_at(page))]
    }

    /// The header or footer a page would have if it had one of its own
    /// section's.
    pub(crate) fn header_place(&self, page: usize, kind: HeaderKind) -> HeaderPlace {
        let part = self.part_of_page(page);
        HeaderPlace::new(part.sections[kind_index(kind)], kind, part.pages_at(page))
    }

    fn header_height(&mut self, place: HeaderPlace, column: f32) -> f64 {
        if let Some(&(c, h)) = self.header_heights.get(&place)
            && c == column
        {
            return h;
        }
        let flow = self.lay_out_header(place, 0.0, column, (1, 1));
        let h = flow.heights.total();
        self.header_heights.insert(place, (column, h));
        h
    }

    fn lay_out_header(
        &mut self,
        place: HeaderPlace,
        left: f32,
        column: f32,
        shown: (usize, usize),
    ) -> Flow {
        let mut flow = Flow::new(Container::Header(place), left, column);
        flow.shown = Some(shown);
        self.swap_flow(&mut flow);
        self.sync_items();
        if self.items.iter().any(|i| self.in_list(i.id)) {
            self.labels = self.doc.list_labels();
        }
        for i in 0..self.items.len() {
            self.ensure_item(i);
        }
        self.swap_flow(&mut flow);
        flow
    }

    /// Anchor of a page's header or footer.
    fn header_anchor(&self, page: usize, kind: HeaderKind) -> Anchor {
        let part = self.part_of_page(page);
        let pages = &part.sheet.pages;
        let top = pages.page_top(page);
        match kind {
            HeaderKind::Header => Anchor::Top(top + part.offsets[0]),
            HeaderKind::Footer => Anchor::Bottom(top + pages.height - part.offsets[1]),
        }
    }

    /// Runs `f` with the page's header or footer in the fields, laid out
    /// and in its place.
    pub(crate) fn in_header<R>(
        &mut self,
        place: HeaderPlace,
        page: usize,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let total = self.pages_total();
        let sheet = self.page_sheet(page);
        let anchor = self.header_anchor(page, place.kind);
        let plain = (place, 0, 0, sheet.left.to_bits());
        let numbered = (place, page + 1, total, sheet.left.to_bits());
        let known = [plain, numbered]
            .into_iter()
            .find_map(|k| self.shown_headers.remove(&k));
        let mut flow = known.unwrap_or_else(|| {
            self.lay_out_header(place, sheet.left, sheet.column, (page + 1, total))
        });
        flow.anchor = anchor;
        self.swap_flow(&mut flow);
        let r = f(self);
        self.swap_flow(&mut flow);
        if self.shown_headers.len() >= HEADERS_KEPT {
            self.shown_headers.clear();
        }
        let has_fields = flow.items.iter().any(|i| i.shown.is_some());
        self.shown_headers
            .insert(if has_fields { numbered } else { plain }, flow);
        r
    }

    /// Edits `place` on `page`. It has to exist.
    pub(crate) fn enter_header(&mut self, place: HeaderPlace, page: usize) {
        self.sync();
        self.leave_header();
        let sheet = self.page_sheet(page);
        let mut flow = self.lay_out_header(
            place,
            sheet.left,
            sheet.column,
            (page + 1, self.pages_total()),
        );
        self.swap_flow(&mut flow);
        self.body = Some(Box::new(flow));
        self.body_sel = self.sel;
        self.editing = Some(Editing { place, page });
        self.place_editing();
        let first = self.first_para().unwrap_or(self.sel.head.block);
        let p = ed_model::doc::Pos::new(first, 0);
        self.sel = Selection { anchor: p, head: p };
        self.after_story_change();
    }

    /// Goes back to the body.
    pub(crate) fn leave_header(&mut self) {
        let Some(mut body) = self.body.take() else {
            return;
        };
        self.swap_flow(&mut body);
        self.editing = None;
        self.shown_headers.clear();
        self.sel = self.body_sel;
        self.sync();
        self.repair_positions();
        self.after_story_change();
    }

    fn after_story_change(&mut self) {
        self.composition = None;
        self.pending = None;
        self.upstream = false;
        self.goal_x = None;
    }

    /// Makes the story `block` is in the one being edited, for a selection
    /// that undo puts back.
    pub(crate) fn go_to_story_of(&mut self, block: BlockId) {
        match self.doc.story(block) {
            Some(Container::Header(place)) => {
                if self.story == Container::Header(place) {
                    return;
                }
                let page = self.page_showing(place);
                self.enter_header(place, page);
            }
            Some(Container::Body) => self.leave_header(),
            _ => {}
        }
    }

    /// The page nearest to the top of the view that shows `place`.
    fn page_showing(&self, place: HeaderPlace) -> usize {
        let here = self.page_of(self.view_top());
        let total = self.pages_total();
        (here..total)
            .take(50)
            .chain(0..total.min(50))
            .chain(self.body_parts().iter().map(|p| p.sheet.pages.first))
            .find(|p| self.header_at(*p, place.kind) == Some(place))
            .unwrap_or(here)
    }

    /// Puts the header being edited in its place on its page, which may
    /// have moved.
    pub(crate) fn place_editing(&mut self) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        let (kind, page) = (editing.place.kind, editing.page);
        let total = self.pages_total();
        let page = page.min(total - 1);
        if let Some(e) = &mut self.editing {
            e.page = page;
        }
        self.anchor = self.header_anchor(page, kind);
        self.shown = Some((page + 1, total));
        let sheet = self.page_sheet(page);
        let own = &mut self.parts[0].sheet;
        (own.left, own.column) = (sheet.left, sheet.column);
    }

    /// The header or footer whose space on the page holds absolute `y`,
    /// with its page.
    pub(crate) fn header_space(&self, y: f64) -> Option<(usize, HeaderKind)> {
        let page = self.page_of(y);
        if page >= self.pages_total() {
            return None;
        }
        let pages = self.page_sheet(page).pages;
        let top = pages.page_top(page);
        if y < top || y > top + pages.height {
            None
        } else if y < pages.text_top(page) {
            Some((page, HeaderKind::Header))
        } else if y > pages.text_bottom(page) {
            Some((page, HeaderKind::Footer))
        } else {
            None
        }
    }
}
