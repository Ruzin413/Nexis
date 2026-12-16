//! Fonts, shaping and segmentation. Document text is always shaped here, never
//! by the operating system, so results are identical on every machine.

use std::ops::Range;

pub use ed_render::{FontId, Glyph, PathCmd};

mod fonts;
mod shaper;

pub use fonts::{CARLITO, FontError, FontStore, NOTO_SANS_DEVANAGARI};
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
}

/// Deterministic stand-in for tests: every char is one cluster, half the font
/// size wide; lines break after spaces.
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
        let mut v: Vec<usize> = text.match_indices(' ').map(|(i, _)| i + 1).collect();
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
