//! The real [`Shaper`]: HarfRust for glyphs, ICU4X for segmentation.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Mutex;

use harfrust::{
    Buffer, BufferFlags, ClusterLevel, Direction, Feature, Script, ShapeOptions, ShapePlan,
    ShaperFont, Tag,
};
use icu_properties::{
    CodePointSetData, CodePointSetDataBorrowed, props::DefaultIgnorableCodePoint,
};
use icu_segmenter::{
    GraphemeClusterSegmenter, GraphemeClusterSegmenterBorrowed, LineSegmenter,
    LineSegmenterBorrowed, WordSegmenter, WordSegmenterBorrowed, options::LineBreakOptions,
    options::WordBreakInvariantOptions,
};

use crate::fonts::{FontError, FontStore, LoadedFont};
use crate::{
    Cluster, FontId, FontMatch, Glyph, PathCmd, RunStyle, ShapedRun, ShapedText, Shaper, StyledRun,
    grapheme_runs,
};

/// Shapes with the fonts of a [`FontStore`].
///
/// Each grapheme cluster takes the first font, in load order, that has all of
/// its characters. Spaces, punctuation and other characters of no particular
/// script stay in the surrounding run's font when it has them, so a space
/// between two Devanagari words does not switch to the Latin font. A grapheme
/// no font covers stays in the surrounding font and shows its .notdef glyph.
///
/// Text is shaped left to right; right-to-left scripts are not laid out yet.
///
/// Every [`Cluster`] is exactly one grapheme cluster. Where one glyph covers
/// several graphemes (the "ffi" ligature), the first grapheme's cluster holds
/// the glyphs, the following ones hold an empty glyph range, and the
/// ligature's advance is split evenly between them, so the cursor can stop
/// inside the ligature.
pub struct TextShaper {
    fonts: FontStore,
    graphemes: GraphemeClusterSegmenterBorrowed<'static>,
    lines: LineSegmenterBorrowed<'static>,
    words: WordSegmenterBorrowed<'static>,
    ignorable: CodePointSetDataBorrowed<'static>,
    scratch: Mutex<Scratch>,
}

struct Scratch {
    buffer: Buffer,
    plans: HashMap<(usize, Option<Script>, Rules), ShapePlan>,
}

/// A stretch of text shaped in one call: whole graphemes, one font, one script.
struct Run {
    /// Indices into the grapheme boundaries.
    graphemes: Range<usize>,
    font: usize,
    script: Option<Script>,
}

/// Graphemes `range` of `text` (given as grapheme `bounds`) to shape at
/// `size` with the fonts of `order`, best first.
struct Part<'a> {
    text: &'a str,
    bounds: &'a [usize],
    range: Range<usize>,
    order: &'a [usize],
    size: f32,
    rules: Rules,
}

/// Whether letters are kerned, and whether they join.
type Rules = (bool, bool);

/// What [`TextShaper::shape_part`] made with one font.
struct FontPart {
    text: Range<usize>,
    glyphs: Range<usize>,
    font: usize,
    ascent: f32,
    descent: f32,
}

/// The features to turn off: none, kerning, joining, both.
const OFF: [&[&[u8; 4]]; 4] = [
    &[],
    &[b"kern"],
    &[b"liga", b"clig"],
    &[b"kern", b"liga", b"clig"],
];

/// One glyph of a run, scaled, y down.
struct RawGlyph {
    id: u32,
    cluster: usize,
    advance: f32,
    dx: f32,
    dy: f32,
}

impl TextShaper {
    pub fn new(fonts: FontStore) -> Self {
        Self {
            fonts,
            graphemes: GraphemeClusterSegmenter::new(),
            lines: LineSegmenter::new_auto(LineBreakOptions::default()),
            words: WordSegmenter::new_auto(WordBreakInvariantOptions::default()),
            ignorable: CodePointSetData::new::<DefaultIgnorableCodePoint>(),
            scratch: Mutex::new(Scratch {
                buffer: Buffer::new(),
                plans: HashMap::new(),
            }),
        }
    }

    /// With [`FontStore::bundled`].
    pub fn bundled() -> Result<Self, FontError> {
        Ok(Self::new(FontStore::bundled()?))
    }

    pub fn fonts(&self) -> &FontStore {
        &self.fonts
    }

    /// Whether `font` has a glyph for every visible character of `grapheme`.
    fn covers(&self, font: &LoadedFont, grapheme: &str) -> bool {
        grapheme
            .chars()
            .all(|c| self.ignorable.contains(c) || font.covers(c))
    }

