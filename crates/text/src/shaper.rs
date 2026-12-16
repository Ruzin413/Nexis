//! The real [`Shaper`]: HarfRust for glyphs, ICU4X for segmentation.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Mutex;

use harfrust::{
    Buffer, BufferFlags, ClusterLevel, Direction, Script, ShapeOptions, ShapePlan, ShaperFont,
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
use crate::{Cluster, FontId, Glyph, PathCmd, ShapedText, Shaper};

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
    plans: HashMap<(usize, Option<Script>), ShapePlan>,
}

/// A stretch of text shaped in one call: whole graphemes, one font, one script.
struct Run {
    /// Indices into the grapheme boundaries.
    graphemes: Range<usize>,
    font: usize,
    script: Option<Script>,
}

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

    /// Splits the text, given as grapheme boundaries, into runs.
    fn itemize(&self, text: &str, bounds: &[usize]) -> Vec<Run> {
        let fonts = self.fonts.all();
        let count = bounds.len().saturating_sub(1);
        let grapheme = |i: usize| &text[bounds[i]..bounds[i + 1]];
        let first_cover = |i: usize| fonts.iter().position(|f| self.covers(f, grapheme(i)));
        let covers = |font: usize, i: usize| self.covers(&fonts[font], grapheme(i));

        // Strong script of each grapheme, and the font chosen for each strong
        // grapheme before neutrals are resolved.
        let scripts: Vec<Option<Script>> = (0..count).map(|i| strong_script(grapheme(i))).collect();
        let strong_font: Vec<Option<usize>> = (0..count)
            .map(|i| {
                if scripts[i].is_some() {
                    first_cover(i)
                } else {
                    None
                }
            })
            .collect();
        // For each grapheme, the font and script of the next strong grapheme.
        let mut next_strong: Vec<(Option<usize>, Option<Script>)> = vec![(None, None); count];
        let mut ahead = (None, None);
        for i in (0..count).rev() {
            if scripts[i].is_some() {
                ahead = (strong_font[i], scripts[i]);
            }
            next_strong[i] = ahead;
        }

        let mut runs: Vec<Run> = Vec::new();
        for i in 0..count {
            let prev = runs.last().map(|r| (r.font, r.script));
            let (next_font, next_script) = next_strong[i];
            let font = match (scripts[i], strong_font[i]) {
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
                        .unwrap_or(0)
                }
            };
            let script = scripts[i].or(prev.and_then(|p| p.1)).or(next_script);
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

    /// Shapes one run with HarfRust. `None` if the shaper failed.
    fn shape_run(
        &self,
        scratch: &mut Scratch,
        text: &str,
        range: Range<usize>,
        font: usize,
        script: Option<Script>,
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

        let plan = plans.entry((font, script)).or_insert_with(|| {
            ShapePlan::new(&loaded.font, Direction::LeftToRight, script, None, &[])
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
        let mut used = vec![false; fonts.len()];

        if fonts.is_empty() {
            for w in bounds.windows(2) {
                let glyphs = out.glyphs.len()..out.glyphs.len();
                out.clusters.push(Cluster {
                    text: w[0]..w[1],
                    glyphs,
                    x: 0.0,
                    advance: 0.0,
                });
            }
            return out;
        }

        let mut scratch = self.scratch.lock().unwrap_or_else(|e| e.into_inner());
        for run in self.itemize(text, &bounds) {
            let run_bounds = &bounds[run.graphemes.start..=run.graphemes.end];
            let range = run_bounds[0]..run_bounds[run_bounds.len() - 1];
            let loaded = &fonts[run.font];
            let scale = size / loaded.units_per_em;
            let glyphs = self
                .shape_run(&mut scratch, text, range, run.font, run.script, scale)
                .unwrap_or_default();
            used[run.font] = true;
            append_run(&mut out, FontId(run.font as u32), run_bounds, &glyphs);
        }

        if !used.contains(&true) {
            used[0] = true;
        }
        for (f, _) in fonts.iter().zip(&used).filter(|(_, u)| **u) {
            let scale = size / f.units_per_em;
            out.ascent = out.ascent.max(f.ascent * scale);
            out.descent = out.descent.max(f.descent * scale);
        }
        out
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
