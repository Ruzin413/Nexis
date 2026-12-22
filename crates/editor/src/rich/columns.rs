//! Text in columns.
//!
//! The text of a flow runs down one long strip: see `item_top`. In a section
//! with columns every column of a page is one "page" of [`Pages`], as high as
//! the paper, one below the other. Here is where on the paper they are, and
//! how the columns of a section's last page become equally long.
//!
//! *Flow* places are those of the long strip, *paper* places what the user
//! sees. In a document without columns they are the same.

use ed_model::doc::{Column, Container, PageSetup};
use ed_render::{Color, Item as Drawing, Point, Scale};
use ed_text::Shaper;

use super::core::{Core, Geom};
use super::objects_wrap::{Sides, Zone};
use super::pages::{Part, Sheet};
use super::paint::Layers;
use super::para::Pages;
use super::runs::twips;

const SEPARATOR: Color = Color(0x000000FF);
/// The columns of a last page are equally long as exactly as this.
const EXACT: f64 = 0.25;

/// A column on the paper: how far right of the first one, and its width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Lane {
    pub dx: f32,
    pub width: f32,
}

/// The columns of a section `room` pixels wide, left to right.
pub(crate) fn lanes(setup: &PageSetup, room: f32) -> Vec<Lane> {
    let one = vec![Lane {
        dx: 0.0,
        width: room,
    }];
    if setup.columns.count < 2 {
        return one;
    }
    let columns = setup.columns.layout(setup.text_width());
    let all = |c: &Column| c.width + c.gap;
    let sum = twips(columns.iter().map(all).sum());
    // Margins too large for the paper were made smaller.
    let fit = if sum > room + 1.0 { room / sum } else { 1.0 };
    let mut dx = 0.0;
    let mut out = Vec::new();
    for c in columns {
        let width = (twips(c.width) * fit).max(12.0);
        out.push(Lane { dx, width });
        dx += width + twips(c.gap) * fit;
    }
    if out.is_empty() { one } else { out }
}

/// The flow between `from` and `to` as it is in view: absolute `top` is at
/// the top of the view, and all of it is `dx` further right.
pub(crate) struct Window {
    pub strip: usize,
    pub top: f64,
    pub from: f64,
    pub to: f64,
    pub dx: f32,
}

impl Part {
    /// The page a column of the flow is on.
    pub(crate) fn page(&self, strip: usize) -> usize {
        let pages = &self.sheet.pages;
        self.paper.first + strip.saturating_sub(pages.first) / pages.cols
    }

    /// Column `c` of a page in the flow.
    fn strip(&self, page: usize, c: usize) -> usize {
        let pages = &self.sheet.pages;
        pages.first + page.saturating_sub(self.paper.first) * pages.cols + c
    }

    pub(crate) fn lane(&self, strip: usize) -> Lane {
        let pages = &self.sheet.pages;
        let c = strip.saturating_sub(pages.first) % pages.cols;
        self.lanes[c.min(self.lanes.len() - 1)]
    }

    /// Whether the columns have different widths.
    pub(crate) fn uneven(&self) -> bool {
        self.lanes.iter().any(|l| l.width != self.lanes[0].width)
    }

    fn lane_at(&self, x: f32) -> usize {
        let x = x - self.sheet.left;
        let after = |w: &[Lane]| (w[0].dx + w[0].width + w[1].dx) * 0.5;
        self.lanes.windows(2).take_while(|w| x > after(w)).count()
    }
}

impl<S: Shaper> Core<S> {
    /// Whether the flow in the fields is on the paper as it is.
    fn flat(&self) -> bool {
        !self.columned || matches!(self.story, Container::Header(_))
    }

    /// The parts of the body that `page` has a place for.
    fn parts_on(&self, page: usize) -> std::ops::RangeInclusive<usize> {
        let parts = self.body_parts();
        let last = parts.partition_point(|p| p.paper.first <= page);
        let last = last.saturating_sub(1);
        let mut first = last;
        while first > 0 && parts[first].joins && parts[first].paper.first == page {
            first -= 1;
        }
        first..=last
    }

