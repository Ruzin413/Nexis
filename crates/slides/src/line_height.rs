//! The height of lines in PowerPoint: 1.2 times the size for every font, as
//! measured with 24 of them. The font only says how much of it is above the
//! letters' baseline.

use std::ops::Range;

use ed_text::{FontId, FontMatch, FontOrigin, PathCmd, ShapedText, Shaper, StyledRun};

const HEIGHT: f32 = 1.2;
/// For a shaper that does not know its fonts.
const ABOVE: f32 = 0.8;

/// A shaper whose lines are as high as PowerPoint's.
pub(crate) struct Lines<'a, S>(pub &'a S);

impl<S: Shaper> Lines<'_, S> {
    fn extents(&self, font: FontId, size: f32) -> (f32, f32) {
        let above = self.0.share_above(font).unwrap_or(ABOVE);
        (size * HEIGHT * above, size * HEIGHT * (1.0 - above))
    }
}

impl<S: Shaper> Shaper for Lines<'_, S> {
    fn shape(&self, text: &str, size: f32) -> ShapedText {
        let mut shaped = self.0.shape(text, size);
        if let Some(g) = shaped.glyphs.first() {
            (shaped.ascent, shaped.descent) = self.extents(g.font, size);
        }
        shaped
    }

    fn shape_runs(&self, text: &str, runs: &[StyledRun]) -> ShapedText {
        let mut shaped = self.0.shape_runs(text, runs);
        let (mut up, mut down) = (0.0f32, 0.0f32);
        for run in &mut shaped.runs {
            let object = runs.get(run.style).and_then(|r| r.style.object);
            if object.is_none() {
                (run.ascent, run.descent) = self.extents(run.font, run.size);
            }
            up = up.max(run.ascent);
            down = down.max(run.descent);
        }
        if !shaped.runs.is_empty() {
            (shaped.ascent, shaped.descent) = (up, down);
        }
        shaped
    }

    fn graphemes(&self, text: &str) -> Vec<usize> {
        self.0.graphemes(text)
    }

    fn line_breaks(&self, text: &str) -> Vec<usize> {
        self.0.line_breaks(text)
    }

    fn word_at(&self, text: &str, at: usize) -> Range<usize> {
        self.0.word_at(text, at)
    }

    fn outline(&self, font: FontId, glyph: u32, size: f32) -> Vec<PathCmd> {
        self.0.outline(font, glyph, size)
    }

    fn match_font(&self, name: &str) -> FontMatch {
        self.0.match_font(name)
    }

    fn origin(&self, font: FontId) -> Option<FontOrigin> {
        self.0.origin(font)
    }

    fn share_above(&self, font: FontId) -> Option<f32> {
        self.0.share_above(font)
    }
}

/// How far below its top a line of this height has its letters, when it is
/// not as high as the letters ask for: what is taken away goes from above
/// them, but three quarters of the line stay there; what is added goes above
/// until there are three quarters. `ascent` is where they are in a line of
/// `natural` height.
pub(crate) fn baseline(ascent: f32, natural: f32, height: f32) -> f32 {
    let least = height * 0.75;
    if ascent >= height {
        return least;
    }
    (ascent - (natural - height).max(0.0)).max(least)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Calibri, Segoe UI and Georgia of size 1 with 70 to 200 % between lines,
    /// read from a PDF file PowerPoint made.
    #[test]
    fn letters_are_where_powerpoint_puts_them() {
        let measured = [
            (0.7, [0.633, 0.632, 0.633]),
            (0.9, [0.819, 0.854, 0.850]),
            (1.2, [1.083, 1.082, 1.083]),
            (1.5, [1.353, 1.351, 1.354]),
            (2.0, [1.803, 1.803, 1.804]),
        ];
        for (lines, all) in measured {
            for (ascent, there) in [0.939, 0.974, 0.969].into_iter().zip(all) {
                let got = baseline(ascent, HEIGHT, HEIGHT * lines);
                assert!((got - there).abs() < 0.005, "{lines} {ascent}: {got}");
            }
        }
    }
    use ed_text::{NOTO_SANS_DEVANAGARI, RunStyle, TextShaper};

    /// In PDF files PowerPoint made, the first line of Calibri, which has
    /// Carlito's measures, sits 0.936 of its size below the top.
    #[test]
    fn lines_are_as_high_as_in_powerpoint() {
        let shaper = TextShaper::bundled().unwrap();
        let lines = Lines(&shaper);
        let shaped = lines.shape("Office", 10.0);
        assert!((shaped.ascent - 9.36).abs() < 0.01, "{}", shaped.ascent);
        assert!((shaped.ascent + shaped.descent - 12.0).abs() < 1e-3);
        let run = |len, size| StyledRun {
            len,
            style: RunStyle::new(size),
        };
        let shaped = lines.shape_runs("ab नेपाल", &[run(3, 10.0), run(15, 20.0)]);
        let last = shaped.runs.last().unwrap();
        assert_eq!(last.font, NOTO_SANS_DEVANAGARI);
        assert!((last.ascent + last.descent - 24.0).abs() < 1e-3);
        assert_eq!(shaped.ascent, last.ascent);
    }
}
