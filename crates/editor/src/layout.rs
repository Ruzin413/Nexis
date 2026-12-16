//! One paragraph shaped once and wrapped to a width. All offsets here are
//! byte offsets into the paragraph.

use ed_text::{Glyph, ShapedText, Shaper};

/// Lines are this many times the font size apart unless the font is taller.
pub(crate) const LINE_SPACING: f32 = 1.2;
const EPS: f32 = 1e-3;

#[derive(Clone, Debug)]
pub(crate) struct Line {
    pub start: usize,
    pub end: usize,
    /// x of `start` in the shaped paragraph.
    pub x0: f32,
    /// Already moved so the line starts at x = 0.
    pub glyphs: Vec<Glyph>,
}

#[derive(Clone, Debug)]
pub(crate) struct Layout {
    pub shaped: ShapedText,
    /// Cursor positions: cluster boundaries that are also grapheme boundaries,
    /// always including 0 and the length.
    pub stops: Vec<usize>,
    breaks: Vec<usize>,
    pub lines: Vec<Line>,
    pub wrap_width: f32,
    pub line_height: f32,
    /// From the line top.
    pub baseline: f32,
}

impl Layout {
    pub fn new<S: Shaper>(shaper: &S, text: &str, size: f32, width: f32) -> Self {
        let shaped = shaper.shape(text, size);
        let len = text.len();
        let valid = |o: &usize| *o <= len && text.is_char_boundary(*o);
        let clusters = sorted(
            shaped
                .clusters
                .iter()
                .map(|c| c.text.start)
                .filter(valid)
                .chain([0, len])
                .collect(),
        );
        let graphemes = sorted(
            shaper
                .graphemes(text)
                .into_iter()
                .filter(valid)
                .chain([0, len])
                .collect(),
        );
        let stops = clusters
            .into_iter()
            .filter(|o| graphemes.binary_search(o).is_ok())
            .collect();
        let breaks = sorted(
            shaper
                .line_breaks(text)
                .into_iter()
                .filter(|o| *o > 0 && valid(o))
                .collect(),
        );
        let (ascent, descent) = if shaped.ascent + shaped.descent > 0.0 {
            (shaped.ascent, shaped.descent)
        } else {
            (size * 0.8, size * 0.2)
        };
        let line_height = (ascent + descent).max(size * LINE_SPACING);
        let mut layout = Self {
            shaped,
            stops,
            breaks,
            lines: Vec::new(),
            wrap_width: width,
            line_height,
            baseline: (line_height - ascent - descent) / 2.0 + ascent,
        };
        layout.rewrap(text, width);
        layout
    }

    pub fn height(&self) -> f64 {
        self.lines.len() as f64 * self.line_height as f64
    }

    /// Greedy wrapping at line-break opportunities that are also cursor
    /// stops. Trailing white space does not count against the width, so it
    /// hangs past the edge. A word wider than the line breaks at the last
    /// cluster that fits, taking at least one cluster.
    pub fn rewrap(&mut self, text: &str, width: f32) {
        self.wrap_width = width;
        let len = text.len();
        let mut ranges = Vec::new();
        let mut s = 0;
        let mut bi = 0;
        while s < len {
            while bi < self.breaks.len() && self.breaks[bi] <= s {
                bi += 1;
            }
            let x0 = self.x(text, s);
            let mut end = None;
            for &b in &self.breaks[bi..] {
                if self.stops.binary_search(&b).is_err() {
                    continue;
                }
                let visible = s + text[s..b].trim_end().len();
                if self.x(text, visible) - x0 <= width + EPS {
                    end = Some(b);
                } else {
                    break;
                }
            }
            let e = end.unwrap_or_else(|| {
                let k = self.stops.partition_point(|&t| t <= s);
                let mut e = self.stops.get(k).copied().unwrap_or(len);
                for &t in self.stops.get(k + 1..).unwrap_or(&[]) {
                    if self.x(text, t) - x0 <= width + EPS {
                        e = t;
                    } else {
                        break;
                    }
                }
                e
            });
            ranges.push((s, e));
            s = e;
        }
        if ranges.is_empty() {
            ranges.push((0, 0));
        }
        self.lines = ranges
            .into_iter()
            .map(|(start, end)| {
                let x0 = self.x(text, start);
                Line {
                    start,
                    end,
                    x0,
                    glyphs: self.glyphs_between(start, end, x0),
                }
            })
            .collect();
    }