    /// From the flow to the paper: how far to the right, and absolute y.
    pub(crate) fn to_page(&self, y: f64) -> (f32, f64) {
        if self.flat() {
            return (0.0, y);
        }
        let part = self.part_at(y);
        let strip = part.sheet.pages.page_of(y);
        (part.lane(strip).dx, self.body_on_page(y))
    }

    /// [`Core::to_page`] for the body, whatever is being edited.
    pub(crate) fn body_on_page(&self, y: f64) -> f64 {
        let part = self.part_at(y);
        let strip = part.sheet.pages.page_of(y);
        let down = y - part.sheet.pages.page_top(strip);
        part.paper.page_top(part.page(strip)) + down
    }

    /// From a place on the paper to the flow.
    pub(crate) fn to_flow(&self, x: f32, y: f64) -> (f32, f64) {
        if self.flat() {
            return (x, y);
        }
        let part = &self.body_parts()[self.part_under(y)];
        let c = part.lane_at(x);
        (x - part.lanes[c].dx, self.flow_in(part, y, c))
    }

    /// Like [`Core::to_flow`], at the nearest text.
    pub(crate) fn to_text(&self, x: f32, y: f64) -> (f32, f64) {
        let (x, flow) = self.to_flow(x, y);
        if self.flat() || self.story != Container::Body {
            return (x, flow);
        }
        // Below the end of a section the next one is another strip.
        let end = self.parts[self.part_under(y)].end;
        match end < self.items.len() {
            true => (x, flow.min(self.item_top(end) - 0.01)),
            false => (x, flow),
        }
    }

    fn flow_in(&self, part: &Part, y: f64, column: usize) -> f64 {
        let page = self.page_of(y);
        let down = y - part.paper.page_top(page);
        part.sheet.pages.page_top(part.strip(page, column)) + down
    }

    /// The part whose text is at absolute `y` on the paper.
    fn part_under(&self, y: f64) -> usize {
        let page = self.page_of(y);
        let parts = self.body_parts();
        let (first, last) = self.parts_on(page).into_inner();
        let starts = |k: usize| {
            let joined = parts[k].sheet.pages.joined.unwrap_or(0.0);
            parts[k].paper.page_top(page) + joined
        };
        (first + 1..=last)
            .rev()
            .find(|k| starts(*k) <= y)
            .unwrap_or(first)
    }

    /// `sheet` where the paper is for text in `strip`: an object placed
    /// there from the edge of the paper is moved with its column later.
    pub(crate) fn sheet_beside(&self, strip: usize, sheet: Sheet) -> Sheet {
        if self.flat() {
            return sheet;
        }
        let part = self.strip_part(strip);
        let dx = part.lane(strip).dx;
        Sheet {
            x: sheet.x - dx,
            left: part.sheet.left - dx,
            column: part.room,
            ..sheet
        }
    }

    /// The width of the column that absolute `y` of the flow is in.
    pub(crate) fn width_at(&self, part: usize, y: f64) -> f32 {
        let part = &self.parts[part];
        match part.uneven() {
            true => part.lane(part.sheet.pages.page_of(y)).width,
            false => part.sheet.column,
        }
    }

    /// The room missing beside paragraph item `i` in columns narrower than
    /// the widest, which its lines are laid out for.
    pub(crate) fn lane_zones(&self, i: usize, y: f64) -> Vec<Zone> {
        let part = &self.parts[self.part_index(i)];
        if !part.uneven() {
            return Vec::new();
        }
        let pages = &part.sheet.pages;
        let right = self.layouts.get(&self.items[i].id);
        let right = right.map_or(0.0, |l| l.geometry.right.max(0.0));
        let from = pages.page_of(y);
        let to = pages.page_of(y + self.heights.get(i)) + pages.cols;
        let zone = |s: usize| {
            let width = part.lane(s).width;
            (width < part.sheet.column).then(|| Zone {
                left: (width - right).max(12.0),
                right: f32::INFINITY,
                top: pages.page_top(s),
                bottom: pages.page_top(s) + pages.stride(),
                sides: Sides::Both,
                outline: None,
                distance: [0.0; 4],
            })
        };
        (from..=to).filter_map(zone).collect()
    }

