//! Places in an equation, and where they are on the page.

use std::ops::Range;

use ed_render::{Point, Rect};
use unicode_segmentation::UnicodeSegmentation;

use crate::layout::{Layout, RowBox, Step};
use crate::tree::*;

/// A place for the caret: the way to a row, and how far in it. The bytes of
/// text count there, and every other part counts as one.
#[derive(Clone, Debug, PartialEq, Eq, Default, Hash)]
pub struct Place {
    pub path: Vec<Step>,
    pub at: usize,
}

/// What a part counts in its row.
pub fn units(node: &Node) -> usize {
    match &node.kind {
        Kind::Text(t) => t.text.len(),
        _ => 1,
    }
}

pub fn length(row: &Row) -> usize {
    row.iter().map(units).sum()
}

/// The part that begins at or holds `at`, and how far in it that is.
pub fn part_at(row: &Row, at: usize) -> Option<(usize, usize)> {
    let mut start = 0;
    for (i, node) in row.iter().enumerate() {
        let n = units(node);
        if at < start + n {
            return Some((i, at - start));
        }
        start += n;
    }
    None
}

/// Where part `node` begins.
pub fn start_of(row: &Row, node: usize) -> usize {
    row.iter().take(node).map(units).sum()
}

/// The next place in the text or behind the part; the length at the end.
pub fn next_stop(row: &Row, at: usize) -> usize {
    match part_at(row, at) {
        Some((i, inside)) => match row[i].as_text() {
            Some(t) => {
                let rest = t.text.get(inside..).unwrap_or_default();
                at + rest.graphemes(true).next().map_or(1, str::len)
            }
            None => at + 1,
        },
        None => length(row),
    }
}

pub fn previous_stop(row: &Row, at: usize) -> usize {
    let Some((i, inside)) = at.checked_sub(1).and_then(|b| part_at(row, b)) else {
        return 0;
    };
    match row[i].as_text() {
        Some(t) => {
            let before = t.text.get(..inside + 1).unwrap_or_default();
            at - before.graphemes(true).next_back().map_or(1, str::len)
        }
        None => at - 1,
    }
}

pub fn row_at<'a>(row: &'a Row, path: &[Step]) -> Option<&'a Row> {
    let mut row = row;
    for step in path {
        row = row.get(step.node)?.slots().into_iter().nth(step.slot)?;
    }
    Some(row)
}

pub fn row_at_mut<'a>(row: &'a mut Row, path: &[Step]) -> Option<&'a mut Row> {
    let mut row = row;
    for step in path {
        row = row
            .get_mut(step.node)?
            .slots_mut()
            .into_iter()
            .nth(step.slot)?;
    }
    Some(row)
}

/// The row that holds both places, and what is between them there: a part
/// that holds one of them counts whole.
pub fn between(row: &Row, a: &Place, b: &Place) -> (Vec<Step>, Range<usize>) {
    let common = a
        .path
        .iter()
        .zip(&b.path)
        .take_while(|(a, b)| a == b)
        .count();
    let path = a.path[..common].to_vec();
    let Some(row) = row_at(row, &path) else {
        return (Vec::new(), 0..0);
    };
    let of = |p: &Place| match p.path.get(common) {
        Some(step) => {
            let start = start_of(row, step.node);
            (start, start + 1)
        }
        None => (p.at, p.at),
    };
    let (a, b) = (of(a), of(b));
    (path, a.0.min(b.0)..a.1.max(b.1))
}

impl RowBox {
    fn stop(&self, at: usize) -> Option<Point> {
        // On a break the place is the start of the new line.
        let found = self.stops.iter().rev().find(|(n, _)| *n == at);
        let before = || {
            self.stops
                .iter()
                .filter(|(n, _)| *n < at)
                .max_by_key(|(n, _)| *n)
        };
        found
            .or_else(before)
            .or(self.stops.first())
            .map(|(_, p)| *p)
    }

    fn letter(&self, p: Point, w: f32) -> Rect {
        Rect::new(p.x, p.y - 0.78 * self.size, w, 1.02 * self.size)
    }
}

impl Layout {
    fn row(&self, path: &[Step]) -> Option<&RowBox> {
        self.rows.iter().find(|r| r.path == path)
    }

    /// The caret at a place, without a width.
    pub fn caret(&self, place: &Place) -> Option<Rect> {
        let row = self.row(&place.path)?;
        Some(row.letter(row.stop(place.at)?, 0.0))
    }

