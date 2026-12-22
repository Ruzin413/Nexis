//! One paragraph: shaped once, wrapped to a width, then placed on pages.
//! Offsets are byte offsets into the paragraph; x is from the left edge of
//! the column the paragraph sits in, y from the paragraph's top.

use std::sync::Arc;

use ed_model::doc::{
    Align, LabelEnd, LineSpacing, OBJECT, ParaFormat, TabAlign, TabLeader, TabStop, Twips,
};
use ed_text::{Glyph, RunStyle, ShapedText, Shaper, StyledRun};

use super::notes::{NOTE_GAP, NoteLines, fit_with_notes};
use super::runs::{ObjectKind, Paint, twips};

const EPS: f32 = 1e-3;
/// Word's default tab stops: every half inch.
const TAB_STOP: f32 = 48.0;

/// Where pages are, for placing lines. Absolute y, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pages {
    /// Grey space above every page.
    pub gap: f64,
    pub height: f64,
    pub top: f64,
    pub bottom: f64,
    /// Index of the first page, and its absolute top.
    pub first: usize,
    pub start: f64,
    /// Top and bottom margins of the first page and of even-numbered pages,
    /// where they differ.
    pub first_margins: Option<(f64, f64)>,
    pub even_margins: Option<(f64, f64)>,
    /// Room at the top of the text for a table's repeated rows, which is
    /// part of the top margins here.
    pub lowered: f64,
    /// A page's number less its index.
    pub numbers: i64,
    /// The footnotes of the last page that has some.
    pub foot: Foot,
    /// Set for the text of a footnote that goes on over pages.
    pub note: Option<NoteSpan>,
}

/// The room footnotes take at the bottom of a page's text, and what of them
/// goes on on the pages after it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Foot {
    pub page: usize,
    /// With the gap above them.
    pub held: f64,
    /// Height of what is still to come on the next pages. A little more than
    /// that when it takes several: pages end between two lines.
    pub over: f64,
    /// Their tallest line.
    pub line: f64,
    /// How many of them do not end on this page.
    pub open: usize,
}

/// The pages a footnote is on: it fills the room for notes at their bottom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteSpan {
    pub first: usize,
    pub last: usize,
    /// [`Foot::held`] of the last page.
    pub held: f64,
}

impl Pages {
    /// One endless page, for text that does not break across pages.
    pub const ENDLESS: Pages = Pages {
        gap: 0.0,
        height: f64::INFINITY,
        top: 0.0,
        bottom: 0.0,
        first: 0,
        start: 0.0,
        first_margins: None,
        even_margins: None,
        lowered: 0.0,
        numbers: 1,
        foot: Foot {
            page: 0,
            held: 0.0,
            over: 0.0,
            line: 0.0,
            open: 0,
        },
        note: None,
    };

    pub fn stride(&self) -> f64 {
        self.height + self.gap
    }

    pub fn number(&self, p: usize) -> usize {
        (p as i64 + self.numbers).max(0) as usize
    }

    fn margins(&self, p: usize) -> (f64, f64) {
        self.first_margins
            .filter(|_| p == self.first)
            .or(self
                .even_margins
                .filter(|_| self.number(p).is_multiple_of(2)))
            .unwrap_or((self.top, self.bottom))
    }

    /// The page `y` is on, or the one above it between pages.
    pub fn page_of(&self, y: f64) -> usize {
        if !self.height.is_finite() {
            return 0;
        }
        let p = ((y - self.start) / self.stride()).floor();
        if p.is_finite() && p > 0.0 {
            self.first + p.min(1e9) as usize
        } else {
            self.first
        }
    }

    pub fn page_top(&self, p: usize) -> f64 {
        if !self.height.is_finite() {
            return 0.0;
        }
        self.start + p.saturating_sub(self.first) as f64 * self.stride()
    }

    pub fn text_top(&self, p: usize) -> f64 {
        match self.note {
            None => self.page_top(p) + self.margins(p).0,
            // Where it starts is known.
            Some(n) if p <= n.first => self.page_top(p),
            Some(n) => {
                let held = match p == n.last {
                    true => n.held - NOTE_GAP,
                    false => self.most_foot(p),
                };
                self.page_bottom(p) - held
            }
        }
    }

