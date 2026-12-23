//! Plain-text editing core for the spike: buffer, wrapping, cursor, selection,
//! input-method composition. No UI dependency; the app forwards events here
//! and paints `display_list`.
//!
//! Paragraphs are stored separately, shaped lazily and only when their text
//! changes, and rewrapped (not reshaped) when the width changes. Paragraphs
//! not yet laid out have an estimated height. The scroll position is held as
//! a paragraph plus an offset into it, so correcting an estimate above the
//! viewport does not move the visible text.
//!
//! Every change can also go through [`ed_model::history::History`]: `Editor`
//! is a [`Document`] whose operations are [`Edit`]s, and the inverse of an
//! edit holds only the text it removed.

mod fenwick;
pub mod frame;
mod layout;
pub mod picture;
pub mod rich;
#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::ops::Range;

use ed_model::history::Document;
use ed_render::{Color, DisplayList, Item, Point, Rect};
use ed_text::Shaper;

use fenwick::Fenwick;
use layout::{LINE_SPACING, Layout};

const TEXT_COLOR: Color = Color(0x000000FF);
const SELECTION_COLOR: Color = Color(0xB4D5FEFF);
const CURSOR_COLOR: Color = Color(0x000000FF);
const UNDERLINE_COLOR: Color = Color(0x000000FF);
const CURSOR_WIDTH: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    LineStart,
    LineEnd,
    DocStart,
    DocEnd,
}

struct Para {
    text: String,
    len16: usize,
    chars: usize,
    words: usize,
    /// `None` once the text changed; reshaped when next needed.
    layout: Option<Layout>,
}

impl Para {
    fn new(text: String) -> Self {
        let mut p = Self {
            text: String::new(),
            len16: 0,
            chars: 0,
            words: 0,
            layout: None,
        };
        p.set_text(text);
        p
    }

    fn set_text(&mut self, text: String) {
        self.len16 = text.encode_utf16().count();
        self.chars = text.chars().count();
        self.words = count_words(&text);
        self.text = text;
        self.layout = None;
    }
}

/// Positions are UTF-8 byte offsets into the whole text. Paragraphs end with
/// `\n`. The `_utf16` methods exist because GPUI's input handler counts UTF-16.
///
/// The cursor never lands inside a cluster after a movement. Edits may leave
/// it inside one (composition, or text joining a following cluster).
///
/// A position at a soft wrap belongs to the start of the next line. The
/// exception is a cursor that got there by End, by a click past the end of
/// the earlier line, or by Up/Down onto that end: it is drawn at the end of
/// the earlier line. Any other movement or edit drops that exception.
///
/// Call `set_viewport` before painting; until then the text does not wrap and
/// the viewport is 600 pixels tall.
pub struct Editor<S: Shaper> {
    shaper: S,
    font_size: f32,
    paras: Vec<Para>,
    /// Per paragraph: byte length + 1, UTF-16 length + 1, height.
    bytes: Fenwick<i64>,
    units: Fenwick<i64>,
    heights: Fenwick<f64>,
    anchor: usize,
    head: usize,
    upstream: bool,
    goal_x: Option<f32>,
    composition: Option<Range<usize>>,
    width: f32,
    height: f32,
    /// The viewport top is `scroll_off` pixels into paragraph `scroll_para`.
    /// Negative only in paragraph 0, down to `-inset_top`.
    scroll_para: usize,
    scroll_off: f64,
    inset_top: f64,
    inset_bottom: f64,
    min_height: f64,
    words: usize,
    show_cursor: bool,
    /// Where the last `replace` put its text, and the text it removed.
    last_change: Option<(Range<usize>, String)>,
}

impl<S: Shaper> Editor<S> {
    /// `\r\n` and `\r` in `text` become `\n`.
    pub fn new(shaper: S, text: &str, font_size: f32) -> Self {
        let font_size = if font_size.is_finite() && font_size > 0.0 {
            font_size
        } else {
            16.0
        };
        let paras: Vec<Para> = normalise(text)
            .split('\n')
            .map(|t| Para::new(t.to_string()))
            .collect();
        let mut ed = Self {
            shaper,
            font_size,
            paras,
            bytes: Fenwick::default(),
            units: Fenwick::default(),
            heights: Fenwick::default(),
            anchor: 0,
            head: 0,
            upstream: false,
            goal_x: None,
            composition: None,
            width: f32::INFINITY,
            height: 600.0,
            scroll_para: 0,
            scroll_off: 0.0,
            inset_top: 0.0,
            inset_bottom: 0.0,
            min_height: 0.0,
            words: 0,
            show_cursor: true,
            last_change: None,
        };
        let heights = ed.paras.iter().map(|p| ed.estimate(p)).collect();
        ed.rebuild_index(heights);
        ed
    }

