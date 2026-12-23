//! Lines around the objects beside them.
//!
//! A paragraph is laid out as if there were no objects first. From the first
//! line that one is in the way of, its text is broken again into rows of one
//! or more pieces: every free stretch beside the objects is a [`Line`] of
//! its own, and those of one row have the same height. The rules and the
//! numbers in the tests are measured in Word.

use std::sync::Arc;

use ed_model::doc::{WRAP_BREAK, is_break};
use ed_render::Point;

use super::para::{Line, Pages, ParaLayout};

/// Pieces of a row narrower than this stay empty.
const NARROW: f32 = 4.0;
/// Rows tried again because their tallest text came in late.
const TRIES: usize = 4;

/// The room an object takes from the text, with the distance text keeps.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Zone {
    /// From the column's left edge.
    pub left: f32,
    pub right: f32,
    /// Absolute.
    pub top: f64,
    pub bottom: f64,
    pub sides: Sides,
    /// The outline text follows, from the same places as the box and
    /// without the distance.
    pub outline: Option<Arc<[(f32, f64)]>>,
    /// Text keeps this far from the outline: left, top, right and bottom.
    pub distance: [f32; 4],
}

/// Where text goes beside an object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sides {
    Both,
    Left,
    Right,
    /// The one with more room.
    Largest,
    /// Nowhere: text goes on below.
    None,
}

impl Zone {
    fn touches(&self, top: f64, bottom: f64) -> bool {
        self.top < bottom - 1e-3 && self.bottom > top + 1e-3
    }

    /// What of a line between two heights the object takes.
    fn span(&self, top: f64, bottom: f64) -> Option<(f32, f32)> {
        if !self.touches(top, bottom) {
            return None;
        }
        let Some(outline) = &self.outline else {
            return Some((self.left, self.right));
        };
        let [left, above, right, below] = self.distance;
        let (a, b) = outline_extent(outline, top - f64::from(below), bottom + f64::from(above))?;
        Some((a - left, b + right))
    }
}

/// How far a polygon reaches to the left and right between two heights.
fn outline_extent(points: &[(f32, f64)], top: f64, bottom: f64) -> Option<(f32, f32)> {
    let mut out: Option<(f32, f32)> = None;
    let mut add = |x: f32| {
        let (a, b) = out.unwrap_or((x, x));
        out = Some((a.min(x), b.max(x)));
    };
    for (i, p) in points.iter().enumerate() {
        let q = points[(i + 1) % points.len()];
        if (top..=bottom).contains(&p.1) {
            add(p.0);
        }
        for y in [top, bottom] {
            if (p.1 < y) != (q.1 < y) {
                add(p.0 + (q.0 - p.0) * ((y - p.1) / (q.1 - p.1)) as f32);
            }
        }
    }
    out
}

/// The points of an outline for [`Zone::outline`].
pub(crate) fn outline(points: impl IntoIterator<Item = Point>, top: f64) -> Arc<[(f32, f64)]> {
    let points = points.into_iter();
    points.map(|p| (p.x, top + f64::from(p.y))).collect()
}

/// A free stretch of a row, and whether an object is left of it.
type Gap = (f32, f32, bool);

/// What the objects leave free of a row between `left` and `right`; `None`
/// when they do not touch it.
pub(super) fn gaps(
    zones: &[Zone],
    top: f64,
    bottom: f64,
    left: f32,
    right: f32,
) -> Option<Vec<Gap>> {
    let mut free: Vec<Gap> = vec![(left, right, false)];
    let mut touched = false;
    for z in zones {
        let Some((x0, x1)) = z.span(top, bottom) else {
            continue;
        };
        touched = true;
        let taken = match z.sides {
            Sides::Both => (x0, x1),
            Sides::Left => (x0, f32::INFINITY),
            Sides::Right => (f32::NEG_INFINITY, x1),
            Sides::Largest if x0 - left > right - x1 => (x0, f32::INFINITY),
            Sides::Largest => (f32::NEG_INFINITY, x1),
            Sides::None => (f32::NEG_INFINITY, f32::INFINITY),
        };
        free = free
            .into_iter()
            .flat_map(|(a, b, beside)| {
                if taken.1 <= a || taken.0 >= b {
                    return [Some((a, b, beside)), None];
                }
                [
                    (taken.0 > a).then_some((a, taken.0, beside)),
                    (taken.1 < b).then_some((taken.1, b, true)),
                ]
            })
            .flatten()
            .filter(|(a, b, _)| b - a >= NARROW)
            .collect();
    }
    // An object outside the column is in nobody's way.
    (touched && free != [(left, right, false)]).then_some(free)
}