    /// Splits graphemes `range` of the text, given as grapheme boundaries,
    /// into runs of one font and script. `order` lists the fonts to try,
    /// best first.
    fn itemize(
        &self,
        text: &str,
        bounds: &[usize],
        range: Range<usize>,
        order: &[usize],
    ) -> Vec<Run> {
        let fonts = self.fonts.all();
        let grapheme = |i: usize| &text[bounds[i]..bounds[i + 1]];
        let first_cover = |i: usize| {
            order
                .iter()
                .copied()
                .find(|&f| self.covers(&fonts[f], grapheme(i)))
        };
        let covers = |font: usize, i: usize| self.covers(&fonts[font], grapheme(i));
        let fallback = order.first().copied().unwrap_or(0);
        let base = range.start;
        let count = range.len();

        // Strong script of each grapheme, and the font chosen for each strong
        // grapheme before neutrals are resolved.
        let scripts: Vec<Option<Script>> =
            range.clone().map(|i| strong_script(grapheme(i))).collect();
        let strong_font: Vec<Option<usize>> = (0..count)
            .map(|k| {
                if scripts[k].is_some() {
                    first_cover(base + k)
                } else {
                    None
                }
            })
            .collect();
        // For each grapheme, the font and script of the next strong grapheme.
        let mut next_strong: Vec<(Option<usize>, Option<Script>)> = vec![(None, None); count];
        let mut ahead = (None, None);
        for k in (0..count).rev() {
            if scripts[k].is_some() {
                ahead = (strong_font[k], scripts[k]);
            }
            next_strong[k] = ahead;
        }

        let mut runs: Vec<Run> = Vec::new();
        for k in 0..count {
            let i = base + k;
            let prev = runs.last().map(|r| (r.font, r.script));
            let (next_font, next_script) = next_strong[k];
            let font = match (scripts[k], strong_font[k]) {
                (Some(_), Some(f)) => f,
                _ => {
                    let prev_font = prev.map(|p| p.0);
                    [prev_font, next_font]
                        .into_iter()
                        .flatten()
                        .find(|&f| covers(f, i))
                        .or_else(|| first_cover(i))
                        .or(prev_font)
                        .or(next_font)
                        .unwrap_or(fallback)
                }
            };
            let script = scripts[k].or(prev.and_then(|p| p.1)).or(next_script);
            match runs.last_mut() {
                Some(run) if run.font == font && run.script == script => run.graphemes.end = i + 1,
                _ => runs.push(Run {
                    graphemes: i..i + 1,
                    font,
                    script,
                }),
            }
        }
        runs
    }

    /// Shapes graphemes `range` with fonts tried in `order` at `size` and
    /// appends them to `out`. Returns the font runs made.
    fn shape_part(
        &self,
        scratch: &mut Scratch,
        out: &mut ShapedText,
        part: Part<'_>,
    ) -> Vec<FontPart> {
        let Part {
            text,
            bounds,
            range,
            order,
            size,
            rules,
        } = part;
        let fonts = self.fonts.all();
        let mut made = Vec::new();
        for run in self.itemize(text, bounds, range, order) {
            let run_bounds = &bounds[run.graphemes.start..=run.graphemes.end];
            let text_range = run_bounds[0]..run_bounds[run_bounds.len() - 1];
            let loaded = &fonts[run.font];
            let scale = size / loaded.units_per_em;
            let glyphs = self
                .shape_run(
                    scratch,
                    text,
                    text_range.clone(),
                    run.font,
                    (run.script, rules),
                    scale,
                )
                .unwrap_or_default();
            let start = out.glyphs.len();
            append_run(out, FontId(run.font as u32), run_bounds, &glyphs);
            made.push(FontPart {
                text: text_range,
                glyphs: start..out.glyphs.len(),
                font: run.font,
                ascent: loaded.ascent * scale,
                descent: loaded.descent * scale,
            });
        }
        made
    }

