//! Fonts, shaping and segmentation. Document text is always shaped here, never
//! by the operating system, so results are identical on every machine that has
//! the fonts of the document.

use std::ops::Range;

pub use ed_render::{FontId, Glyph, PathCmd};

mod alone;
mod catalogue;
mod fallback;
mod fonts;
mod screen;
mod shaper;

pub use catalogue::{Catalogue, InstalledFace, InstalledFamily, InstalledFile};
pub use fonts::{
    ALWAYS, BUNDLED, BundledFace, CARLITO, ComingFonts, FamilyId, FontBytes, FontError, FontHint,
    FontMatch, FontOrigin, FontStore, NOTO_SANS_DEVANAGARI, PACKED, SYNTHETIC_SLANT,
    SYNTHETIC_WEIGHT, own_faces,
};
pub use shaper::TextShaper;

/// The smallest unit the cursor may move over: one grapheme cluster, or
/// several when the font merged them (a ligature that cannot be split).
#[derive(Clone, Debug, PartialEq)]
pub struct Cluster {
    /// Byte range in the shaped text.
    pub text: Range<usize>,
    /// Range into `ShapedText::glyphs`.
    pub glyphs: Range<usize>,
    /// Left edge and width, from the start of the text.
    pub x: f32,
    pub advance: f32,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct ShapedText {
    pub glyphs: Vec<Glyph>,
    /// In text order, covering the whole input without gaps.
    pub clusters: Vec<Cluster>,
    pub width: f32,
    /// Both positive.
    pub ascent: f32,
    pub descent: f32,
    /// Stretches of one style and one font, in text order, covering the
    /// text. Empty from [`Shaper::shape`], which has one size throughout.
    pub runs: Vec<ShapedRun>,
}

/// A box that takes the place of a character, such as an inline picture.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct ObjectBox {
    pub width: f32,
    /// Above the baseline and below it, both positive.
    pub ascent: f32,
    pub descent: f32,
}

/// How a run of text is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RunStyle {
    pub family: FamilyId,
    pub bold: bool,
    pub italic: bool,
    pub size: f32,
    /// Every grapheme of the run is this box instead of glyphs.
    pub object: Option<ObjectBox>,
    /// Pairs such as "To" stand closer together.
    pub kern: bool,
    /// Letters such as "fi" may join. They do not where there is `spacing`.
    pub ligatures: bool,
    /// Room added after every letter, or taken away.
    pub spacing: f32,
}

impl RunStyle {
    pub fn new(size: f32) -> Self {
        RunStyle {
            family: FamilyId::DEFAULT,
            bold: false,
            italic: false,
            size,
            object: None,
            kern: true,
            ligatures: true,
            spacing: 0.0,
        }
    }
}

/// `len` bytes of text in one style.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StyledRun {
    pub len: usize,
    pub style: RunStyle,
}

/// Part of a [`ShapedText`] set in one style and one font.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapedRun {
    /// Byte range, on grapheme boundaries.
    pub text: Range<usize>,
    /// Range into `ShapedText::glyphs`.
    pub glyphs: Range<usize>,
    /// Index of the [`StyledRun`] this came from.
    pub style: usize,
    pub size: f32,
    /// The font the glyphs are in; meaningless for an object.
    pub font: FontId,
    /// Line extents of this run's font at its size, or of its object.
    pub ascent: f32,
    pub descent: f32,
}

/// All offsets are UTF-8 byte offsets on character boundaries.
pub trait Shaper {
    /// Shape one line or paragraph (no newlines in `text`).
    fn shape(&self, text: &str, size: f32) -> ShapedText;
    /// Grapheme boundaries, including 0 and `text.len()`.
    fn graphemes(&self, text: &str) -> Vec<usize>;
    /// Offsets where a line may break, excluding 0, including `text.len()`.
    fn line_breaks(&self, text: &str) -> Vec<usize>;
    /// The word (or space run) containing `at`.
    fn word_at(&self, text: &str, at: usize) -> Range<usize>;
    fn outline(&self, font: FontId, glyph: u32, size: f32) -> Vec<PathCmd>;

    /// Shape a paragraph made of runs in different styles. A grapheme
    /// belongs to the run its first byte is in, so a run edge inside a
    /// grapheme never splits it. Runs past the text are ignored; text past
    /// the runs takes the last run's style. Each grapheme falls back to
    /// other fonts when the run's face lacks it.
    fn shape_runs(&self, text: &str, runs: &[StyledRun]) -> ShapedText {
        shape_runs_by_parts(self, text, runs)
    }

    /// The family a document's font name is drawn with.
    fn match_font(&self, _name: &str) -> FontMatch {
        FontMatch {
            family: FamilyId::DEFAULT,
            substituted: false,
            metric_compatible: true,
        }
    }

    /// The file and the style of a font that glyphs were shaped in.
    fn origin(&self, _font: FontId) -> Option<FontOrigin> {
        None
    }

    /// How much of a font's height is above the baseline, from 0 to 1.
    fn share_above(&self, _font: FontId) -> Option<f32> {
        None
    }
}