/// Where the text goes on after a break in a line that ends at `y`.
pub(super) fn after(pages: &Pages, y: f64, kind: char, zones: &[Zone]) -> f64 {
    if kind != WRAP_BREAK {
        return pages.after_break(y, kind);
    }
    let page = pages.page_of(y - 1e-6);
    let beside = zones
        .iter()
        // Not what is missing of a narrow column.
        .filter(|z| z.right.is_finite() && z.top < y && pages.page_of(z.bottom) == page);
    beside.map(|z| z.bottom).fold(y, f64::max)
}

impl ParaLayout {
    /// Like [`ParaLayout::flow`], with lines going around `zones`. The first
    /// line starts at `from`, if given, instead of below the space above
    /// the paragraph.
    pub(crate) fn flow_around(
        &mut self,
        text: &str,
        y: f64,
        pages: &Pages,
        from: Option<f64>,
        zones: &[Zone],
    ) -> f32 {
        if self.around {
            self.wrap(text, self.wrap_width);
        }
        if self.unseen {
            return self.flow(y, pages);
        }
        let seen = self.seen_text();
        let text = seen.as_deref().unwrap_or(text);
        // Not where a flow without objects would be.
        self.flowed_at = None;
        let mut pages = *pages;
        let mut cur = from.unwrap_or_else(|| {
            let above = zones.iter().filter(|z| z.sides == Sides::None);
            let mut start = self.starts_at(y, &pages);
            for z in above {
                // The space above the paragraph is below the object.
                if z.top <= start + 1e-3 && z.bottom > start {
                    start = z.bottom;
                }
            }
            start + f64::from(self.lead())
        });
        let (end, blocked) = self.place_lines(y, cur, &mut pages, zones);
        cur = end;
        if let Some(k) = blocked {
            self.around = true;
            let start = self.lines[k].start;
            self.lines.truncate(k);
            cur = self.rows_around(text, start, y, cur, &mut pages, zones);
        }
        cur += f64::from(self.fall + self.after);
        self.foot = pages.foot;
        self.height = ((cur - y) as f32).max(1.0);
        self.height
    }

    /// Lays out the text from `s` on in rows from absolute `cur` on, and
    /// returns where they end.
    fn rows_around(
        &mut self,
        text: &str,
        mut s: usize,
        y: f64,
        mut cur: f64,
        pages: &mut Pages,
        zones: &[Zone],
    ) -> f64 {
        self.leaders.retain(|l| l.0 < s);
        loop {
            if let Some(h) = &mut self.hyphens {
                h.before = self.lines.iter().rev().take_while(|l| l.dash).count() as u32;
            }
            let row = self.row_around(text, s, cur, pages, zones);
            let (at, mut row) = row;
            let above = row.iter().map(|l| l.baseline).fold(0.0, f32::max);
            let below = row.iter().map(|l| l.height - l.baseline);
            let height = above + below.fold(0.0, f32::max);
            for (k, l) in row.iter_mut().enumerate() {
                l.top = (at - y) as f32;
                l.height = height;
                l.baseline = above;
                l.beside = k > 0;
            }
            let Some(last) = row.last() else {
                return cur;
            };
            let (end, breaks) = (last.end, last.breaks);
            let more = end < text.len() || end > s && text.ends_with(is_break);
            cur = at + f64::from(height);
            if let Some(kind) = breaks.filter(|_| more) {
                cur = after(pages, cur, kind, zones);
            }
            self.lines.append(&mut row);
            if !more {
                return cur;
            }
            s = end;
        }
    }

