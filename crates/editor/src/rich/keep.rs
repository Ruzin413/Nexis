//! What stays together where a page ends: single lines are not left alone,
//! headings go with the text below them, and paragraphs that belong together
//! have no space between them.

use ed_model::doc::{Block, BlockId};
use ed_text::Shaper;

use super::core::{Core, Geom};
use super::objects_wrap::{Zone, after, gaps};
use super::para::{Pages, ParaLayout};

/// At most this many paragraphs are kept with each other.
const CHAIN: usize = 40;

/// What a paragraph's place depends on besides where it starts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Ties {
    /// Space that the paragraph before leaves below itself; infinite if
    /// there is none between the two at all.
    pub above: f32,
    /// Space below the paragraph.
    pub after: f32,
    /// Height of what follows and has to be on the page of its last line.
    pub need: f32,
    /// Room for the lines around the paragraph, above and below its text.
    pub rise: f32,
    pub fall: f32,
    /// In one box with the paragraph before and with the one after it.
    pub joins: [bool; 2],
}

/// A line that was placed: its number, its top, and the pages before it.
type Placed = (usize, f64, Pages);

impl ParaLayout {
    /// Where the paragraph's lines start: `y`, or the next page if it begins
    /// one.
    pub(crate) fn starts_at(&self, y: f64, pages: &Pages) -> f64 {
        let paged = pages.height.is_finite() && pages.note.is_none();
        // The first of a section is on its page, with the space above it.
        let y = match paged {
            true => y.max(pages.text_top(pages.first)),
            false => y,
        };
        let begins = self.geometry.new_page && paged;
        match begins && y > pages.text_top(pages.page_of(y)) + 1e-6 {
            true => pages.after_break(y, ed_model::doc::PAGE_BREAK),
            false => y,
        }
    }

    /// Places the lines of the paragraph at `y` from `cur` on, moving those
    /// that do not fit to the next page. Stops at the first line that an
    /// object is in the way of, and returns it and where the lines end.
    pub(crate) fn place_lines(
        &mut self,
        y: f64,
        mut cur: f64,
        pages: &mut Pages,
        zones: &[Zone],
    ) -> (f64, Option<usize>) {
        let n = self.lines.len();
        let mut first: Placed = (0, cur, *pages);
        let mut before = first;
        let mut k = 0;
        while k < n {
            let line = &self.lines[k];
            let h = f64::from(line.height);
            // The last line takes what has to stay with it along.
            let more = f64::from(match k + 1 == n {
                true if self.need > 0.0 => self.fall + self.after + self.need,
                true => self.fall,
                false => 0.0,
            });
            // The line around the paragraph is above its first line.
            let rise = f64::from(if k == 0 { self.rise } else { 0.0 });
            let mut on = *pages;
            let text = line.start..line.end;
            let at = self.fit_line(&mut on, cur - rise, h + rise + more, text) + rise;
            // Notes fill the room that was counted for them line by line.
            if at > cur + 1e-6 && k > first.0 && pages.note.is_none() {
                let from = self.break_before(k, first.0, pages);
                let (j, top, state) = if from == first.0 { first } else { before };
                let rise = f64::from(if j == 0 { self.rise } else { 0.0 });
                let page = state.page_of(top);
                if from < k && from == j && top - rise > state.text_top(page) + 1e-6 {
                    *pages = state;
                    cur = pages.text_top(page + 1) + rise;
                    k = j;
                    if j == first.0 {
                        first = (j, cur, *pages);
                    }
                    continue;
                }
            }
            let left = match k {
                0 => line.room.0.min(self.label_left()),
                _ => line.room.0,
            };
            let end = at + f64::from(line.natural);
            if !zones.is_empty() && gaps(zones, at, end, left, line.room.1).is_some() {
                return (cur, Some(k));
            }
            before = (k, at, *pages);
            if k == first.0 {
                first = before;
            }
            *pages = on;
            self.lines[k].top = (at - y) as f32;
            cur = at + h;
            k += 1;
            if let Some(kind) = self.lines[k - 1].breaks
                && k < n
            {
                cur = after(pages, cur, kind, zones);
                first = (k, cur, *pages);
            }
        }
        (cur, None)
    }

    /// The line from which on the text goes to the next page, when line `k`
    /// has no room. The lines since `first` belong together.
    fn break_before(&self, k: usize, first: usize, pages: &Pages) -> usize {
        if self.geometry.keep_lines {
            let all: f64 = self.lines[first..]
                .iter()
                .map(|l| f64::from(l.height))
                .sum();
            if all <= page_room(pages) {
                return first;
            }
        }
        if !self.geometry.widows {
            return k;
        }
        let last = k + 1 == self.lines.len() || self.lines[k].breaks.is_some();
        let j = if last { k - 1 } else { k };
        if j == first + 1 { first } else { j }
    }

    pub(crate) fn set_ties(&mut self, ties: Ties) {
        if self.ties() != ties {
            (self.above, self.after, self.need) = (ties.above, ties.after, ties.need);
            (self.rise, self.fall, self.joins) = (ties.rise, ties.fall, ties.joins);
            self.flowed_at = None;
        }
    }

    fn ties(&self) -> Ties {
        Ties {
            above: self.above,
            after: self.after,
            need: self.need,
            rise: self.rise,
            fall: self.fall,
            joins: self.joins,
        }
    }

