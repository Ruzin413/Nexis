//! Sheets of paper: the geometry of each section, and the headers and
//! footers on its pages.
//!
//! The text being edited is a *flow*: the body, or one header or footer.
//! [`Core`]'s own fields hold the flow being edited. While that is a header,
//! the body waits in [`Core::body`]; [`Core::in_body`] swaps it in for the
//! length of a call, and headers are laid out and painted the same way.

use std::{collections::HashMap, sync::Arc};

use ed_model::doc::{
    BlockId, BoxId, Container, HeaderKind, HeaderPages, HeaderPlace, LineNumbers, LineRestart,
    NoteId, PageNumbers, PageSetup, Section, SectionStart,
};
use ed_text::Shaper;

use super::Selection;
use super::columns::{Lane, lanes};
use super::core::{Core, Item, PAGE_GAP};
use super::objects::Floats;
use super::para::{Foot, Pages, ParaLayout};
use super::runs::twips;
use crate::fenwick::Fenwick;

/// Between the margins there is always this much room.
const LEAST_ROOM: f32 = 24.0;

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

/// A section as it is laid out. One that goes on below the section before it
/// and changes nothing is part of that one.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Part {
    /// Items before this one belong to this part or an earlier one.
    pub end: usize,
    pub sheet: Sheet,
    start: SectionStart,
    /// Starts on the page the part before it ends on.
    pub joins: bool,
    /// The sheets of paper: the same as `sheet.pages` without columns.
    pub paper: Pages,
    pub lanes: Arc<[Lane]>,
    /// Width of the text between the margins.
    pub room: f32,
    /// A line is drawn between the columns.
    pub separator: bool,
    pub numbers: Option<LineNumbers>,
    /// The columns of the last page have to be made equally long.
    pub unequal: bool,
    /// Where the part ended when they were, and how far down the paper.
    pub ended: f64,
    pub used: f64,
    first_number: Option<u32>,
    number_format: PageNumbers,
    /// The first page has its own header and footer.
    first_page: bool,
    even_pages: bool,
    /// By kind, then pages: see [`slot`].
    places: [[Option<HeaderPlace>; 3]; 2],
    sections: [Section; 2],
    /// The first section laid out here.
    pub section: Section,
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
    pub(crate) fn endless(left: f32, column: f32) -> Part {
        Part {
            end: usize::MAX,
            sheet: Sheet {
                pages: Pages::ENDLESS,
                x: 0.0,
                width: 0.0,
                left,
                column,
            },
            start: SectionStart::NextPage,
            joins: false,
            paper: Pages::ENDLESS,
            lanes: Arc::new([Lane {
                dx: 0.0,
                width: column,
            }]),
            room: column,
            separator: false,
            numbers: None,
            unequal: false,
            ended: f64::NEG_INFINITY,
            used: 0.0,
            first_number: None,
            number_format: PageNumbers::Decimal,
            first_page: false,
            even_pages: false,
            places: [[None; 3]; 2],
            sections: [Section::Last; 2],
            section: Section::Last,
            offsets: [0.0; 2],
        }
    }

    /// Which of the headers the page at `index` shows.
    fn pages_at(&self, index: usize) -> HeaderPages {
        let pages = &self.paper;
        if self.first_page && index == pages.first && !self.joins {
            HeaderPages::First
        } else if self.even_pages && pages.number(index).is_multiple_of(2) {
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
    pub floats: Floats,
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
            floats: Floats::default(),
        }
    }
}

/// The header, footer or note being edited and the page it is edited on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Editing {
    pub place: Place,
    pub page: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Place {
    Header(HeaderPlace),
    Note(NoteId),
    /// The text of a shape.
    Box(BoxId),
}

impl Editing {
    pub fn header(&self) -> Option<HeaderPlace> {
        match self.place {
            Place::Header(h) => Some(h),
            Place::Note(_) | Place::Box(_) => None,
        }
    }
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
        swap(&mut self.floats, &mut f.floats);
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

    /// The part whose paper and headers a page has: the first one on it.
    pub(super) fn part_of_page(&self, page: usize) -> &Part {
        let parts = self.body_parts();
        let k = parts.partition_point(|p| p.paper.first <= page);
        let mut k = k.saturating_sub(1);
        while k > 0 && parts[k].joins && parts[k].paper.first == page {
            k -= 1;
        }
        &parts[k]
    }

    /// The page absolute `y` is on, or the one above it between pages.
    pub(crate) fn page_of(&self, y: f64) -> usize {
        let parts = self.body_parts();
        let k = parts.partition_point(|p| p.paper.start <= y);
        parts[k.saturating_sub(1)].paper.page_of(y)
    }