    /// One row of text from `s` on, at `cur` or the first place below with
    /// room for a word, and that place.
    fn row_around(
        &mut self,
        text: &str,
        s: usize,
        mut cur: f64,
        pages: &mut Pages,
        zones: &[Zone],
    ) -> (f64, Vec<Line>) {
        let first = self.lines.is_empty();
        let tabs = text.contains('\t');
        let (left, right) = {
            let g = &self.geometry;
            let label = first
                .then(|| self.label_left())
                .filter(|_| self.label.is_some());
            let start = if first { self.first_left() } else { g.left };
            (label.unwrap_or(start), self.wrap_width - g.right)
        };
        let (ascent, descent) = self.extents(s, s);
        let mut natural = ascent + descent;
        let mut height = natural;
        let mut end = s;
        for turn in 0.. {
            let mut on = *pages;
            let at = self.fit_line(&mut on, cur, f64::from(height), s..end);
            let bottom = at + f64::from(natural);
            let free = gaps(zones, at, bottom, left, right);
            let clear = free.is_none();
            let mut row: Vec<Line> = Vec::new();
            let mut e = s;
            for (a, b, beside) in free.unwrap_or_else(|| vec![(left, right, false)]) {
                let a = if first && row.is_empty() {
                    self.first_start(a, beside)
                } else {
                    a
                };
                let b = b.max(a + 1.0);
                if tabs {
                    self.leaders.retain(|l| l.0 < e);
                    self.set_tabs(text, e, a, b);
                }
                let (next, whole) = match e < text.len() {
                    true => self.line_end(text, e, b - a),
                    false => (e, true),
                };
                if !whole && !clear {
                    continue;
                }
                let last = next == text.len() && !text.ends_with(is_break);
                row.push(self.make_line(text, e, next, (a, b), last));
                e = next;
                if e >= text.len() || text[..e].ends_with(is_break) {
                    break;
                }
            }
            if row.is_empty() {
                // Below the object that ends first.
                let ends = zones.iter().filter(|z| z.touches(at, bottom));
                let next = ends.map(|z| z.bottom).fold(f64::INFINITY, f64::min);
                if next.is_finite() && next > at {
                    cur = next;
                    continue;
                }
                // Nothing left to go below of: take the whole width.
                let (next, _) = self.line_end(text, s, right - left);
                row.push(self.make_line(text, s, next, (left, right), next == text.len()));
            }
            let tall = row.iter().map(|l| l.natural).fold(0.0, f32::max);
            let whole = row.iter().map(|l| l.height).fold(0.0, f32::max);
            let settled = tall <= natural + 1e-3 && whole <= height + 1e-3 && e == end;
            if settled || turn >= TRIES + zones.len() * 2 {
                *pages = on;
                return (at, row);
            }
            (natural, height, end) = (tall.max(natural), whole.max(height), e);
        }
        unreachable!("the loop only ends by returning")
    }

    /// Where the text of the first line starts in a gap, with its label
    /// before it.
    fn first_start(&mut self, gap: f32, beside: bool) -> f32 {
        let (label, start) = (self.label_left(), self.first_left());
        if !beside {
            self.label_dx = 0.0;
            return start;
        }
        if self.label.is_some() {
            self.label_dx = gap - label;
            return gap + (start - label);
        }
        gap + self.geometry.first.max(0.0)
    }

    /// The first line of the row under line `k`'s.
    pub(crate) fn row_below(&self, k: usize) -> Option<usize> {
        (k + 1..self.lines.len()).find(|k| !self.lines[*k].beside)
    }

    /// The last line of the row over line `k`'s.
    pub(crate) fn row_above(&self, k: usize) -> Option<usize> {
        (0..=k)
            .rev()
            .find(|k| !self.lines[*k].beside)?
            .checked_sub(1)
    }

    /// Of the lines beside line `k` the one nearest to `x`.
    pub(crate) fn nearest_in_row(&self, k: usize, x: f32) -> usize {
        let start = (0..=k).rev().find(|k| !self.lines[*k].beside);
        let start = start.unwrap_or(0);
        let end = self.row_below(k).unwrap_or(self.lines.len());
        let away = |k: &usize| {
            let (a, b) = self.lines[*k].room;
            (a - x).max(x - b).max(0.0)
        };
        let near = (start..end).min_by(|a, b| away(a).total_cmp(&away(b)));
        near.unwrap_or(k)
    }
}