    /// The bottom margin.
    pub(crate) fn page_bottom(&self, p: usize) -> f64 {
        self.page_top(p) + self.height - self.margins(p).1
    }

    pub fn text_bottom(&self, p: usize) -> f64 {
        // Sums of line heights are not exact.
        let slack = if self.note.is_some() { 0.5 } else { 0.0 };
        self.page_bottom(p) - self.foot_on(p).held + slack
    }

    /// The most of a page that notes from the pages before it take: all of
    /// it, as in Word. The text goes on after them.
    fn most_foot(&self, p: usize) -> f64 {
        let (top, bottom) = self.margins(p);
        (self.height - (top - self.lowered) - bottom - NOTE_GAP).max(NOTE_GAP)
    }

    /// The footnotes of page `p` as far as they are known.
    pub(crate) fn foot_on(&self, p: usize) -> Foot {
        let mut f = self.foot;
        while f.page < p && f.over > 0.0 && self.height.is_finite() {
            f.page += 1;
            let most = self.most_foot(f.page);
            if f.over <= most {
                f.held = f.over + NOTE_GAP;
                f.over = 0.0;
            } else {
                f.held = most + NOTE_GAP;
                f.over -= most - f.line.min(most * 0.5);
            }
        }
        if f.page == p {
            return f;
        }
        Foot {
            page: p,
            ..Foot::default()
        }
    }

    /// Where a box `h` tall starting at `y` goes: `y`, unless it would
    /// cross the bottom of the text, then the top of the next page. A box
    /// already at the top of a page stays, however tall, unless notes from
    /// the pages before take its place.
    pub fn fit(&self, y: f64, h: f64) -> f64 {
        if !self.height.is_finite() {
            return y;
        }
        let mut pages = *self;
        let mut p = self.page_of(y);
        let mut at = y;
        loop {
            let top = pages.text_top(p);
            at = at.max(top);
            let carried = pages.foot.page < p && pages.foot_on(p).held > 0.0;
            let free = at <= top + 1e-6 && !carried;
            if free || at + h <= pages.text_bottom(p) + 1e-6 {
                return at;
            }
            if pages.foot.page < p {
                pages.foot = pages.foot_on(p);
            }
            p += 1;
            at = pages.text_top(p);
        }
    }
}

#[derive(Clone, Debug)]
pub struct GlyphRun {
    /// Index into the paragraph's paints.
    pub paint: usize,
    pub size: f32,
    /// x from the column's left edge, y from the baseline.
    pub glyphs: Vec<Glyph>,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub start: usize,
    pub end: usize,
    /// Shaped x of `start`.
    pub x0: f32,
    /// x of the line's start from the column's left edge.
    pub left: f32,
    /// Extra width given to each space in `spaces` when justified.
    pub extra: f32,
    pub spaces: Vec<usize>,
    pub height: f32,
    /// From the line's top.
    pub baseline: f32,
    /// From the paragraph's top; set by [`ParaLayout::flow`].
    pub top: f32,
    /// The line ends with a page break.
    pub page_break: bool,
    pub glyphs: Vec<GlyphRun>,
}

/// A list label or other text shown before the first line.
#[derive(Clone, Debug)]
pub struct Label {
    pub shaped: ShapedText,
    pub style: RunStyle,
    pub paint: Paint,
    /// Width of a space.
    space: f32,
}

fn shape(shaper: &impl Shaper, text: &str, style: RunStyle) -> ShapedText {
    let len = text.len();
    shaper.shape_runs(text, &[StyledRun { len, style }])
}

/// Paragraph formatting in pixels, as layout uses it.
#[derive(Clone, Debug, PartialEq)]
pub struct Geometry {
    pub left: f32,
    pub right: f32,
    pub first: f32,
    pub align: Align,
    pub before: f32,
    pub after: f32,
    pub spacing: LineSpacing,
    /// From left to right; after the last there is one every half inch.
    pub tabs: Arc<[TabStop]>,
    /// How the list label stands before the text.
    pub label: LabelPlace,
}

