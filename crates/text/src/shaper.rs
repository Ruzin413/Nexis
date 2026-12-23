//! The real [`Shaper`]: HarfRust for glyphs, ICU4X for segmentation.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex};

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
    Cluster, FamilyId, FontId, FontMatch, FontOrigin, Glyph, PathCmd, RunStyle, ShapedRun,
    ShapedText, Shaper, StyledRun, grapheme_runs,
};

/// Makes the places where Unicode lets a line break those of Word, which were
/// tried with 86 pairs of signs. Outside of Chinese, Japanese and Korean it
/// breaks after spaces, hyphens and dashes only: not after "/", "?" or a
/// danda, but before the numbers of "2024-2025" and "-0.8".
fn breaks_of_word(text: &str, breaks: &mut Vec<usize>) {
    let is_dash = |c: char| matches!(c, '-' | '\u{2010}' | '\u{2012}'..='\u{2014}');
    let is_sign = |c: char| {
        c.is_ascii_punctuation()
            || matches!(c, '\u{A0}'..='\u{BF}' | '\u{D7}' | '\u{964}' | '\u{965}')
            || matches!(c, '\u{2018}'..='\u{2027}' | '\u{2030}'..='\u{205E}' | '\u{20A0}'..='\u{2BFF}')
    };
    // Those of writing without spaces, with their signs.
    let is_wide = |c: char| {
        c >= '\u{2E80}'
            || matches!(c, '\u{E00}'..='\u{EFF}' | '\u{1000}'..='\u{109F}' | '\u{1100}'..='\u{11FF}' | '\u{1780}'..='\u{17FF}')
    };
    breaks.retain(|&at| {
        let (before, after) = text.split_at(at);
        let (Some(b), Some(a)) = (before.chars().next_back(), after.chars().next()) else {
            return true;
        };
        if is_wide(b) || is_wide(a) || is_dash(b) {
            return true;
        }
        !is_sign(b) && !is_dash(a) && !is_sign(a)
            || b.is_whitespace()
            || matches!(b, '\u{AD}' | '\u{200B}')
    });
    let mut missing = Vec::new();
    let mut last = ' ';
    for (at, c) in text.char_indices() {
        if last == '-' && c.is_numeric() {
            missing.push(at);
        }
        last = c;
    }
    if !missing.is_empty() {
        breaks.extend(missing);
        breaks.sort_unstable();
        breaks.dedup();
    }
}

/// Shapes with the fonts of a [`FontStore`].
///
/// Each grapheme cluster takes the font of its run if that has all of its
/// characters, else the first other font that does. Spaces, digits and signs
/// after a word in such another font are in that of the run again, as in
/// Office; only what belongs to the word, such as a danda, stays with it. A
/// grapheme no font covers stays in the surrounding font
/// and shows its .notdef glyph.
///
/// Text is shaped left to right; right-to-left scripts are not laid out yet.
///
/// Every [`Cluster`] is exactly one grapheme cluster. Where one glyph covers
/// several graphemes (the "ffi" ligature), the first grapheme's cluster holds
/// the glyphs, the following ones hold an empty glyph range, and the
/// ligature's advance is split evenly between them, so the cursor can stop
/// inside the ligature.
pub struct TextShaper {
    fonts: Arc<FontStore>,
    graphemes: GraphemeClusterSegmenterBorrowed<'static>,
    lines: LineSegmenterBorrowed<'static>,
    words: WordSegmenterBorrowed<'static>,
    ignorable: CodePointSetDataBorrowed<'static>,
    scratch: Mutex<Scratch>,
}

struct Scratch {
    buffer: Buffer,
    plans: HashMap<(FontId, Option<Script>, Rules), ShapePlan>,
}

/// A stretch of text shaped in one call: whole graphemes, one font, one script.
struct Run {
    /// Indices into the grapheme boundaries.
    graphemes: Range<usize>,
    /// Into [`Used`].
    font: usize,
    script: Option<Script>,
}