    // ---- Equal columns at the end of a section ----

    /// Item `i` can only be placed when the columns before it are.
    pub(crate) fn balance_before(&mut self, i: usize) {
        if self.balancing {
            return;
        }
        let part = self.part_index(i);
        if part > 0 && self.parts[part - 1].unequal {
            self.balance(part - 1);
        }
    }

    /// Makes the columns of the last page of part `k` equally long, after
    /// those of the parts before it on that page.
    fn balance(&mut self, k: usize) {
        self.balancing = true;
        let mut first = k;
        while first > 0
            && self.parts[first].joins
            && self.parts[first - 1].unequal
            && self.parts[first].paper.first == self.parts[k].paper.first
        {
            first -= 1;
        }
        for k in first..=k {
            if self.parts[k].unequal {
                self.balance_part(k);
            }
            self.place_parts(k + 1, false);
        }
        self.balancing = false;
    }

    fn balance_part(&mut self, k: usize) {
        let from = k.checked_sub(1).map_or(0, |k| self.parts[k].end);
        let to = self.parts[k].end.min(self.items.len());
        let old = self.parts[k].sheet.pages.limit.take();
        self.sheets_rev += 1;
        let pages = self.parts[k].sheet.pages;
        let start = |c: &Self, strip: usize| {
            let first = pages.first + (strip - pages.first) / pages.cols * pages.cols;
            let above = (pages.page_top(first) - c.base()).max(0.0);
            (first, c.heights.find(above).clamp(from, to))
        };
        let end = |c: &Self| c.base() + c.heights.prefix(to);
        let on = pages.page_of(end(self) - 1e-6);
        let (_, item) = start(self, old.map_or(on, |l| l.0.min(on)));
        self.ensure_items(item, to);
        let (first, item) = start(self, pages.page_of(end(self) - 1e-6));
        let last = first + pages.cols - 1;
        let full = pages.page_bottom(first) - pages.text_top(first);
        let fits = |c: &mut Self, height: f64| {
            c.parts[k].sheet.pages.limit = Some((first, height));
            c.sheets_rev += 1;
            c.ensure_items(item, to);
            pages.page_of(end(c) - 1e-6) <= last
        };
        // About this high; then the lowest that has room for all.
        let tall = {
            let strips = pages.page_of(end(self) - 1e-6) - first;
            let down = end(self) - pages.text_top(first + strips);
            (strips as f64 * full + down) / pages.cols as f64
        };
        let (mut low, mut high) = (0.0, full);
        for guess in [tall + 40.0, tall - 1.0] {
            if guess > low && guess < high {
                match fits(self, guess) {
                    true => high = guess,
                    false => low = guess,
                }
            }
        }
        while high - low > EXACT {
            let middle = (low + high) * 0.5;
            match fits(self, middle) {
                true => high = middle,
                false => low = middle,
            }
        }
        fits(self, high);
        let bottom = end(self);
        let part = &mut self.parts[k];
        part.unequal = false;
        part.ended = bottom;
        let used = self.lowest(item, to, first);
        let own = bottom - pages.page_top(pages.page_of(bottom - 1e-6));
        self.parts[k].used = used.max(own).min(pages.height);
    }

    fn ensure_items(&mut self, from: usize, to: usize) {
        (from..to).for_each(|i| self.ensure_item(i));
    }

    /// How far down the paper the text of items goes in the columns from
    /// `strip` on.
    fn lowest(&self, from: usize, to: usize, strip: usize) -> f64 {
        let mut out: f64 = 0.0;
        for i in from..to {
            let pages = self.sheet(i).pages;
            let top = self.item_top(i);
            let mut add = |y: f64| {
                let on = pages.page_of(top + y - 1e-6);
                if on >= strip {
                    out = out.max(top + y - pages.page_top(on));
                }
            };
            match &self.items[i].geom {
                Some(Geom::Table(g)) => {
                    for r in &g.rows {
                        add(f64::from(r.top + r.height));
                        let pieces = r.pieces.iter().filter(|_| r.split);
                        pieces.for_each(|p| add(f64::from(r.top + p.1)));
                    }
                }
                _ => match self.layouts.get(&self.items[i].id) {
                    Some(l) => {
                        let lines = l.lines.iter();
                        lines.for_each(|l| add(f64::from(l.top + l.height)));
                    }
                    None => add(self.heights.get(i)),
                },
            }
        }
        out
    }