/// Where a list label stands and what follows it.
#[derive(Clone, Debug, PartialEq)]
pub struct LabelPlace {
    /// Left, centre or right of where the first line starts.
    pub align: Align,
    pub end: LabelEnd,
}

impl Default for LabelPlace {
    fn default() -> Self {
        LabelPlace {
            align: Align::Left,
            end: LabelEnd::Tab,
        }
    }
}

impl Default for Geometry {
    fn default() -> Self {
        Geometry::of(&ParaFormat::default())
    }
}

impl Geometry {
    pub fn of(f: &ParaFormat) -> Self {
        Geometry {
            left: twips(f.indent_left.unwrap_or(0)),
            right: twips(f.indent_right.unwrap_or(0)),
            first: twips(f.indent_first.unwrap_or(0)),
            align: f.align.clone().unwrap_or(Align::Left),
            before: twips(f.space_before.unwrap_or(0).max(0)),
            after: twips(f.space_after.unwrap_or(0).max(0)),
            spacing: f.line_spacing.unwrap_or(LineSpacing::Auto(240)),
            tabs: f.tabs.clone().unwrap_or_default(),
            label: LabelPlace::default(),
        }
    }

    /// The next stop after `x`, from the column's left edge.
    fn next_tab(&self, x: f32) -> TabStop {
        let after = |at: Twips| twips(at) > x + 0.5;
        let own = self
            .tabs
            .iter()
            .find(|t| after(t.pos) && !matches!(t.align, TabAlign::Bar | TabAlign::Clear));
        // Under a first line that starts further left.
        let hang = (self.left * 15.0).round() as Twips;
        let next = ((x + 1.0) / TAB_STOP).floor() * TAB_STOP + TAB_STOP;
        let plain = |pos| TabStop {
            pos,
            ..TabStop::default()
        };
        match own {
            Some(t) if after(hang) && hang < t.pos => plain(hang),
            Some(t) => *t,
            None if after(hang) && twips(hang) < next => plain(hang),
            None => plain((next * 15.0).round() as Twips),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ParaLayout {
    pub shaped: ShapedText,
    pub paints: Vec<Paint>,
    /// Cursor positions: cluster boundaries that are also grapheme
    /// boundaries, always including 0 and the length.
    pub stops: Vec<usize>,
    breaks: Vec<usize>,
    /// Offsets right after a line break or page break.
    forced: Vec<usize>,
    /// Tabs filled with dots and the like.
    pub(crate) leaders: Vec<(usize, TabLeader)>,
    /// Extents of the paragraph mark, for empty lines.
    mark: (f32, f32),
    pub label: Option<Label>,
    pub geometry: Geometry,
    pub lines: Vec<Line>,
    pub wrap_width: f32,
    /// Where it was last placed, absolute, and on which pages.
    pub flowed_at: Option<(f64, Pages)>,
    pub height: f32,
    /// Offsets that refer to footnotes, and the lines of those.
    pub(crate) feet: Vec<(usize, NoteLines)>,
    /// [`Pages::foot`] after the paragraph.
    pub(crate) foot: Foot,
}

fn is_control(text: &str) -> bool {
    text.chars().all(|c| c.is_control())
}

impl ParaLayout {
    #[allow(clippy::too_many_arguments)]
    pub fn new<S: Shaper>(
        shaper: &S,
        text: &str,
        runs: &[StyledRun],
        paints: Vec<Paint>,
        mark: (RunStyle, Paint),
        label: Option<String>,
        geometry: Geometry,
        width: f32,
    ) -> Self {
        let shaped = shaper.shape_runs(text, runs);
        // Markers have no height to go by.
        let tall = |r: &&ed_text::ShapedRun| r.ascent + r.descent > 0.0;
        let last = shaped.runs.last().filter(tall);
        let last = last.map(|r| (r.ascent, r.descent));
        let mark_shaped = if last.is_none() {
            shaper.shape_runs(
                " ",
                &[StyledRun {
                    len: 1,
                    style: mark.0,
                }],
            )
        } else {
            ShapedText::default()
        };
        let mark_extents = last.unwrap_or((mark_shaped.ascent, mark_shaped.descent));
        let label = label.filter(|l| !l.is_empty()).map(|l| Label {
            shaped: shape(shaper, &l, mark.0),
            style: mark.0,
            paint: mark.1.clone(),
            space: match geometry.label.end {
                LabelEnd::Space => shape(shaper, " ", mark.0).width,
                _ => 0.0,
            },
        });
        // Offsets right after a marker.
        let markers: Vec<usize> = runs
            .iter()
            .zip(&paints)
            .scan(0, |at, (r, p)| {
                *at += r.len;
                Some((*at, p))
            })
            .filter(|(_, p)| matches!(p.object, Some(ObjectKind::Marker)))
            .map(|(at, _)| at)
            .collect();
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
        // Of the places around markers, which all look the same, one is
        // enough: before them, or at the end of the text.
        let hidden = |o: usize| match markers.last() {
            Some(&m) if m == len && o < len => {
                let after = o + OBJECT.len_utf8();
                markers.binary_search(&o).is_ok()
                    || (after..=len)
                        .step_by(OBJECT.len_utf8())
                        .all(|m| markers.binary_search(&m).is_ok())
            }
            Some(_) => o < len && markers.binary_search(&o).is_ok(),
            None => false,
        };
        let stops = clusters
            .into_iter()
            .filter(|o| graphemes.binary_search(o).is_ok())
            .filter(|o| *o == 0 || !hidden(*o))
            .collect();
        let mut breaks = if markers.is_empty() {
            shaper.line_breaks(text)
        } else {
            // A marker inside a word is no place to break the line.
            let mut joined = text.to_string();
            for m in &markers {
                joined.replace_range(m - OBJECT.len_utf8()..*m, "\u{200D}");
            }
            shaper.line_breaks(&joined)
        };
        let forced: Vec<usize> = text
            .char_indices()
            .filter(|(_, c)| *c == '\n' || *c == '\u{C}')
            .map(|(i, c)| i + c.len_utf8())
            .collect();
        breaks.extend(forced.iter().copied());
        let breaks = sorted(breaks.into_iter().filter(|o| *o > 0 && valid(o)).collect());
        let mut layout = ParaLayout {
            shaped,
            paints,
            stops,
            breaks,
            forced,
            leaders: Vec::new(),
            mark: mark_extents,
            label,
            geometry,
            lines: Vec::new(),
            wrap_width: f32::NAN,
            flowed_at: None,
            height: 0.0,
            feet: Vec::new(),
            foot: Foot::default(),
        };
        layout.wrap(text, width);
        layout
    }

    /// Where the first line's text starts, after the list label.
    fn first_left(&self) -> f32 {
        let g = &self.geometry;
        let Some(label) = &self.label else {
            return (g.left + g.first).max(0.0);
        };
        let end = self.label_x() + label.shaped.width;
        match g.label.end {
            // The hanging indent is a tab stop too.
            LabelEnd::Tab if g.left > end + 2.0 => g.left,
            LabelEnd::Tab => twips(g.next_tab(end + 1.5).pos),
            LabelEnd::Space => end + label.space,
            LabelEnd::Nothing => end,
        }
    }

    pub fn label_x(&self) -> f32 {
        let g = &self.geometry;
        let width = self.label.as_ref().map_or(0.0, |l| l.shaped.width);
        let before = match g.label.align {
            Align::Right => width,
            Align::Center => width / 2.0,
            _ => 0.0,
        };
        (g.left + g.first - before).max(0.0)
    }

    /// Greedy wrapping at line-break opportunities that are also cursor
    /// stops. Trailing white space hangs past the edge. A word wider than
    /// the line breaks at the last cluster that fits, taking at least one.
    pub fn wrap(&mut self, text: &str, width: f32) {
        self.wrap_width = width;
        self.flowed_at = None;
        self.leaders.clear();
        let tabs = text.contains('\t');
        let g = self.geometry.clone();
        let len = text.len();
        let mut ranges: Vec<(usize, usize)> = Vec::new();
        let mut s = 0;
        let mut bi = 0;
        let first_left = self.first_left();
        while s < len {
            let left = if ranges.is_empty() {
                first_left
            } else {
                g.left
            };
            let avail = (width - left - g.right).max(1.0);
            if tabs {
                self.set_tabs(text, s, left, left + avail);
            }
            while bi < self.breaks.len() && self.breaks[bi] <= s {
                bi += 1;
            }
            let forced = self.forced.iter().copied().find(|&f| f > s);
            let x0 = self.x(text, s);
            let mut end = None;
            for &b in &self.breaks[bi..] {
                if forced.is_some_and(|f| b > f) {
                    break;
                }
                if self.stops.binary_search(&b).is_err() {
                    continue;
                }
                let visible = s + text[s..b].trim_end().len();
                if self.x(text, visible) - x0 <= avail + EPS || forced == Some(b) && end.is_none() {
                    end = Some(b);
                    if forced == Some(b) {
                        break;
                    }
                } else {
                    break;
                }
            }
            let e = end.unwrap_or_else(|| {
                let k = self.stops.partition_point(|&t| t <= s);
                let mut e = self.stops.get(k).copied().unwrap_or(len);
                for &t in self.stops.get(k + 1..).unwrap_or(&[]) {
                    if forced.is_some_and(|f| t > f) {
                        break;
                    }
                    if self.x(text, t) - x0 <= avail + EPS {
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
        // A line break at the very end leaves an empty last line.
        if ranges.is_empty() || self.forced.last() == Some(&len) {
            ranges.push((len, len));
        }
        let count = ranges.len();
        self.lines = ranges
            .into_iter()
            .enumerate()
            .map(|(k, (start, end))| self.make_line(text, k, count, start, end, first_left))
            .collect();
    }

    /// Makes the tabs of the line from `s` on, `left` from the column's edge,
    /// as wide as the way to the next stop, and moves what follows. The line
    /// ends before `right`.
    fn set_tabs(&mut self, text: &str, s: usize, left: f32, right: f32) {
        let clusters = &mut self.shaped.clusters;
        let from = clusters.partition_point(|c| c.text.start < s);
        let Some(x0) = clusters.get(from).map(|c| c.x) else {
            return;
        };
        let char_of = |c: &ed_text::Cluster| text.get(c.text.clone());
        let ends = |c: &ed_text::Cluster| matches!(char_of(c), Some("\t" | "\n" | "\u{C}"));
        let mut shift = 0.0_f32;
        let mut glyph = 0;
        for i in from..clusters.len() {
            clusters[i].x += shift;
            let c = &clusters[i];
            let x = left + c.x - x0;
            let over = x > right;
            if over && shift == 0.0 {
                return;
            }
            glyph = c.glyphs.start.max(glyph);
            let end = c.glyphs.end.min(self.shaped.glyphs.len());
            for g in self.shaped.glyphs.get_mut(glyph..end).unwrap_or_default() {
                g.x += shift;
            }
            glyph = glyph.max(end);
            if over || char_of(c) != Some("\t") {
                continue;
            }
            let stop = self.geometry.next_tab(x);
            let rest = &clusters[i + 1..];
            let upto = |n: usize| -> f32 { rest[..n].iter().map(|c| c.advance).sum() };
            let all = || rest.iter().position(ends).unwrap_or(rest.len());
            // What has to be left of the stop.
            let before = match stop.align {
                TabAlign::Right => upto(all()),
                TabAlign::Center => upto(all()) / 2.0,
                TabAlign::Decimal => {
                    let n = all();
                    let point = rest[..n].iter().position(|c| char_of(c) == Some("."));
                    upto(point.unwrap_or(n))
                }
                _ => 0.0,
            };
            let at = match stop.align {
                TabAlign::Left => twips(stop.pos),
                // Made for a wider page.
                _ => twips(stop.pos).min(right),
            };
            let want = (at - before - x).max(2.0);
            if stop.leader != TabLeader::None {
                self.leaders.push((c.text.start, stop.leader));
            }
            shift += want - c.advance;
            clusters[i].advance = want;
        }
        self.shaped.width += shift;
    }

    fn make_line(
        &self,
        text: &str,
        k: usize,
        count: usize,
        start: usize,
        end: usize,
        first_left: f32,
    ) -> Line {
        let g = &self.geometry;
        let left = if k == 0 { first_left } else { g.left };
        let avail = (self.wrap_width - left - g.right).max(0.0);
        let x0 = self.x(text, start);
        let visible_end = start + text[start..end].trim_end().len();
        let used = self.x(text, visible_end) - x0;
        let free = (avail - used).max(0.0);
        let ends_forced = self.forced.contains(&end) && end > start;
        let last = k + 1 == count;
        let mut extra = 0.0;
        let mut spaces = Vec::new();
        let shift = match g.align {
            Align::Center => free / 2.0,
            Align::Right => free,
            Align::Justify | Align::Distribute => {
                let stretch = matches!(g.align, Align::Distribute) || (!last && !ends_forced);
                if stretch {
                    // What is before a tab stays at its place.
                    let tab = text[start..visible_end].rfind('\t').map_or(0, |i| i + 1);
                    let from = start + tab;
                    spaces = text[from..visible_end]
                        .char_indices()
                        .filter(|(_, c)| *c == ' ')
                        .map(|(i, _)| from + i)
                        .collect();
                    if !spaces.is_empty() {
                        extra = free / spaces.len() as f32;
                    }
                }
                0.0
            }
            _ => 0.0,
        };
        let left = left + shift;
        // Extents of the runs on the line.
        let (mut ascent, mut descent) = (0.0f32, 0.0f32);
        for r in &self.shaped.runs {
            if r.text.start < end.max(start + 1) && r.text.end > start {
                let raise = self.paints.get(r.style).map_or(0.0, |p| p.raise);
                ascent = ascent.max(r.ascent + raise);
                descent = descent.max(r.descent - raise);
            }
        }
        if ascent + descent <= 0.0 {
            (ascent, descent) = self.mark;
        }
        let natural = ascent + descent;
        let height = match g.spacing {
            LineSpacing::Auto(n) => natural * (n.clamp(24, 2400) as f32 / 240.0),
            LineSpacing::AtLeast(t) => natural.max(twips(t)),
            LineSpacing::Exact(t) => twips(t).max(1.0),
        };
        let baseline = (height - descent).max(ascent.min(height));
        let line = Line {
            start,
            end,
            x0,
            left,
            extra,
            spaces,
            height,
            baseline,
            top: 0.0,
            page_break: text[start..end].ends_with('\u{C}'),
            glyphs: Vec::new(),
        };
        let glyphs = self.line_glyphs(text, &line);
        Line { glyphs, ..line }
    }

    /// The line's glyphs, grouped by run, with x from the column's edge.
    fn line_glyphs(&self, text: &str, line: &Line) -> Vec<GlyphRun> {
        let cs = &self.shaped.clusters;
        let first = cs.partition_point(|c| c.text.start < line.start);
        let mut out: Vec<GlyphRun> = Vec::new();
        let mut next = 0;
        for c in &cs[first..] {
            if c.text.start >= line.end {
                break;
            }
            let g0 = c.glyphs.start.max(next);
            let g1 = c.glyphs.end.min(self.shaped.glyphs.len());
            next = next.max(g1);
            if g0 >= g1 || text.get(c.text.clone()).is_none_or(is_control) {
                continue;
            }
            let run = self
                .shaped
                .runs
                .partition_point(|r| r.glyphs.end <= g0)
                .min(self.shaped.runs.len().saturating_sub(1));
            let Some(r) = self.shaped.runs.get(run) else {
                continue;
            };
            let dx = line.left - line.x0 + line.extra * self.spaces_before(line, c.text.start);
            let raise = self.paints.get(r.style).map_or(0.0, |p| p.raise);
            let glyphs = self.shaped.glyphs[g0..g1].iter().map(|g| Glyph {
                x: g.x + dx,
                y: g.y - raise,
                ..*g
            });
            match out.last_mut() {
                Some(last) if last.paint == r.style && last.size == r.size => {
                    last.glyphs.extend(glyphs)
                }
                _ => out.push(GlyphRun {
                    paint: r.style,
                    size: r.size,
                    glyphs: glyphs.collect(),
                }),
            }
        }
        out
    }

    fn spaces_before(&self, line: &Line, off: usize) -> f32 {
        line.spaces.partition_point(|&s| s < off) as f32
    }

    /// Places the lines with the paragraph's top at absolute `y`, moving a
    /// line that does not fit to the next page. Returns the height.
    pub fn flow(&mut self, y: f64, pages: &Pages) -> f32 {
        let mut cur = y + self.geometry.before as f64;
        self.flowed_at = Some((y, *pages));
        let mut pages = *pages;
        for k in 0..self.lines.len() {
            let line = &self.lines[k];
            let h = line.height as f64;
            cur = match self.feet.is_empty() {
                true => pages.fit(cur, h),
                false => {
                    let here = |f: &&(usize, NoteLines)| line.start <= f.0 && f.0 < line.end;
                    let notes = self.feet.iter().filter(here).map(|f| f.1.clone());
                    fit_with_notes(&mut pages, cur, h, &notes.collect::<Vec<_>>())
                }
            };
            self.lines[k].top = (cur - y) as f32;
            cur += h;
            if self.lines[k].page_break && k + 1 < self.lines.len() {
                cur = pages.text_top(pages.page_of(cur - 1e-6) + 1);
            }
        }
        cur += self.geometry.after as f64;
        self.foot = pages.foot;
        self.height = ((cur - y) as f32).max(1.0);
        self.height
    }

    /// Font size of the paragraph's end.
    pub(crate) fn mark_size(&self) -> f32 {
        let last = self.shaped.runs.last().filter(|r| r.size > 0.0);
        last.map_or((self.mark.0 + self.mark.1) * 0.8, |r| r.size)
    }

    /// Height without pages, as an estimate.
    pub fn plain_height(&self) -> f32 {
        let lines: f32 = self.lines.iter().map(|l| l.height).sum();
        (lines + self.geometry.before + self.geometry.after).max(1.0)
    }

    /// Shaped x of a position. Inside a cluster (only while composing or
    /// after an edit) it is interpolated by characters.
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

    /// x of a position on line `k`, from the column's left edge.
    pub fn line_x(&self, text: &str, k: usize, off: usize) -> f32 {
        let line = &self.lines[k];
        line.left + self.x(text, off) - line.x0 + line.extra * self.spaces_before(line, off)
    }

    /// The line showing `off`. A position at a soft wrap is the start of
    /// the next line, unless `upstream`.
    pub fn line_index(&self, off: usize, upstream: bool) -> usize {
        let k = self
            .lines
            .partition_point(|l| l.start <= off)
            .saturating_sub(1);
        let k = if upstream && k > 0 && self.lines[k].start == off {
            k - 1
        } else {
            k
        };
        // An offset after a trailing line break is on the empty last line.
        k.min(self.lines.len() - 1)
    }

    /// The line at `y` from the paragraph's top, the nearest one when `y`
    /// is in the spacing above or below.
    pub fn line_at_y(&self, y: f32) -> usize {
        self.lines
            .partition_point(|l| l.top <= y)
            .saturating_sub(1)
            .min(self.lines.len() - 1)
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
            // A forced break's character is not a place to stop before the
            // line's end; the end is the start of the next line.
            if s == line.end
                && !last
                && (self.forced.contains(&s)
                    || s > line.start
                        && line.end == self.lines[k + 1].start
                        && self.forced.contains(&s))
            {
                continue;
            }
            let d = (self.line_x(text, k, s) - x).abs();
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

    /// The end of line `k` where the cursor can stand: before a forced
    /// break's character.
    pub fn line_end_stop(&self, text: &str, k: usize) -> usize {
        let line = &self.lines[k];
        if self.forced.contains(&line.end) && line.end > line.start {
            let c = text[..line.end]
                .chars()
                .next_back()
                .map_or(0, char::len_utf8);
            line.end - c
        } else {
            line.end
        }
    }
}

fn sorted(mut v: Vec<usize>) -> Vec<usize> {
    v.sort_unstable();
    v.dedup();
    v
}