/// Graphemes `range` of `text` (given as grapheme `bounds`) to shape at
/// `size` with the font `first`, or others for what it does not have.
struct Part<'a> {
    text: &'a str,
    bounds: &'a [usize],
    range: Range<usize>,
    first: FontId,
    bold: bool,
    italic: bool,
    size: f32,
    rules: Rules,
    spacing: f32,
}

/// The fonts a part of a text is set in; the first is that of its run.
type Used = Vec<(FontId, Arc<LoadedFont>)>;

/// Whether letters are kerned, and whether they join.
type Rules = (bool, bool);

/// What [`TextShaper::shape_part`] made with one font.
struct FontPart {
    text: Range<usize>,
    glyphs: Range<usize>,
    font: FontId,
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
        Self::with(Arc::new(fonts))
    }

    /// With the fonts of a store that others use too.
    pub fn with(fonts: Arc<FontStore>) -> Self {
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

    /// With [`FontStore::shared`]: glyphs of all these shapers have the same
    /// font numbers.
    pub fn shared() -> Result<Self, FontError> {
        Ok(Self::with(FontStore::shared()?))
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
    /// into runs of one font and script. Fonts for what `used[0]` does not
    /// have are added to `used`.
    fn itemize(&self, part: &Part<'_>, used: &mut Used) -> Vec<Run> {
        let Part { text, bounds, .. } = *part;
        let range = part.range.clone();
        let grapheme = |i: usize| &text[bounds[i]..bounds[i + 1]];
        let style = (part.bold, part.italic);
        let first_cover = |used: &mut Used, i: usize| {
            let text = grapheme(i);
            if self.covers(&used[0].1, text) {
                return Some(0);
            }
            let first = text.chars().find(|c| !self.ignorable.contains(*c))?;
            let (id, font) = self
                .fonts
                .other(text, first, style, &|font| self.covers(font, text))?;
            let there = used.iter().position(|(known, _)| *known == id);
            Some(there.unwrap_or_else(|| {
                used.push((id, font));
                used.len() - 1
            }))
        };
        let covers = |used: &Used, font: usize, i: usize| self.covers(&used[font].1, grapheme(i));
        let fallback = 0;
        let base = range.start;
        let count = range.len();

        // Strong script of each grapheme, and the font chosen for each strong
        // grapheme before neutrals are resolved.
        let scripts: Vec<Option<Script>> =
            range.clone().map(|i| strong_script(grapheme(i))).collect();
        let strong_font: Vec<Option<usize>> = (0..count)
            .map(|k| {
                if scripts[k].is_some() {
                    first_cover(used, base + k)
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
                    let own = (!clings(grapheme(i))).then_some(0);
                    [own, prev_font, next_font]
                        .into_iter()
                        .flatten()
                        .find(|&f| covers(used, f, i))
                        .or_else(|| first_cover(used, i))
                        .or(prev_font)
                        .or(next_font)
                        .unwrap_or(fallback)
                }
            };
            let before = prev.filter(|p| p.0 == font).and_then(|p| p.1);
            let after = next_script.filter(|_| next_font == Some(font));
            let script = scripts[k].or(before).or(after);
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

    /// Shapes a part and appends it to `out`. Returns the font runs made.
    fn shape_part(
        &self,
        scratch: &mut Scratch,
        out: &mut ShapedText,
        part: Part<'_>,
    ) -> Vec<FontPart> {
        let Part {
            text,
            bounds,
            size,
            rules,
            spacing,
            ..
        } = part;
        let mut made = Vec::new();
        let Some(first) = self.fonts.get(part.first) else {
            return made;
        };
        let mut used = vec![(part.first, first)];
        for run in self.itemize(&part, &mut used) {
            let run_bounds = &bounds[run.graphemes.start..=run.graphemes.end];
            let text_range = run_bounds[0]..run_bounds[run_bounds.len() - 1];
            let (font, loaded) = &used[run.font];
            let scale = size / loaded.units_per_em;
            let glyphs = self
                .shape_run(
                    scratch,
                    text,
                    text_range.clone(),
                    (*font, loaded),
                    (run.script, rules),
                    scale,
                )
                .unwrap_or_default();
            let start = out.glyphs.len();
            append_run(out, *font, run_bounds, &glyphs, spacing);
            made.push(FontPart {
                text: text_range,
                glyphs: start..out.glyphs.len(),
                font: *font,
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
        (font, loaded): (FontId, &LoadedFont),
        (script, rules): (Option<Script>, Rules),
        scale: f32,
    ) -> Option<Vec<RawGlyph>> {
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

/// Whether this, of no script of its own, belongs to the word before it.
fn clings(grapheme: &str) -> bool {
    let first = grapheme.chars().next().unwrap_or(' ');
    let marks = harfrust::unicode::script(first as u32) == Script::INHERITED;
    marks || matches!(first, '\u{964}' | '\u{965}' | '\u{200C}' | '\u{200D}')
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
/// boundaries, at least two; `spacing` is added after each letter.
fn append_run(
    out: &mut ShapedText,
    font: FontId,
    bounds: &[usize],
    glyphs: &[RawGlyph],
    spacing: f32,
) {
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
        if spacing != 0.0 {
            advance = (advance + spacing).max(0.0);
        }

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
        let bounds = self.graphemes(text);
        let mut out = ShapedText::default();
        let first = self.fonts.face(FamilyId::DEFAULT, false, false);
        let Some((first, font)) = first.and_then(|id| Some((id, self.fonts.get(id)?))) else {
            return unshaped(&bounds);
        };
        let mut scratch = self.scratch.lock().unwrap_or_else(|e| e.into_inner());
        let count = bounds.len().saturating_sub(1);
        let part = Part {
            text,
            bounds: &bounds,
            range: 0..count,
            first,
            bold: false,
            italic: false,
            size,
            rules: (true, true),
            spacing: 0.0,
        };
        let made = self.shape_part(&mut scratch, &mut out, part);
        for m in &made {
            out.ascent = out.ascent.max(m.ascent);
            out.descent = out.descent.max(m.descent);
        }
        if made.is_empty() {
            let scale = size / font.units_per_em;
            (out.ascent, out.descent) = (font.ascent * scale, font.descent * scale);
        }
        out
    }

    fn shape_runs(&self, text: &str, runs: &[StyledRun]) -> ShapedText {
        let bounds = self.graphemes(text);
        if self.fonts.is_empty() {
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
            let spacing = Some(style.spacing).filter(|s| s.is_finite());
            let spacing = spacing.unwrap_or(0.0);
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
                    let (bold, italic) = (style.bold, style.italic);
                    let first = self
                        .fonts
                        .face(style.family, bold, italic)
                        .or_else(|| self.fonts.face(FamilyId::DEFAULT, bold, italic))
                        .unwrap_or(FontId(0));
                    let part = Part {
                        text,
                        bounds: &bounds,
                        range: g..end,
                        first,
                        bold,
                        italic,
                        size,
                        rules: (style.kern, style.ligatures && spacing == 0.0),
                        spacing,
                    };
                    for m in self.shape_part(&mut scratch, &mut out, part) {
                        out.ascent = out.ascent.max(m.ascent);
                        out.descent = out.descent.max(m.descent);
                        out.runs.push(ShapedRun {
                            text: m.text,
                            glyphs: m.glyphs,
                            style: r,
                            size,
                            font: m.font,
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

    fn origin(&self, font: FontId) -> Option<FontOrigin> {
        self.fonts.origin(font)
    }

    fn share_above(&self, font: FontId) -> Option<f32> {
        Some(self.fonts.get(font)?.share_above)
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
        breaks_of_word(text, &mut v);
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