    /// What to paint behind a selection.
    pub fn selected(&self, path: &[Step], range: Range<usize>) -> Vec<Rect> {
        let Some(row) = self.row(path) else {
            return Vec::new();
        };
        let mut out: Vec<Rect> = Vec::new();
        let (Some(first), Some(last)) = (row.stop(range.start), row.stop(range.end)) else {
            return out;
        };
        let is_one_line = row.stops.iter().all(|(_, p)| p.y == first.y);
        if is_one_line {
            let (y, h) = (row.rect.y, row.rect.h);
            return vec![Rect::new(first.x, y, (last.x - first.x).max(0.0), h)];
        }
        let mut lines: Vec<f32> = row.stops.iter().map(|(_, p)| p.y).collect();
        lines.dedup();
        for y in lines.into_iter().filter(|y| (first.y..=last.y).contains(y)) {
            let left = if y == first.y {
                first.x
            } else {
                row.stops_on(y).fold(f32::MAX, f32::min)
            };
            let right = if y == last.y {
                last.x
            } else {
                row.rect.x + row.rect.w
            };
            out.push(row.letter(Point::new(left, y), (right - left).max(0.0)));
        }
        out
    }

    /// The place nearest to a point.
    pub fn place_at(&self, p: Point) -> Place {
        let distance = |r: &Rect| {
            let dx = (r.x - p.x).max(p.x - r.x - r.w).max(0.0);
            let dy = (r.y - p.y).max(p.y - r.y - r.h).max(0.0);
            dx * dx + dy * dy
        };
        // Of rows inside each other the deepest.
        let rows = self.rows.iter().filter(|r| !r.stops.is_empty());
        let nearest = rows.min_by(|a, b| {
            let by_place = distance(&a.rect).total_cmp(&distance(&b.rect));
            by_place.then(b.path.len().cmp(&a.path.len()))
        });
        let Some(row) = nearest else {
            return Place::default();
        };
        let to = |q: &Point| {
            (
                4.0 * (q.y - p.y).abs() * f32::from(row.is_broken()),
                (q.x - p.x).abs(),
            )
        };
        let at = row.stops.iter().min_by(|a, b| {
            let (a, b) = (to(&a.1), to(&b.1));
            a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
        });
        Place {
            path: row.path.clone(),
            at: at.map_or(0, |(at, _)| *at),
        }
    }

    /// The place above or below, or None where the equation ends.
    pub fn vertical(&self, from: &Place, up: bool) -> Option<Place> {
        let row = self.row(&from.path)?;
        let here = row.stop(from.at)?;
        let is_there = |y: f32| {
            if up {
                y < here.y - 0.01
            } else {
                y > here.y + 0.01
            }
        };
        // First within the innermost part, then further out: there the other
        // parts of the same fraction or sum come before what is around it.
        let depths = (0..=from.path.len()).rev();
        for (depth, beside) in depths.flat_map(|d| [(d, true), (d, false)]) {
            let own = from.path.get(depth).map(|s| s.node);
            if beside && own.is_none() {
                continue;
            }
            let rows = self.rows.iter().filter(|r| {
                r.path.starts_with(&from.path[..depth])
                    && (!beside || r.path.get(depth).map(|s| s.node) == own)
            });
            let stops = rows.flat_map(|r| {
                // Another row of the same part, or another line of this one.
                r.stops
                    .iter()
                    .filter(|(_, p)| is_there(p.y))
                    .map(move |(at, p)| (r, *at, *p))
            });
            let best = stops.min_by(|a, b| {
                let far = |p: Point| (p.y - here.y).abs() * 2.0 + (p.x - here.x).abs();
                far(a.2)
                    .total_cmp(&far(b.2))
                    .then(b.0.path.len().cmp(&a.0.path.len()))
            });
            if let Some((r, at, _)) = best {
                return Some(Place {
                    path: r.path.clone(),
                    at,
                });
            }
        }
        None
    }
}

impl RowBox {
    fn is_broken(&self) -> bool {
        self.stops.windows(2).any(|w| w[0].1.y != w[1].1.y)
    }

    fn stops_on(&self, y: f32) -> impl Iterator<Item = f32> {
        self.stops
            .iter()
            .filter(move |(_, p)| p.y == y)
            .map(|(_, p)| p.x)
    }
}