    pub fn shaper(&self) -> &S {
        &self.shaper
    }

    pub fn text(&self) -> String {
        let parts: Vec<&str> = self.paras.iter().map(|p| p.text.as_str()).collect();
        parts.join("\n")
    }

    pub fn text_in(&self, range: Range<usize>) -> String {
        let (a, b) = (range.start.min(range.end), range.start.max(range.end));
        let (pi, ls) = self.locate(a);
        let (pj, le) = self.locate(b);
        if pi == pj {
            return self.paras[pi].text[ls..le].to_string();
        }
        let mut out = self.paras[pi].text[ls..].to_string();
        for p in &self.paras[pi + 1..pj] {
            out.push('\n');
            out.push_str(&p.text);
        }
        out.push('\n');
        out.push_str(&self.paras[pj].text[..le]);
        out
    }

    /// Wrap width and viewport height, in logical pixels.
    pub fn set_viewport(&mut self, width: f32, height: f32) {
        let width = width.max(1.0);
        let height = height.max(0.0);
        if width != self.width {
            self.width = width;
            let heights = self.paras.iter().map(|p| self.estimate(p)).collect();
            self.heights = Fenwick::new(heights);
        }
        self.height = height;
    }

    pub fn scroll_by(&mut self, dy: f32) {
        if !dy.is_finite() {
            return;
        }
        let dy = dy as f64;
        let vh = self.height as f64;
        if dy.abs() > (4.0 * vh).max(2000.0) {
            // A long jump: go by the estimates instead of laying out every
            // paragraph passed over.
            let top = self.inset_top;
            let max = (self.heights.total() + self.bottom_extra() - vh).max(-top);
            let y = (self.scroll_y() + dy).clamp(-top, max);
            if y < 0.0 {
                self.scroll_para = 0;
                self.scroll_off = y;
            } else {
                self.scroll_para = self.heights.find(y);
                self.scroll_off = (y - self.heights.prefix(self.scroll_para)).max(0.0);
            }
        } else if dy < 0.0 {
            self.scroll_up(-dy);
        } else {
            self.scroll_off += dy;
        }
        self.settle_viewport();
    }

    /// Empty space that scrolls with the text: `top` above the first line,
    /// at least `bottom` below the last, and at least `min_height` in all, as
    /// around the text on a page. Display list and point coordinates stay
    /// relative to the viewport, with the first line at y = `top` when
    /// scrolled to the top.
    pub fn set_insets(&mut self, top: f32, bottom: f32, min_height: f32) {
        let ok = |v: f32| {
            if v.is_finite() {
                v.max(0.0) as f64
            } else {
                0.0
            }
        };
        let old_top = self.inset_top;
        self.inset_top = ok(top);
        self.inset_bottom = ok(bottom);
        self.min_height = ok(min_height);
        if self.scroll_para == 0 && self.scroll_off <= 0.0 && self.scroll_off == -old_top {
            // Stay at the very top.
            self.scroll_off = -self.inset_top;
        }
        self.settle_viewport();
    }

    /// Distance from the top of the content (insets included) to the top of
    /// the viewport.
    pub fn scroll_offset(&self) -> f64 {
        self.scroll_y() + self.inset_top
    }

    /// Height of the text and insets. Paragraphs not laid out yet count with
    /// their estimated height.
    pub fn content_height(&self) -> f64 {
        self.inset_top + self.heights.total() + self.bottom_extra()
    }

    /// Runs of characters between white space, as Word counts words. Kept up
    /// to date per paragraph, so reading it costs nothing.
    pub fn word_count(&self) -> usize {
        self.words
    }

    /// Whether `display_list` includes the cursor, as when the view has focus.
    pub fn set_cursor_visible(&mut self, visible: bool) {
        self.show_cursor = visible;
    }

    /// Replace the selection (or the composition, if any) and end composition.
    pub fn insert(&mut self, text: &str) {
        let range = self.composition.clone().unwrap_or_else(|| self.sel_range());
        let r = self.replace(range, text);
        self.set_cursor(r.end);
        self.reveal();
    }