    /// Shapes one run with HarfRust. `None` if the shaper failed.
    fn shape_run(
        &self,
        scratch: &mut Scratch,
        text: &str,
        range: Range<usize>,
        font: usize,
        (script, rules): (Option<Script>, Rules),
        scale: f32,
    ) -> Option<Vec<RawGlyph>> {
        let loaded = &self.fonts.all()[font];
        let Scratch { buffer, plans } = scratch;
        buffer.clear();
        buffer.set_direction(Direction::LeftToRight);
        buffer.set_script(script);
        buffer.set_cluster_level(ClusterLevel::MonotoneGraphemes);
        let mut flags = BufferFlags::empty();
        if range.start == 0 {
            flags |= BufferFlags::BEGINNING_OF_TEXT;
        }
        if range.end == text.len() {
            flags |= BufferFlags::END_OF_TEXT;
        }
        buffer.set_flags(flags);
        buffer.set_pre_context(&text[..range.start]);
        buffer.set_post_context(&text[range.end..]);
        for (at, c) in text[range.clone()].char_indices() {
            buffer.push(c as u32, u32::try_from(range.start + at).ok()?);
        }

        let features = OFF[usize::from(!rules.0) + 2 * usize::from(!rules.1)];
        let plan = plans.entry((font, script, rules)).or_insert_with(|| {
            let features: Vec<Feature> = features
                .iter()
                .map(|t| Feature::new(Tag::new(t), 0, ..))
                .collect();
            ShapePlan::new(
                &loaded.font,
                Direction::LeftToRight,
                script,
                None,
                &features,
            )
        });
        let shaper_font = ShaperFont::new(&loaded.font);
        harfrust::shape(&shaper_font, buffer, ShapeOptions::new().plan(Some(plan))).ok()?;

        let glyphs = buffer
            .glyph_infos()
            .iter()
            .zip(buffer.glyph_positions())
            .map(|(info, pos)| RawGlyph {
                id: info.glyph_id,
                cluster: info.cluster as usize,
                advance: pos.x_advance as f32 * scale,
                dx: pos.x_offset as f32 * scale,
                dy: -(pos.y_offset as f32) * scale,
            })
            .collect();
        Some(glyphs)
    }
}

/// One empty cluster per grapheme, for a store without fonts.
fn unshaped(bounds: &[usize]) -> ShapedText {
    let mut out = ShapedText::default();
    for w in bounds.windows(2) {
        out.clusters.push(Cluster {
            text: w[0]..w[1],
            glyphs: 0..0,
            x: 0.0,
            advance: 0.0,
        });
    }
    out
}

/// The script of the first character that has one, ignoring characters
/// shared between scripts (spaces, punctuation, digits, combining marks).
fn strong_script(grapheme: &str) -> Option<Script> {
    grapheme
        .chars()
        .map(|c| harfrust::unicode::script(c as u32))
        .find(|s| ![Script::COMMON, Script::INHERITED, Script::UNKNOWN].contains(s))
}

/// Appends one run's glyphs and clusters. `bounds` are the run's grapheme
/// boundaries, at least two.
fn append_run(out: &mut ShapedText, font: FontId, bounds: &[usize], glyphs: &[RawGlyph]) {
    let graphemes = bounds.len() - 1;
    // The grapheme each glyph belongs to, never decreasing.
    let mut owner = Vec::with_capacity(glyphs.len());
    for (n, g) in glyphs.iter().enumerate() {
        let containing = bounds
            .partition_point(|&b| b <= g.cluster)
            .saturating_sub(1);
        let floor = owner.last().copied().unwrap_or(0);
        owner.push(if n == 0 {
            0
        } else {
            containing.clamp(floor, graphemes - 1)
        });
    }

    // A unit is the glyphs of one or more whole graphemes.
    let mut units: Vec<(usize, Range<usize>)> = Vec::new();
    for (n, &o) in owner.iter().enumerate() {
        match units.last_mut() {
            Some((first, glyphs)) if *first == o => glyphs.end = n + 1,
            _ => units.push((o, n..n + 1)),
        }
    }
    if units.is_empty() {
        units.push((0, 0..0));
    }

    let mut pen = out.width;
    for (u, (first, range)) in units.iter().enumerate() {
        let last = units.get(u + 1).map_or(graphemes, |next| next.0);
        let glyph_start = out.glyphs.len();
        let mut advance = 0.0;
        for g in &glyphs[range.clone()] {
            out.glyphs.push(Glyph {
                font,
                id: g.id,
                x: pen + advance + g.dx,
                y: g.dy,
            });
            advance += g.advance;
        }
        let glyph_end = out.glyphs.len();

        let parts = (last - first) as f32;
        for (k, i) in (*first..last).enumerate() {
            let glyphs = if k == 0 {
                glyph_start..glyph_end
            } else {
                glyph_end..glyph_end
            };
            out.clusters.push(Cluster {
                text: bounds[i]..bounds[i + 1],
                glyphs,
                x: pen + advance * k as f32 / parts,
                advance: advance / parts,
            });
        }
        pen += advance;
    }
    out.width = pen;
}