    // ---- The view ----

    /// The columns in view when absolute `view` of the paper is at the top.
    pub(crate) fn windows(&self, view: f64) -> Vec<Window> {
        let bottom = view + f64::from(self.view_height);
        let parts = self.body_parts();
        let mut out: Vec<Window> = Vec::new();
        for page in self.page_of(view)..self.pages_total() {
            if self.page_top(page) >= bottom {
                break;
            }
            for k in self.parts_on(page) {
                let part = &parts[k];
                let pages = &part.sheet.pages;
                let above = view - part.paper.page_top(page);
                // On a page left empty before an odd or even one there is
                // nothing of this part, and the next strips are not its own.
                let next = parts.get(k + 1).filter(|n| !n.joins);
                let end = next.map_or(usize::MAX, |n| n.sheet.pages.first);
                for c in 0..pages.cols {
                    let strip = part.strip(page, c);
                    if strip >= end {
                        break;
                    }
                    let start = pages.page_top(strip);
                    // Parts one below the other can have the same strip.
                    if out.iter().rev().take(pages.cols).any(|w| w.strip == strip) {
                        continue;
                    }
                    let top = start + above;
                    out.push(Window {
                        strip,
                        top,
                        from: top.max(start),
                        to: (top + bottom - view).min(start + pages.height),
                        dx: part.lanes[c].dx,
                    });
                }
            }
        }
        out
    }

    /// Where the flow is visible that has `top` at the top of the view.
    pub(crate) fn seen(&self, top: f64) -> (f64, f64) {
        let all = (top, top + f64::from(self.view_height));
        self.clip.unwrap_or(all)
    }

    /// Paints the text, the objects and the footnotes of a document with
    /// columns.
    pub(crate) fn paint_columns(&mut self, view: f64, out: &mut Layers) {
        let active = self.editing.is_none();
        for w in self.windows(view) {
            let mut layers = Layers::default();
            self.clip = Some((w.from, w.to));
            self.in_body(|c| {
                let i = c.heights.find((w.from - c.base()).max(0.0));
                c.paint_flow(i.saturating_sub(1), w.top, active, &mut layers);
                c.paint_line_numbers(w.top, &mut layers);
                c.collect_floats(w.strip, w.top, &mut layers);
            });
            if self.fades() {
                super::paint::fade(&mut layers.text);
                layers.objects.iter_mut().for_each(|o| o.faded = true);
            }
            self.paint_notes(&[w.strip], w.top, &mut layers);
            self.clip = None;
            self.paint_separator_line(&w, &mut layers);
            layers.move_by(w.dx);
            out.append(layers);
        }
    }

    /// The line between a column and the next one, if that has text.
    fn paint_separator_line(&self, w: &Window, out: &mut Layers) {
        let part = self.strip_part(w.strip);
        let pages = &part.sheet.pages;
        let c = (w.strip - pages.first) % pages.cols;
        if !part.separator || c + 1 == pages.cols {
            return;
        }
        let items = self.body.as_ref().map_or(&self.items, |b| &b.items);
        let to = part.end.min(items.len());
        let end = self.body_base() + self.body_heights().prefix(to);
        if end <= pages.text_top(w.strip + 1) {
            return;
        }
        let on_page = w.strip - c + pages.cols;
        let bottom = match pages.limit {
            Some((first, _)) if w.strip >= first => pages.page_top(w.strip) + part.used,
            _ if end > pages.text_top(on_page) => pages.text_bottom(w.strip),
            _ => pages.text_bottom(w.strip).min(pages.page_bottom(w.strip)),
        };
        let (here, next) = (part.lanes[c], part.lanes[c + 1]);
        let x = part.sheet.left + (here.width + next.dx - here.dx) * 0.5;
        let y = |y: f64| (y.clamp(w.from, w.to) - w.top) as f32;
        out.back.push(Drawing::Line {
            from: Point {
                x,
                y: y(pages.text_top(w.strip)),
            },
            to: Point { x, y: y(bottom) },
            width: 0.75,
            color: SEPARATOR,
        });
    }