    pub(crate) fn page_top(&self, page: usize) -> f64 {
        self.part_of_page(page).paper.page_top(page)
    }

    pub(crate) fn page_sheet(&self, page: usize) -> Sheet {
        let part = self.part_of_page(page);
        Sheet {
            pages: part.paper,
            column: part.room,
            ..part.sheet
        }
    }

    /// The part a column of the flow belongs to: the first one in it. Without
    /// columns a column of the flow, or strip, is a page.
    pub(crate) fn strip_part(&self, strip: usize) -> &Part {
        let parts = self.body_parts();
        let k = parts.partition_point(|p| p.sheet.pages.first <= strip);
        let mut k = k.saturating_sub(1);
        while k > 0 && parts[k].joins && parts[k].sheet.pages.first == strip {
            let before = &parts[k - 1].sheet.pages;
            if before.page_top(strip) != parts[k].sheet.pages.start || before.cols > 1 {
                break;
            }
            k -= 1;
        }
        &parts[k]
    }

    /// The part whose strips absolute `y` of the flow is in.
    pub(crate) fn part_at(&self, y: f64) -> &Part {
        let parts = self.body_parts();
        let k = parts.partition_point(|p| p.sheet.pages.start <= y);
        &parts[k.saturating_sub(1)]
    }

    /// The strip that absolute `y` of the flow is in.
    pub(crate) fn strip_of(&self, y: f64) -> usize {
        self.part_at(y).sheet.pages.page_of(y)
    }

    pub(crate) fn strip_top(&self, strip: usize) -> f64 {
        self.strip_part(strip).sheet.pages.page_top(strip)
    }

    /// The number of the page a strip is on.
    pub(crate) fn strip_number(&self, strip: usize) -> usize {
        self.strip_part(strip).sheet.pages.number(strip)
    }

    pub(crate) fn strip_sheet(&self, strip: usize) -> Sheet {
        let part = self.strip_part(strip);
        match part.uneven() {
            true => Sheet {
                column: part.lane(strip).width,
                ..part.sheet
            },
            false => part.sheet,
        }
    }

    pub(crate) fn page_width(&self) -> f32 {
        self.body_parts()
            .iter()
            .fold(96.0, |w, p| p.sheet.width.max(w))
    }

    pub(crate) fn pages_total(&self) -> usize {
        let parts = self.body_parts();
        let part = &parts[parts.len() - 1];
        let last = part.sheet.pages;
        let end = self.body_base() + self.body_heights().total() + self.tail;
        let page = last.page_of(end - 1e-6).max(last.first);
        // Footnotes may go on on pages without text.
        let items = self.body.as_ref().map_or(&self.items, |b| &b.items);
        let foot = items.last().map_or(Foot::default(), |i| i.foot);
        let pages = Pages { foot, ..last };
        let page = (page..)
            .find(|p| pages.foot_on(*p).over <= 0.0)
            .unwrap_or(page);
        part.page(page) + 1
    }

    /// Reads the sections, their paper and their headers from the document.
    pub(crate) fn set_page(&mut self) {
        self.in_body(|c| {
            let parts = c.read_parts();
            let looks = |all: &[Part]| all.iter().map(|p| p.number_format).collect::<Vec<_>>();
            if looks(&parts) != looks(&c.parts) {
                c.forget_numbers();
            }
            c.columned = parts.iter().any(|p| p.lanes.len() > 1);
            c.parts = parts;
            c.sheets_rev += 1;
            c.items.iter_mut().for_each(|i| i.lines = None);
            c.place_parts(1, true);
        });
        self.shown_headers.clear();
        if self.editing.is_some() {
            self.forget_numbers();
        }
        self.place_editing();
    }

    /// Paragraphs with page numbers are made again.
    fn forget_numbers(&mut self) {
        for i in 0..self.items.len() {
            if self.items[i].shown.take().is_none() {
                continue;
            }
            (self.items[i].geom, self.items[i].flowed_at) = (None, None);
            for b in self.item_paras(self.items[i].id) {
                if self.has_page_field(b) {
                    self.layouts.remove(&b);
                }
            }
        }
    }

    fn read_parts(&mut self) -> Vec<Part> {
        if let Some(part) = self.view_part() {
            return vec![part];
        }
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
                start: SectionStart::NextPage,
                first_number: None,
                ..*setup
            };
            let repeats = !own
                && setup.start == SectionStart::Continuous
                && setup.first_number.is_none()
                && setup
                    .line_numbers
                    .is_none_or(|n| n.restart != LineRestart::Section)
                && before.is_some_and(|b| b == same);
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