    pub fn backspace(&mut self) {
        let sel = self.sel_range();
        if !sel.is_empty() {
            let r = self.replace(sel, "");
            self.set_cursor(r.start);
        } else if self.head > 0 {
            let (i, l) = self.locate(self.head);
            let start = self.para_start(i);
            let from = if l == 0 {
                start - 1
            } else {
                self.ensure_layout(i);
                let prev = self.layout(i).prev_stop(l);
                let cluster = &self.paras[i].text[prev..l];
                match cluster.chars().next_back() {
                    Some(last)
                        if cluster.chars().nth(1).is_some()
                            && cluster.chars().any(is_devanagari) =>
                    {
                        start + l - last.len_utf8()
                    }
                    _ => start + prev,
                }
            };
            let r = self.replace(from..start + l, "");
            self.set_cursor(r.start);
        }
        self.reveal();
    }

    pub fn delete_forward(&mut self) {
        let sel = self.sel_range();
        if !sel.is_empty() {
            let r = self.replace(sel, "");
            self.set_cursor(r.start);
        } else {
            let (i, l) = self.locate(self.head);
            let start = self.para_start(i);
            let to = if l < self.paras[i].text.len() {
                self.ensure_layout(i);
                start + self.layout(i).next_stop(l)
            } else {
                (start + l + 1).min(self.len())
            };
            if to > start + l {
                let r = self.replace(start + l..to, "");
                self.set_cursor(r.start);
            }
        }
        self.reveal();
    }

    pub fn move_cursor(&mut self, motion: Motion, extend: bool) {
        let sel = self.sel_range();
        let collapse = !extend && !sel.is_empty();
        let mut goal_x = None;
        let mut upstream = false;
        let head = match motion {
            Motion::Left if collapse => self.snap(sel.start, false),
            Motion::Right if collapse => self.snap(sel.end, true),
            Motion::Left => self.prev_pos(self.head),
            Motion::Right => self.next_pos(self.head),
            Motion::WordLeft => self.word_left(self.head),
            Motion::WordRight => self.word_right(self.head),
            Motion::Up | Motion::Down => {
                let (h, up, gx) = self.vertical(motion == Motion::Down);
                goal_x = Some(gx);
                upstream = up;
                h
            }
            Motion::LineStart | Motion::LineEnd => {
                let (i, l) = self.locate(self.head);
                self.ensure_layout(i);
                let lay = self.layout(i);
                let k = lay.line_index(l, self.upstream);
                let line = &lay.lines[k];
                let start = self.para_start(i);
                if motion == Motion::LineStart {
                    start + line.start
                } else {
                    upstream = k + 1 < lay.lines.len() && line.end > line.start;
                    start + line.end
                }
            }
            Motion::DocStart => 0,
            Motion::DocEnd => self.len(),
        };
        self.head = head;
        if !extend {
            self.anchor = head;
        }
        self.upstream = upstream;
        self.goal_x = goal_x;
        self.reveal();
    }

    pub fn click(&mut self, at: Point, extend: bool) {
        self.settle_viewport();
        let (g, upstream) = self.hit_point(at);
        self.head = g;
        if !extend {
            self.anchor = g;
        }
        self.upstream = upstream;
        self.goal_x = None;
        self.reveal();
    }

    pub fn select_word_at(&mut self, at: Point) {
        self.settle_viewport();
        let (g, _) = self.hit_point(at);
        let (i, l) = self.locate(g);
        self.ensure_layout(i);
        let text = &self.paras[i].text;
        let r = self.shaper.word_at(text, l);
        let s = r.start.min(l);
        let e = r.end.min(text.len()).max(l);
        let start = self.para_start(i);
        let (s, e) = {
            let lay = self.layout(i);
            (lay.floor_stop(s), lay.ceil_stop(e))
        };
        self.anchor = start + s;
        self.head = start + e;
        self.upstream = false;
        self.goal_x = None;
        self.reveal();
    }

    /// Selects the whole paragraph at `at`, with its end.
    pub fn select_paragraph_at(&mut self, at: Point) {
        self.settle_viewport();
        let (g, _) = self.hit_point(at);
        let (i, _) = self.locate(g);
        self.anchor = self.para_start(i);
        self.head = (self.anchor + self.paras[i].text.len() + 1).min(self.len());
        self.upstream = false;
        self.goal_x = None;
        self.reveal();
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.head = self.len();
        self.upstream = false;
        self.goal_x = None;
        self.reveal();
    }

    /// `(anchor, head)`; the cursor is at `head`.
    pub fn selection(&self) -> (usize, usize) {
        (self.anchor, self.head)
    }

    // Input method support, shaped after GPUI's `EntityInputHandler`.