impl Shaper for TextShaper {
    fn shape(&self, text: &str, size: f32) -> ShapedText {
        let fonts = self.fonts.all();
        let bounds = self.graphemes(text);
        let mut out = ShapedText::default();

        if fonts.is_empty() {
            return unshaped(&bounds);
        }

        let order: Vec<usize> = (0..fonts.len()).collect();
        let mut scratch = self.scratch.lock().unwrap_or_else(|e| e.into_inner());
        let count = bounds.len().saturating_sub(1);
        let part = Part {
            text,
            bounds: &bounds,
            range: 0..count,
            order: &order,
            size,
            rules: (true, true),
        };
        let made = self.shape_part(&mut scratch, &mut out, part);
        let mut used: Vec<usize> = made.iter().map(|m| m.font).collect();
        if used.is_empty() {
            used.push(0);
        }
        for f in used {
            let scale = size / fonts[f].units_per_em;
            out.ascent = out.ascent.max(fonts[f].ascent * scale);
            out.descent = out.descent.max(fonts[f].descent * scale);
        }
        out
    }

    fn shape_runs(&self, text: &str, runs: &[StyledRun]) -> ShapedText {
        let fonts = self.fonts.all();
        let bounds = self.graphemes(text);
        if fonts.is_empty() {
            return unshaped(&bounds);
        }
        let default = [StyledRun {
            len: text.len(),
            style: RunStyle::new(16.0),
        }];
        let runs = if runs.is_empty() { &default[..] } else { runs };
        let owner = grapheme_runs(&bounds, runs);
        let mut out = ShapedText::default();
        let mut scratch = self.scratch.lock().unwrap_or_else(|e| e.into_inner());
        let mut g = 0;
        while g < owner.len() {
            let r = owner[g];
            let mut end = g + 1;
            while end < owner.len() && owner[end] == r {
                end += 1;
            }
            let style = runs[r].style;
            let size = if style.size.is_finite() && style.size > 0.0 {
                style.size
            } else {
                16.0
            };
            match style.object {
                Some(object) => {
                    let glyphs = out.glyphs.len();
                    for w in bounds[g..=end].windows(2) {
                        out.clusters.push(Cluster {
                            text: w[0]..w[1],
                            glyphs: glyphs..glyphs,
                            x: out.width,
                            advance: object.width,
                        });
                        out.width += object.width;
                    }
                    out.ascent = out.ascent.max(object.ascent);
                    out.descent = out.descent.max(object.descent);
                    out.runs.push(ShapedRun {
                        text: bounds[g]..bounds[end],
                        glyphs: glyphs..glyphs,
                        style: r,
                        size,
                        font: FontId(0),
                        ascent: object.ascent,
                        descent: object.descent,
                    });
                }
                None => {
                    let order = self
                        .fonts
                        .preference(style.family, style.bold, style.italic);
                    let part = Part {
                        text,
                        bounds: &bounds,
                        range: g..end,
                        order: &order,
                        size,
                        rules: (style.kern, style.ligatures),
                    };
                    for m in self.shape_part(&mut scratch, &mut out, part) {
                        out.ascent = out.ascent.max(m.ascent);
                        out.descent = out.descent.max(m.descent);
                        out.runs.push(ShapedRun {
                            text: m.text,
                            glyphs: m.glyphs,
                            style: r,
                            size,
                            font: FontId(m.font as u32),
                            ascent: m.ascent,
                            descent: m.descent,
                        });
                    }
                }
            }
            g = end;
        }
        out
    }

    fn match_font(&self, name: &str) -> FontMatch {
        self.fonts.match_font(name)
    }

    fn graphemes(&self, text: &str) -> Vec<usize> {
        let mut v: Vec<usize> = self.graphemes.segment_str(text).collect();
        if v.first() != Some(&0) {
            v.insert(0, 0);
        }
        if v.last() != Some(&text.len()) {
            v.push(text.len());
        }
        v.dedup();
        v
    }

    fn line_breaks(&self, text: &str) -> Vec<usize> {
        let mut v: Vec<usize> = self.lines.segment_str(text).filter(|&b| b > 0).collect();
        if v.last() != Some(&text.len()) {
            v.push(text.len());
        }
        v
    }

    /// The word, space run or punctuation segment holding the character that
    /// starts at `at`; at the end of the text, the last segment.
    fn word_at(&self, text: &str, at: usize) -> Range<usize> {
        let mut at = at.min(text.len());
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        let mut start = 0;
        for b in self.words.segment_str(text) {
            if b > at {
                return start..b;
            }
            if b < text.len() {
                start = b;
            }
        }
        start..text.len()
    }

    fn outline(&self, font: FontId, glyph: u32, size: f32) -> Vec<PathCmd> {
        self.fonts.outline(font, glyph, size)
    }
}