/// Each grapheme's run: the run holding its first byte.
pub fn grapheme_runs(bounds: &[usize], runs: &[StyledRun]) -> Vec<usize> {
    let mut ends = Vec::with_capacity(runs.len());
    let mut at = 0usize;
    for r in runs {
        at = at.saturating_add(r.len);
        ends.push(at);
    }
    bounds
        .windows(2)
        .map(|w| {
            ends.partition_point(|&e| e <= w[0])
                .min(runs.len().saturating_sub(1))
        })
        .collect()
}

/// [`Shaper::shape_runs`] for shapers that shape one size at a time: each
/// stretch of graphemes in one run is shaped alone and the results laid
/// end to end.
pub fn shape_runs_by_parts<S: Shaper + ?Sized>(
    shaper: &S,
    text: &str,
    runs: &[StyledRun],
) -> ShapedText {
    let default = [StyledRun {
        len: text.len(),
        style: RunStyle::new(16.0),
    }];
    let runs = if runs.is_empty() { &default[..] } else { runs };
    let bounds = shaper.graphemes(text);
    let owner = grapheme_runs(&bounds, runs);
    let mut out = ShapedText::default();
    let mut g = 0;
    while g < owner.len() {
        let r = owner[g];
        let mut end = g + 1;
        while end < owner.len() && owner[end] == r {
            end += 1;
        }
        let range = bounds[g]..bounds[end];
        let style = runs[r].style;
        let glyph_start = out.glyphs.len();
        let (ascent, descent, font) = match style.object {
            Some(object) => {
                for w in bounds[g..=end].windows(2) {
                    out.clusters.push(Cluster {
                        text: w[0]..w[1],
                        glyphs: glyph_start..glyph_start,
                        x: out.width,
                        advance: object.width,
                    });
                    out.width += object.width;
                }
                (object.ascent, object.descent, FontId(0))
            }
            None => {
                let part = shaper.shape(&text[range.clone()], style.size);
                let x0 = out.width;
                let base = out.glyphs.len();
                out.glyphs.extend(part.glyphs.iter().map(|gl| Glyph {
                    x: gl.x + x0,
                    ..*gl
                }));
                out.clusters.extend(part.clusters.iter().map(|c| Cluster {
                    text: c.text.start + range.start..c.text.end + range.start,
                    glyphs: c.glyphs.start + base..c.glyphs.end + base,
                    x: c.x + x0,
                    advance: c.advance,
                }));
                out.width += part.width;
                let font = part.glyphs.first().map_or(FontId(0), |g| g.font);
                (part.ascent, part.descent, font)
            }
        };
        out.ascent = out.ascent.max(ascent);
        out.descent = out.descent.max(descent);
        out.runs.push(ShapedRun {
            text: range,
            glyphs: glyph_start..out.glyphs.len(),
            style: r,
            size: style.size,
            font,
            ascent,
            descent,
        });
        g = end;
    }
    out
}

/// Deterministic stand-in for tests: every char is one cluster, half the font
/// size wide; lines break after spaces and soft hyphens.
pub struct FakeShaper;

impl Shaper for FakeShaper {
    fn shape(&self, text: &str, size: f32) -> ShapedText {
        let advance = size * 0.5;
        let mut out = ShapedText {
            ascent: size * 0.8,
            descent: size * 0.2,
            ..Default::default()
        };
        for (i, (at, ch)) in text.char_indices().enumerate() {
            let x = i as f32 * advance;
            out.glyphs.push(Glyph {
                font: FontId(0),
                id: ch as u32,
                x,
                y: 0.0,
            });
            out.clusters.push(Cluster {
                text: at..at + ch.len_utf8(),
                glyphs: i..i + 1,
                x,
                advance,
            });
            out.width = x + advance;
        }
        out
    }
    fn graphemes(&self, text: &str) -> Vec<usize> {
        text.char_indices()
            .map(|(i, _)| i)
            .chain([text.len()])
            .collect()
    }
    fn line_breaks(&self, text: &str) -> Vec<usize> {
        let breaks = text.match_indices([' ', '\u{AD}']);
        let mut v: Vec<usize> = breaks.map(|(i, m)| i + m.len()).collect();
        if v.last() != Some(&text.len()) {
            v.push(text.len());
        }
        v
    }
    fn word_at(&self, text: &str, at: usize) -> Range<usize> {
        let start = text[..at].rfind(' ').map_or(0, |i| i + 1);
        let end = text[at..].find(' ').map_or(text.len(), |i| at + i);
        start..end
    }
    fn outline(&self, _: FontId, _: u32, size: f32) -> Vec<PathCmd> {
        use ed_render::Point;
        let (w, h) = (size * 0.4, size * 0.7);
        vec![
            PathCmd::MoveTo(Point { x: 0.0, y: 0.0 }),
            PathCmd::LineTo(Point { x: w, y: 0.0 }),
            PathCmd::LineTo(Point { x: w, y: -h }),
            PathCmd::LineTo(Point { x: 0.0, y: -h }),
            PathCmd::Close,
        ]
    }
}