    /// Replace `range`, else the composition, else the selection, and end
    /// composition. The cursor goes after the new text.
    pub fn replace_utf16(&mut self, range: Option<Range<usize>>, text: &str) {
        let range = self.target_range(range);
        let r = self.replace(range, text);
        self.set_cursor(r.end);
        self.reveal();
    }

    /// Replace `range`, else the composition, else the selection, and mark the
    /// new text as being composed. `selected` is relative to the new text; the
    /// cursor goes after it if `selected` is `None`. Empty text ends
    /// composition.
    pub fn compose_utf16(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) {
        let range = self.target_range(range);
        let text = normalise(text);
        let r = self.replace(range, &text);
        if r.is_empty() {
            self.set_cursor(r.start);
        } else {
            self.composition = Some(r.clone());
            match selected {
                Some(s) => {
                    self.anchor = r.start + utf16_to_byte(&text, s.start);
                    self.head = r.start + utf16_to_byte(&text, s.end);
                }
                None => self.set_cursor(r.end),
            }
        }
        self.reveal();
    }

    pub fn end_composition(&mut self) {
        self.composition = None;
    }

    pub fn composition_utf16(&self) -> Option<Range<usize>> {
        self.composition
            .as_ref()
            .map(|c| self.to_utf16(c.start)..self.to_utf16(c.end))
    }

    pub fn selection_utf16(&self) -> (Range<usize>, /* reversed */ bool) {
        let r = self.sel_range();
        (
            self.to_utf16(r.start)..self.to_utf16(r.end),
            self.head < self.anchor,
        )
    }

    pub fn text_utf16(&self, range: Range<usize>) -> String {
        self.text_in(self.range_from_utf16(range))
    }

    /// Viewport coordinates, for placing the candidate window.
    pub fn bounds_utf16(&self, range: Range<usize>) -> Option<Rect> {
        let r = self.range_from_utf16(range);
        let (i, l) = self.locate(r.start);
        let start = self.para_start(i);
        let text = &self.paras[i].text;
        let lay = self.layout(i);
        let k = lay.line_index(l, self.upstream && r.start == self.head);
        let line_end = start + lay.lines[k].end;
        let x0 = lay.line_x(text, k, l);
        let x1 = lay.line_x(text, k, r.end.min(line_end) - start);
        let lh = lay.line_height as f64;
        let y = self.heights.prefix(i) + k as f64 * lh - self.scroll_y();
        Some(Rect {
            x: x0,
            y: y as f32,
            w: (x1 - x0).max(0.0),
            h: lh as f32,
        })
    }

    pub fn offset_utf16_at(&self, at: Point) -> usize {
        self.to_utf16(self.hit_point(at).0)
    }

    /// Only what is visible: selection, text, composition underline, cursor.
    pub fn display_list(&mut self) -> DisplayList {
        self.settle_viewport();
        let sel = self.sel_range();
        let size = self.font_size;
        let newline_w = size * 0.4;
        let vh = self.height as f64;
        let (mut sel_items, mut text_items, mut under_items, mut cursor_items) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut i = self.scroll_para;
        let mut y = -self.scroll_off;
        let mut start = self.para_start(i);
        while i < self.paras.len() && y < vh {
            self.ensure_layout(i);
            let text = &self.paras[i].text;
            let end = start + text.len();
            let lay = self.layout(i);
            let lh = lay.line_height as f64;
            let cursor_line = (sel.is_empty() && (start..=end).contains(&self.head))
                .then(|| lay.line_index(self.head - start, self.upstream));
            for (k, line) in lay.lines.iter().enumerate() {
                let top = y + k as f64 * lh;
                if top + lh <= 0.0 {
                    continue;
                }
                if top >= vh {
                    break;
                }
                let last = k + 1 == lay.lines.len();
                let (ls, le) = (start + line.start, start + line.end);
                let x = |g: usize| lay.line_x(text, k, g - start);
                let row = |x0: f32, x1: f32| Rect {
                    x: x0,
                    y: top as f32,
                    w: x1 - x0,
                    h: lh as f32,
                };
                if !sel.is_empty() {
                    let (a, b) = (sel.start.max(ls), sel.end.min(le));
                    let newline = last && sel.end > end && sel.start <= end;
                    if a < b || newline {
                        let extra = if newline { newline_w } else { 0.0 };
                        sel_items.push(Item::Rect {
                            rect: row(x(a), x(b) + extra),
                            color: SELECTION_COLOR,
                        });
                    }
                }
                if !line.glyphs.is_empty() {
                    text_items.push(Item::Glyphs {
                        origin: Point {
                            x: 0.0,
                            y: (top + lay.baseline as f64) as f32,
                        },
                        size,
                        color: TEXT_COLOR,
                        glyphs: line.glyphs.clone(),
                    });
                }
                if let Some(c) = &self.composition {
                    let (a, b) = (c.start.max(ls), c.end.min(le));
                    if a < b {
                        let uy = (top + lh) as f32 - 1.0;
                        under_items.push(Item::Line {
                            from: Point { x: x(a), y: uy },
                            to: Point { x: x(b), y: uy },
                            width: 1.0,
                            color: UNDERLINE_COLOR,
                        });
                    }
                }
                if self.show_cursor && cursor_line == Some(k) {
                    let cx = x(self.head);
                    cursor_items.push(Item::Rect {
                        rect: row(cx, cx + CURSOR_WIDTH),
                        color: CURSOR_COLOR,
                    });
                }
            }
            y += lay.height();
            start = end + 1;
            i += 1;
        }
        sel_items.extend(text_items);
        sel_items.extend(under_items);
        sel_items.extend(cursor_items);
        DisplayList { items: sel_items }
    }