    fn glyphs_between(&self, start: usize, end: usize, x0: f32) -> Vec<Glyph> {
        let cs = &self.shaped.clusters;
        let first = cs.partition_point(|c| c.text.start < start);
        let mut out = Vec::new();
        let mut next = 0;
        for c in &cs[first..] {
            if c.text.start >= end {
                break;
            }
            let g0 = c.glyphs.start.max(next);
            let g1 = c.glyphs.end.min(self.shaped.glyphs.len());
            for g in self.shaped.glyphs.get(g0..g1).unwrap_or(&[]) {
                out.push(Glyph { x: g.x - x0, ..*g });
            }
            next = next.max(g1);
        }
        out
    }

    /// x of a position in the shaped paragraph. Inside a cluster (only while
    /// composing or after an edit) it is interpolated by characters.
    pub fn x(&self, text: &str, off: usize) -> f32 {
        let cs = &self.shaped.clusters;
        let n = cs.partition_point(|c| c.text.start <= off);
        let Some(c) = n.checked_sub(1).map(|k| &cs[k]) else {
            return 0.0;
        };
        if off == c.text.start {
            return c.x;
        }
        if off >= c.text.end {
            return c.x + c.advance;
        }
        let (all, before) = match (text.get(c.text.clone()), text.get(c.text.start..off)) {
            (Some(a), Some(b)) => (a.chars().count(), b.chars().count()),
            _ => (c.text.len(), off - c.text.start),
        };
        c.x + c.advance * before as f32 / all.max(1) as f32
    }

    /// x relative to the start of line `k`.
    pub fn line_x(&self, text: &str, k: usize, off: usize) -> f32 {
        self.x(text, off) - self.lines[k].x0
    }

    /// The line showing `off`. A position at a soft wrap is the start of the
    /// next line, unless `upstream`: then it is the end of the earlier line.
    pub fn line_index(&self, off: usize, upstream: bool) -> usize {
        let k = self
            .lines
            .partition_point(|l| l.start <= off)
            .saturating_sub(1);
        if upstream && k > 0 && self.lines[k].start == off {
            k - 1
        } else {
            k
        }
    }

    /// The cursor stop on line `k` nearest to `x`, and whether it is the
    /// upstream end of a soft-wrapped line.
    pub fn hit(&self, text: &str, k: usize, x: f32) -> (usize, bool) {
        let line = &self.lines[k];
        let last = k + 1 == self.lines.len();
        let lo = self.stops.partition_point(|&s| s < line.start);
        let hi = self.stops.partition_point(|&s| s <= line.end);
        let mut best = (line.start, false);
        let mut best_d = f32::INFINITY;
        for &s in &self.stops[lo..hi] {
            let d = (self.x(text, s) - line.x0 - x).abs();
            if d < best_d {
                best_d = d;
                best = (s, !last && s == line.end && s != line.start);
            }
        }
        best
    }

    pub fn prev_stop(&self, off: usize) -> usize {
        let k = self.stops.partition_point(|&s| s < off);
        k.checked_sub(1).map_or(0, |k| self.stops[k])
    }

    pub fn next_stop(&self, off: usize) -> usize {
        let k = self.stops.partition_point(|&s| s <= off);
        self.stops
            .get(k)
            .or(self.stops.last())
            .copied()
            .unwrap_or(0)
    }

    pub fn floor_stop(&self, off: usize) -> usize {
        let k = self.stops.partition_point(|&s| s <= off);
        k.checked_sub(1).map_or(0, |k| self.stops[k])
    }

    pub fn ceil_stop(&self, off: usize) -> usize {
        let k = self.stops.partition_point(|&s| s < off);
        self.stops
            .get(k)
            .or(self.stops.last())
            .copied()
            .unwrap_or(0)
    }
}

fn sorted(mut v: Vec<usize>) -> Vec<usize> {
    v.sort_unstable();
    v.dedup();
    v
}