    /// Height of the lines at its start that stay together, with the space
    /// above them.
    fn head_height(&self) -> f32 {
        let n = self.lines.len();
        // Three lines can only be broken so that one is alone.
        let lines = if self.geometry.keep_lines || self.geometry.widows && n <= 3 {
            n
        } else if self.geometry.widows {
            2
        } else {
            1
        };
        self.lead()
            + self.lines[..lines.min(n)]
                .iter()
                .map(|l| l.height)
                .sum::<f32>()
    }
}

/// Height of the text on a page.
fn page_room(pages: &Pages) -> f64 {
    pages.height - pages.top - pages.bottom
}

impl<S: Shaper> Core<S> {
    /// Whether two paragraphs have the same style.
    fn alike(&self, a: BlockId, b: BlockId) -> bool {
        let style = |id| self.doc.paragraph(id).map(|p| &p.format.style);
        match (style(a), style(b)) {
            (Some(a), Some(b)) if a == b => true,
            (Some(a), Some(b)) => {
                let normal = self.doc.default_style(ed_model::doc::StyleKind::Paragraph);
                let name = |s: &Option<String>| s.clone().or(normal.map(|n| n.id.clone()));
                name(a) == name(b)
            }
            _ => false,
        }
    }

    /// The space around paragraph `id`, which is laid out, between the ones
    /// before and after it. `above` is what the one before leaves.
    pub(crate) fn space_between(
        &self,
        id: BlockId,
        before: Option<BlockId>,
        next: Option<BlockId>,
        above: f32,
    ) -> Ties {
        let Some(l) = self.layouts.get(&id) else {
            return Ties::default();
        };
        let g = &l.geometry;
        let touches =
            |other: Option<BlockId>| g.contextual && other.is_some_and(|o| self.alike(id, o));
        let (joins, (rise, fall)) = self.frame_between(g, [before, next]);
        Ties {
            above: match touches(before) {
                true => f32::INFINITY,
                false if self.doc.adds_spacing => 0.0,
                false => above,
            },
            after: if touches(next) { 0.0 } else { g.after },
            need: 0.0,
            rise,
            fall,
            joins,
        }
    }

    fn item_id(&self, i: usize) -> Option<BlockId> {
        self.items.get(i).map(|it| it.id)
    }

    /// What the place of paragraph item `i`, which is laid out, depends on.
    pub(crate) fn ties(&mut self, i: usize) -> Ties {
        let id = self.items[i].id;
        let Some(g) = self.layouts.get(&id).map(|l| &l.geometry) else {
            return Ties::default();
        };
        let (tied, keep_next) = (g.contextual || g.is_framed(), g.keep_next);
        let above = i.checked_sub(1).map_or(0.0, |i| self.items[i].after);
        let (before, next) = match tied {
            true => (
                i.checked_sub(1).and_then(|i| self.item_id(i)),
                self.item_id(i + 1),
            ),
            false => (None, None),
        };
        let mut ties = self.space_between(id, before, next, above);
        if keep_next {
            ties.need = self.kept_after(i, ties.after);
        }
        ties
    }

    /// Height of what has to be on the page of the last line of item `i`:
    /// the start of the next one, and all of it if that is kept with the
    /// one after it, too. Nothing when it is more than a page.
    fn kept_after(&mut self, i: usize, mut above: f32) -> f32 {
        let part = self.part_index(i);
        let sheet = self.parts[part].sheet;
        if !sheet.pages.height.is_finite() {
            return 0.0;
        }
        let end = self.parts[part].end.min(self.items.len()).min(i + CHAIN);
        let room = page_room(&sheet.pages) as f32 * 0.9;
        let mut need = 0.0;
        for j in i + 1..end {
            let id = self.items[j].id;
            match self.doc.block(id) {
                Some(Block::Paragraph(_)) => {
                    let shown = self.items[j].shown.unwrap_or((1, 1));
                    let new = !self.layouts.contains_key(&id);
                    self.ensure_para(id, sheet.column, shown, None);
                    let next = self.item_id(j + 1);
                    let ties = self.space_between(id, self.item_id(j - 1), next, above);
                    let Some(l) = self.layouts.get_mut(&id) else {
                        break;
                    };
                    if l.geometry.new_page {
                        return 0.0;
                    }
                    let (old, placed) = (l.ties(), l.flowed_at);
                    l.set_ties(ties);
                    let (head, all) = (l.head_height(), l.plain_height());
                    let goes_on = l.geometry.keep_next && !l.unseen;
                    l.set_ties(old);
                    l.flowed_at = placed;
                    above = ties.after;
                    if new && self.has_page_field(id) {
                        // Which page it is on is not known yet.
                        self.layouts.remove(&id);
                    }
                    need += if goes_on { all } else { head };
                    if !goes_on {
                        break;
                    }
                }
                Some(Block::Table(_)) => {
                    // One row, as far as it is known.
                    need += match &self.items[j].geom {
                        Some(Geom::Table(g)) => g.rows.first().map_or(0.0, |r| r.height),
                        _ => 24.0,
                    };
                    break;
                }
                _ => break,
            }
            if need > room {
                return 0.0;
            }
        }
        if need > room { 0.0 } else { need }
    }
}