    // ---- Offsets ----

    fn len(&self) -> usize {
        (self.bytes.total() - 1) as usize
    }

    fn para_start(&self, i: usize) -> usize {
        self.bytes.prefix(i) as usize
    }

    /// Paragraph and offset in it, clamped to the text and floored to a char
    /// boundary.
    fn locate(&self, g: usize) -> (usize, usize) {
        let g = g.min(self.len());
        let i = self.bytes.find(g as i64);
        let text = &self.paras[i].text;
        let mut l = (g - self.para_start(i)).min(text.len());
        while !text.is_char_boundary(l) {
            l -= 1;
        }
        (i, l)
    }

    fn sel_range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    fn set_cursor(&mut self, g: usize) {
        self.anchor = g;
        self.head = g;
    }

    fn to_utf16(&self, g: usize) -> usize {
        let (i, l) = self.locate(g);
        self.units.prefix(i) as usize + self.paras[i].text[..l].encode_utf16().count()
    }

    /// Clamped to the text; an offset inside a surrogate pair moves to the
    /// start of its character.
    fn byte_at_utf16(&self, u: usize) -> usize {
        let u = u.min((self.units.total() - 1) as usize);
        let i = self.units.find(u as i64);
        let local = u - self.units.prefix(i) as usize;
        self.para_start(i) + utf16_to_byte(&self.paras[i].text, local)
    }

    fn range_from_utf16(&self, r: Range<usize>) -> Range<usize> {
        let (a, b) = (self.byte_at_utf16(r.start), self.byte_at_utf16(r.end));
        a.min(b)..a.max(b)
    }

    fn target_range(&self, range: Option<Range<usize>>) -> Range<usize> {
        match range {
            Some(r) => self.range_from_utf16(r),
            None => self.composition.clone().unwrap_or_else(|| self.sel_range()),
        }
    }

    // ---- Editing ----

    /// Replace a byte range and return where the new text now lies. Ends
    /// composition. Only paragraphs whose text changed lose their layout.
    fn replace(&mut self, range: Range<usize>, text: &str) -> Range<usize> {
        let text = normalise(text);
        let (pi, ls) = self.locate(range.start.min(range.end));
        let (pj, le) = self.locate(range.start.max(range.end));
        let start = self.para_start(pi) + ls;
        let removed = self.text_in(start..self.para_start(pj) + le);
        self.last_change = Some((start..start + text.len(), removed));
        let mut joined = String::with_capacity(ls + text.len() + self.paras[pj].text.len() - le);
        joined.push_str(&self.paras[pi].text[..ls]);
        joined.push_str(&text);
        joined.push_str(&self.paras[pj].text[le..]);
        self.composition = None;
        self.goal_x = None;
        self.upstream = false;

        if pi == pj && !text.contains('\n') {
            let p = &mut self.paras[pi];
            let old_words = p.words;
            p.set_text(joined);
            self.words = self.words - old_words + p.words;
            let (len, len16) = (p.text.len() as i64, p.len16 as i64);
            self.bytes.set(pi, len + 1);
            self.units.set(pi, len16 + 1);
            // The old height stays as the estimate until it is laid out again.
            return start..start + text.len();
        }

        let mut heights = self.heights.vals().to_vec();
        let old_heights: Vec<f64> = heights[pi..=pj].to_vec();
        let mut removed: Vec<Option<Para>> = self.paras.drain(pi..=pj).map(Some).collect();
        let r = removed.len();
        let pieces: Vec<&str> = joined.split('\n').collect();
        let m = pieces.len();
        let mut new_paras = Vec::with_capacity(m);
        let mut new_heights = Vec::with_capacity(m);
        for (idx, piece) in pieces.iter().enumerate() {
            // Keep the layout of a paragraph whose text did not change, as on
            // Enter at the start or end of a paragraph.
            let reuse = [(idx == 0, 0), (idx + 1 == m, r - 1)]
                .into_iter()
                .find(|&(ok, k)| ok && removed[k].as_ref().is_some_and(|p| p.text == *piece))
                .map(|(_, k)| k);
            match reuse.and_then(|k| removed[k].take().map(|p| (p, old_heights[k]))) {
                Some((p, h)) => {
                    new_paras.push(p);
                    new_heights.push(h);
                }
                None => {
                    let p = Para::new(piece.to_string());
                    new_heights.push(self.estimate(&p));
                    new_paras.push(p);
                }
            }
        }
        self.paras.splice(pi..pi, new_paras);
        heights.splice(pi..=pj, new_heights);
        self.rebuild_index(heights);
        if self.scroll_para > pj {
            self.scroll_para = self.scroll_para + m - r;
        } else if self.scroll_para > pi {
            self.scroll_para = pi;
        }
        start..start + text.len()
    }