    pub(crate) fn read_part(
        &mut self,
        section: Section,
        p: &PageSetup,
        end: usize,
        places: [[Option<HeaderPlace>; 3]; 2],
        even_pages: bool,
        widest: f32,
    ) -> Part {
        let (w, h) = (twips(p.width), twips(p.height).max(48.0));
        let sides = |k: f32| (twips(p.left + p.gutter) * k, twips(p.right) * k);
        let (left, right) = sides(1.0);
        // Margins that leave no room for text get smaller.
        let (left, right) = match w - left - right < LEAST_ROOM && left + right > 0.0 {
            true => sides((w - LEAST_ROOM).max(0.0) / (left + right)),
            false => (left, right),
        };
        let column = (w - left - right).max(LEAST_ROOM);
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
        let lanes = lanes(p, column);
        let pages = Pages {
            gap: PAGE_GAP as f64,
            height: h as f64,
            top: margins[0].0,
            bottom: margins[0].1,
            first: 0,
            start: PAGE_GAP as f64,
            first_margins: p.first_page.then_some(margins[1]),
            even_margins: even_pages.then_some(margins[2]),
            numbers: p.first_number.map_or(1, i64::from),
            ..Pages::ENDLESS
        };
        Part {
            end,
            sheet: Sheet {
                pages: Pages {
                    cols: lanes.len(),
                    ..pages
                },
                x,
                width: paper,
                left: x + left,
                column: lanes.iter().map(|l| l.width).fold(0.0, f32::max),
            },
            paper: pages,
            lanes: lanes.into(),
            room: column,
            separator: p.columns.separator,
            numbers: p.line_numbers,
            unequal: false,
            ended: f64::NEG_INFINITY,
            used: 0.0,
            start: p.start,
            joins: false,
            first_number: p.first_number,
            number_format: p.number_format,
            first_page: p.first_page,
            even_pages,
            places,
            sections: [section; 2],
            section,
            offsets,
        }
    }

    /// Finds where the parts from `from` on start, from the heights before
    /// them. Stops at the first that has not moved unless `all`.
    pub(crate) fn place_parts(&mut self, from: usize, all: bool) {
        for k in from.max(1)..self.parts.len() {
            let end = self.base() + self.heights.prefix(self.parts[k - 1].end);
            let paper = |s: &Sheet| (s.width, s.pages.height);
            let same_paper = paper(&self.parts[k - 1].sheet) == paper(&self.parts[k].sheet);
            let foot = self.parts[k - 1].end.checked_sub(1);
            let foot = foot.and_then(|i| self.items.get(i)).map(|i| i.foot);
            let (left, right) = self.parts.split_at_mut(k);
            let (old, part) = (&mut left[k - 1], &mut right[0]);
            let before = old.sheet.pages;
            let last = before.page_of(end - 1e-6).max(before.first);
            let page = old.page(last);
            part.joins = part.start == SectionStart::Continuous && same_paper;
            let columns = part.joins && (before.cols > 1 || part.lanes.len() > 1);
            if columns && before.cols > 1 && !self.balancing && old.ended != end {
                old.unequal = true;
            }
            let even = match part.start {
                SectionStart::EvenPage => Some(true),
                SectionStart::OddPage => Some(false),
                _ => None,
            };
            let next = page + usize::from(!part.joins);
            let number = part.first_number.map(|n| n as usize);
            let number = number.unwrap_or_else(|| old.paper.number(next));
            let number = number + usize::from(even.is_some_and(|e| number.is_multiple_of(2) != e));
            // Two odd pages are never the two sides of one sheet: Word leaves
            // one empty between them, but where a number is given only if odd
            // and even pages differ.
            let alike = number % 2 == old.paper.number(page) % 2;
            let skips = !part.joins && alike && (part.even_pages || part.first_number.is_none());
            let (on, skips) = (next + usize::from(skips), usize::from(skips));
            let number = number as i64;
            // Text that is as wide goes on in the same strip.
            let first = match part.joins && !columns {
                true => last,
                false => before.next_sheet(last) + skips,
            };
            let mut pages = part.sheet.pages;
            pages.first = first;
            pages.start = before.page_top(first);
            pages.numbers = number - first as i64;
            (pages.joined, pages.raised) = (None, 0.0);
            if columns {
                let under = match before.cols {
                    1 => end - before.page_top(last),
                    _ if old.ended == f64::NEG_INFINITY => before.height * 0.5,
                    _ => old.used,
                };
                pages.joined = Some(under);
                let foot = foot.unwrap_or_default();
                let held = Pages { foot, ..before }.foot_on(last).held;
                let raised = if before.on_first(last) {
                    before.raised
                } else {
                    0.0
                };
                pages.raised = raised + held;
            }
            let paper = Pages {
                first: on,
                start: old.paper.page_top(on),
                numbers: number - on as i64,
                ..part.paper
            };
            if !all && pages == part.sheet.pages && paper == part.paper {
                return;
            }
            part.sheet.pages = pages;
            part.paper = paper;
            self.sheets_rev += 1;
        }
    }