    /// Lays out the whole pages in view.
    pub(crate) fn settle_columns(&mut self) {
        for _ in 0..4 {
            let view = self.view_top();
            let windows = self.windows(view);
            let (Some(first), Some(last)) = (windows.first(), windows.last()) else {
                break;
            };
            let from = self
                .strip_part(first.strip)
                .sheet
                .pages
                .page_top(first.strip);
            let to = last.to.max(last.top + f64::from(self.view_height));
            let above = (from - self.base()).max(0.0);
            let start = self.heights.find(above).saturating_sub(1);
            let mut i = start;
            while i < self.items.len() && self.item_top(i) < to {
                self.ensure_item(i);
                i += 1;
            }
            let ends = |k: &usize| self.parts[*k].unequal && self.parts[*k].end <= i;
            let from = self.part_index(start);
            let unequal = (from..self.parts.len()).take_while(|k| self.parts[*k].end <= i);
            let unequal = unequal.filter(ends).last();
            if let Some(k) = unequal {
                self.balance(k);
            } else if self.view_top() == view {
                break;
            }
        }
        let most = self.content_height() - f64::from(self.view_height);
        if self.view_top() > most.max(0.0) + 0.5 {
            self.view_from(most);
        }
    }

    /// Puts absolute `y` of the paper at the top of the view.
    fn view_from(&mut self, y: f64) {
        let most = self.content_height() - f64::from(self.view_height);
        let y = y.min(most).max(0.0);
        let part = &self.parts[self.part_under(y)];
        self.set_scroll_y(self.flow_in(part, y, 0) - self.base());
    }

    pub(crate) fn scroll_columns(&mut self, dy: f64) {
        let y = self.view_top() + dy;
        self.view_from(y);
        self.settle_columns();
        if dy.abs() > 2.0 * f64::from(self.view_height) {
            // What was laid out now has moved the text.
            for _ in 0..3 {
                if (self.view_top() - y).abs() < 0.5 {
                    break;
                }
                self.view_from(y);
                self.settle_columns();
            }
        }
    }

    /// Scrolls to the caret in a document with columns.
    pub(crate) fn reveal_in_columns(&mut self) {
        let high = f64::from(self.view_height);
        for _ in 0..4 {
            let (_, top, h) = self.caret(self.sel.head, self.upstream);
            let (view, h) = (self.view_top(), f64::from(h));
            if top >= view && top + h <= view + high {
                return;
            }
            let y = match top < view {
                true if top + h <= high => 0.0,
                true => top - 4.0,
                false => top + h + 4.0 - high,
            };
            self.in_body(|c| c.view_from(y));
            self.settle();
        }
    }
}

impl Layers {
    fn move_by(&mut self, dx: f32) {
        if dx == 0.0 {
            return;
        }
        let by = Scale {
            s: 1.0,
            dx,
            dy: 0.0,
        };
        let all = [
            &mut self.back,
            &mut self.lines,
            &mut self.select,
            &mut self.text,
            &mut self.front,
            &mut self.behind,
            &mut self.over,
        ];
        for items in all {
            *items = by.items(items);
        }
        self.objects.iter_mut().for_each(|o| o.frame.x += dx);
    }
}

/// Rows of a table that are repeated are part of the top margin.
pub(crate) fn lowered(pages: Pages, by: f32) -> Pages {
    let by = f64::from(by);
    let lower = |(top, bottom): (f64, f64)| (top + by, bottom);
    Pages {
        top: pages.top + by,
        first_margins: pages.first_margins.map(lower),
        even_margins: pages.even_margins.map(lower),
        joined: pages.joined.map(|top| top + by),
        limit: pages.limit.map(|(p, h)| (p, (h - by).max(1.0))),
        lowered: pages.lowered + by,
        ..pages
    }
}