    // ---- Movement ----

    fn snap(&mut self, g: usize, up: bool) -> usize {
        let (i, l) = self.locate(g);
        self.ensure_layout(i);
        let lay = self.layout(i);
        self.para_start(i)
            + if up {
                lay.ceil_stop(l)
            } else {
                lay.floor_stop(l)
            }
    }

    fn prev_pos(&mut self, g: usize) -> usize {
        let (i, l) = self.locate(g);
        let start = self.para_start(i);
        if l == 0 {
            return start.saturating_sub(1);
        }
        self.ensure_layout(i);
        start + self.layout(i).prev_stop(l)
    }

    fn next_pos(&mut self, g: usize) -> usize {
        let (i, l) = self.locate(g);
        let start = self.para_start(i);
        if l >= self.paras[i].text.len() {
            return (start + l + 1).min(self.len());
        }
        self.ensure_layout(i);
        start + self.layout(i).next_stop(l)
    }

    /// To the end of the word at or after the cursor, skipping white space.
    fn word_right(&mut self, g: usize) -> usize {
        let (i, l) = self.locate(g);
        let text = &self.paras[i].text;
        if l >= text.len() {
            return self.next_pos(g);
        }
        let mut p = l;
        for c in text[l..].chars().take_while(|c| c.is_whitespace()) {
            p += c.len_utf8();
        }
        let target = if p >= text.len() {
            text.len()
        } else {
            let r = self.shaper.word_at(text, p);
            if r.end > p { r.end.min(text.len()) } else { p }
        };
        self.ensure_layout(i);
        let t = self.layout(i).ceil_stop(target);
        if t > l {
            self.para_start(i) + t
        } else {
            self.next_pos(g)
        }
    }

    /// To the start of the word before the cursor, skipping white space.
    fn word_left(&mut self, g: usize) -> usize {
        let (i, l) = self.locate(g);
        if l == 0 {
            return self.prev_pos(g);
        }
        let text = &self.paras[i].text;
        let mut p = l;
        for c in text[..l].chars().rev().take_while(|c| c.is_whitespace()) {
            p -= c.len_utf8();
        }
        let target = match text[..p].chars().next_back() {
            None => 0,
            Some(c) => {
                let at = p - c.len_utf8();
                let r = self.shaper.word_at(text, at);
                if r.start <= at { r.start } else { at }
            }
        };
        self.ensure_layout(i);
        let t = self.layout(i).floor_stop(target);
        if t < l {
            self.para_start(i) + t
        } else {
            self.prev_pos(g)
        }
    }