    pub(crate) fn page_number(&self, page: usize) -> usize {
        self.part_of_page(page).paper.number(page)
    }

    pub(crate) fn page_numbers_as(&self, page: usize) -> PageNumbers {
        self.part_of_page(page).number_format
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
        self.lay_out_story();
        self.swap_flow(&mut flow);
        flow
    }

    /// Lays out all of the flow in the fields.
    pub(crate) fn lay_out_story(&mut self) {
        self.sync_items();
        if self.items.iter().any(|i| self.in_list(i.id)) {
            self.labels = self.doc.list_labels();
        }
        for i in 0..self.items.len() {
            self.ensure_item(i);
        }
    }

    /// Anchor of a page's header or footer.
    fn header_anchor(&self, page: usize, kind: HeaderKind) -> Anchor {
        let part = self.part_of_page(page);
        let pages = &part.paper;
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
        let left = sheet.left.to_bits();
        let plain = (place, 0, 0, left, PageNumbers::Decimal);
        let number = self.page_number(page);
        self.numbers_as = self.part_of_page(page).number_format;
        let numbered = (place, number, total, left, self.numbers_as);
        let known = [plain, numbered]
            .into_iter()
            .find_map(|k| self.shown_headers.remove(&k));
        let mut flow = known.unwrap_or_else(|| {
            self.lay_out_header(place, sheet.left, sheet.column, (number, total))
        });
        flow.anchor = anchor;
        flow.floats.paper = Some((page, sheet));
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
        self.numbers_as = self.part_of_page(page).number_format;
        let mut flow = self.lay_out_header(
            place,
            sheet.left,
            sheet.column,
            (self.page_number(page), self.pages_total()),
        );
        self.swap_flow(&mut flow);
        let place = Place::Header(place);
        self.start_editing(flow, Editing { place, page });
    }

    /// The story in the fields is edited from now on; `body` has the text.
    pub(crate) fn start_editing(&mut self, body: Flow, editing: Editing) {
        self.body = Some(Box::new(body));
        self.body_sel = self.sel;
        self.editing = Some(editing);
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
        self.search_all();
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
                self.show_on_paper();
                let page = self.page_showing(place);
                self.enter_header(place, page);
            }
            Some(Container::Note(id)) if self.story != Container::Note(id) => {
                self.show_on_paper();
                self.enter_note(id);
            }
            Some(Container::Box(id)) if self.story != Container::Box(id) => {
                self.enter_box(id);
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
            .chain(self.body_parts().iter().map(|p| p.paper.first))
            .find(|p| self.header_at(*p, place.kind) == Some(place))
            .unwrap_or(here)
    }

    /// Puts the header being edited in its place on its page, which may
    /// have moved.
    pub(crate) fn place_editing(&mut self) {
        let Some(editing) = self.editing else {
            return;
        };
        let page = editing.page;
        let kind = match editing.place {
            Place::Header(place) => place.kind,
            Place::Box(id) => return self.place_box(id),
            Place::Note(id) => {
                if let Some((page, top, mut part)) = self.note_place(id) {
                    let place = editing.place;
                    self.editing = Some(Editing { place, page });
                    self.anchor = Anchor::Top(top);
                    part.end = self.parts[0].end;
                    if self.parts[0] != part {
                        self.parts = vec![part];
                        self.sheets_rev += 1;
                    }
                }
                return;
            }
        };
        let total = self.pages_total();
        let page = page.min(total - 1);
        if let Some(e) = &mut self.editing {
            e.page = page;
        }
        self.anchor = self.header_anchor(page, kind);
        self.shown = Some((self.page_number(page), total));
        self.numbers_as = self.part_of_page(page).number_format;
        let sheet = self.page_sheet(page);
        self.floats.paper = Some((page, sheet));
        let own = &mut self.parts[0].sheet;
        if own.column != sheet.column {
            self.sheets_rev += 1;
        }
        (own.left, own.column) = (sheet.left, sheet.column);
    }

    /// The header or footer whose space on the page holds absolute `y`,
    /// with its page.
    pub(crate) fn header_space(&self, y: f64) -> Option<(usize, HeaderKind)> {
        if !self.on_paper() {
            return None;
        }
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