    /// New head, its affinity, and the preferred x to keep.
    fn vertical(&mut self, down: bool) -> (usize, bool, f32) {
        let (i, l) = self.locate(self.head);
        self.ensure_layout(i);
        let (k, lines, goal_x) = {
            let lay = self.layout(i);
            let k = lay.line_index(l, self.upstream);
            let gx = self
                .goal_x
                .unwrap_or_else(|| lay.line_x(&self.paras[i].text, k, l));
            (k, lay.lines.len(), gx)
        };
        let (ti, tk) = if down {
            if k + 1 < lines {
                (i, k + 1)
            } else if i + 1 < self.paras.len() {
                (i + 1, 0)
            } else {
                return (self.len(), false, goal_x);
            }
        } else if k > 0 {
            (i, k - 1)
        } else if i > 0 {
            self.ensure_layout(i - 1);
            (i - 1, self.layout(i - 1).lines.len() - 1)
        } else {
            return (0, false, goal_x);
        };
        self.ensure_layout(ti);
        let (t, up) = self.layout(ti).hit(&self.paras[ti].text, tk, goal_x);
        (self.para_start(ti) + t, up, goal_x)
    }

    fn hit_point(&self, at: Point) -> (usize, bool) {
        let y = self.scroll_y() + at.y as f64;
        if y.is_nan() || y < 0.0 {
            return (0, false);
        }
        let i = self.heights.find(y);
        let lay = self.layout(i);
        let row = ((y - self.heights.prefix(i)) / lay.line_height as f64)
            .floor()
            .max(0.0);
        let k = (row as usize).min(lay.lines.len() - 1);
        let (l, up) = lay.hit(&self.paras[i].text, k, at.x);
        (self.para_start(i) + l, up)
    }

    // ---- Layout and scrolling ----

    fn estimate(&self, p: &Para) -> f64 {
        match &p.layout {
            Some(l) if l.wrap_width == self.width => l.height(),
            Some(l) => (l.shaped.width / self.width).ceil().max(1.0) as f64 * l.line_height as f64,
            None => {
                let w = p.chars as f32 * self.font_size * 0.5;
                (w / self.width).ceil().max(1.0) as f64 * (self.font_size * LINE_SPACING) as f64
            }
        }
    }

    fn rebuild_index(&mut self, heights: Vec<f64>) {
        self.bytes = Fenwick::new(self.paras.iter().map(|p| p.text.len() as i64 + 1).collect());
        self.units = Fenwick::new(self.paras.iter().map(|p| p.len16 as i64 + 1).collect());
        self.heights = Fenwick::new(heights);
        self.words = self.paras.iter().map(|p| p.words).sum();
    }

    fn ensure_layout(&mut self, i: usize) {
        let p = &mut self.paras[i];
        let height = match &mut p.layout {
            Some(l) if l.wrap_width == self.width => return,
            Some(l) => {
                l.rewrap(&p.text, self.width);
                l.height()
            }
            None => {
                let l = Layout::new(&self.shaper, &p.text, self.font_size, self.width);
                let h = l.height();
                p.layout = Some(l);
                h
            }
        };
        self.heights.set(i, height);
    }

    /// The cached layout, or one made on the spot for `&self` callers.
    fn layout(&self, i: usize) -> Cow<'_, Layout> {
        let p = &self.paras[i];
        match &p.layout {
            Some(l) if l.wrap_width == self.width => Cow::Borrowed(l),
            Some(l) => {
                let mut l = l.clone();
                l.rewrap(&p.text, self.width);
                Cow::Owned(l)
            }
            None => Cow::Owned(Layout::new(
                &self.shaper,
                &p.text,
                self.font_size,
                self.width,
            )),
        }
    }

    /// Text y at the viewport top; negative while the top inset shows.
    fn scroll_y(&self) -> f64 {
        self.heights.prefix(self.scroll_para) + self.scroll_off
    }

    /// Space below the last line.
    fn bottom_extra(&self) -> f64 {
        (self.min_height - self.inset_top - self.heights.total()).max(self.inset_bottom)
    }

    fn scroll_up(&mut self, d: f64) {
        self.scroll_off -= d;
        while self.scroll_off < 0.0 && self.scroll_para > 0 {
            self.scroll_para -= 1;
            self.ensure_layout(self.scroll_para);
            self.scroll_off += self.heights.get(self.scroll_para);
        }
        self.scroll_off = self.scroll_off.max(if self.scroll_para == 0 {
            -self.inset_top
        } else {
            0.0
        });
    }

    /// Lay out what is visible, move the anchor to the paragraph it points
    /// into, and scroll back if there is empty space below the last line.
    fn settle_viewport(&mut self) {
        let n = self.paras.len();
        if self.scroll_para >= n {
            self.scroll_para = n - 1;
            self.scroll_off = 0.0;
        }
        if self.scroll_off.is_nan() {
            self.scroll_off = 0.0;
        }
        if self.scroll_off < 0.0 {
            self.scroll_up(0.0);
        }
        loop {
            self.ensure_layout(self.scroll_para);
            let h = self.heights.get(self.scroll_para);
            if self.scroll_off >= h && self.scroll_para + 1 < n {
                self.scroll_off -= h;
                self.scroll_para += 1;
            } else {
                break;
            }
        }
        let vh = self.height as f64;
        let mut y = -self.scroll_off;
        let mut k = self.scroll_para;
        while k < n && y < vh {
            self.ensure_layout(k);
            y += self.heights.get(k);
            k += 1;
        }
        let end = y + self.bottom_extra();
        if k == n && end < vh {
            self.scroll_up(vh - end);
        }
    }

    /// Scroll as little as possible to show the cursor's line.
    fn reveal(&mut self) {
        self.settle_viewport();
        let (i, l) = self.locate(self.head);
        self.ensure_layout(i);
        let (k, lh) = {
            let lay = self.layout(i);
            (lay.line_index(l, self.upstream), lay.line_height as f64)
        };
        let line_top = k as f64 * lh;
        let rel = self.heights.prefix(i) + line_top - self.scroll_y();
        let vh = self.height as f64;
        if rel < 0.0 {
            self.scroll_para = i;
            // On the first line, show the space above it too.
            self.scroll_off = if i == 0 && k == 0 && self.inset_top + lh <= vh {
                -self.inset_top
            } else {
                line_top
            };
        } else if rel + lh > vh {
            // Bottom-align the line, laying out paragraphs above it so the
            // estimates there cannot push it out of view again.
            let off = (line_top + lh - vh).min(line_top);
            self.scroll_para = i;
            self.scroll_off = off.max(0.0);
            if off < 0.0 {
                self.scroll_up(-off);
            }
        }
    }
}

/// An undoable change, for [`ed_model::history::History`]. Apart from
/// `Replace`, these do what the method of the same name does.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// Replace a byte range, then select `select` (anchor, head). Inverses
    /// are always of this kind.
    Replace {
        range: Range<usize>,
        text: String,
        select: (usize, usize),
    },
    Insert(String),
    Backspace,
    DeleteForward,
    ReplaceUtf16 {
        range: Option<Range<usize>>,
        text: String,
    },
    ComposeUtf16 {
        range: Option<Range<usize>>,
        text: String,
        selected: Option<Range<usize>>,
    },
}

/// The edit had nothing to change, such as Backspace at the start. The
/// selection may still have moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoChange;

impl std::fmt::Display for NoChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("nothing to change")
    }
}

impl std::error::Error for NoChange {}

impl<S: Shaper> Document for Editor<S> {
    type Op = Edit;
    type Error = NoChange;

    fn apply(&mut self, op: &Edit) -> Result<Edit, NoChange> {
        let before = (self.anchor, self.head);
        self.last_change = None;
        match op {
            Edit::Replace {
                range,
                text,
                select,
            } => {
                self.replace(range.clone(), text);
                let at = |e: &Self, g: usize| {
                    let (i, l) = e.locate(g);
                    e.para_start(i) + l
                };
                self.anchor = at(self, select.0);
                self.head = at(self, select.1);
                self.reveal();
            }
            Edit::Insert(text) => self.insert(text),
            Edit::Backspace => self.backspace(),
            Edit::DeleteForward => self.delete_forward(),
            Edit::ReplaceUtf16 { range, text } => self.replace_utf16(range.clone(), text),
            Edit::ComposeUtf16 {
                range,
                text,
                selected,
            } => self.compose_utf16(range.clone(), text, selected.clone()),
        }
        let (range, removed) = self.last_change.take().ok_or(NoChange)?;
        let replace = matches!(op, Edit::Replace { .. });
        if !replace && range.is_empty() && removed.is_empty() {
            return Err(NoChange);
        }
        Ok(Edit::Replace {
            range,
            text: removed,
            select: before,
        })
    }
}

fn count_words(text: &str) -> usize {
    text.split_whitespace().count()
}

fn normalise(text: &str) -> Cow<'_, str> {
    if text.contains('\r') {
        Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

/// Byte offset of a UTF-16 offset in `text`, clamped, floored to a char.
fn utf16_to_byte(text: &str, u: usize) -> usize {
    let mut acc = 0;
    for (b, ch) in text.char_indices() {
        acc += ch.len_utf16();
        if acc > u {
            return b;
        }
    }
    text.len()
}

fn is_devanagari(c: char) -> bool {
    matches!(c, '\u{0900}'..='\u{097F}' | '\u{A8E0}'..='\u{A8FF}' | '\u{1CD0}'..='\u{1CFF}')
}
