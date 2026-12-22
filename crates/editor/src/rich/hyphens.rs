//! Words divided at the ends of lines, by themselves or at soft hyphens.
//!
//! Where a word may be divided is asked of [`Divide`] only for the words at
//! the ends of lines, one or none for each.

use std::sync::Arc;

use ed_model::doc::{BlockId, Hyphenation};
use ed_model::doc_ops::DocOp;
use ed_text::{ShapedText, Shaper, StyledRun};

use super::DocEditor;
use super::core::Core;
use super::para::{GlyphRun, ParaLayout};
use super::runs::twips;

pub const SOFT_HYPHEN: char = '\u{AD}';

/// Where a word can be divided, as byte offsets into it.
pub type Divide = Arc<dyn Fn(&str) -> Vec<usize> + Send + Sync>;

/// How the words of a paragraph are divided.
#[derive(Clone)]
pub(crate) struct Hyphens {
    /// `None`: only at soft hyphens.
    divide: Option<Divide>,
    /// No word is divided when less than this stays empty without.
    zone: f32,
    /// Most lines in a row with a hyphen; 0 for any number.
    limit: u32,
    /// Words in capitals are divided too.
    caps: bool,
    /// The hyphen in the look of every run, and where the run ends.
    dashes: Vec<(usize, ShapedText)>,
    /// Lines with a hyphen right before the one being made.
    pub before: u32,
}

impl std::fmt::Debug for Hyphens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hyphens")
            .field("auto", &self.divide.is_some())
            .finish_non_exhaustive()
    }
}

/// The letters of `text`, without what is around them.
fn word(text: &str) -> (usize, &str) {
    let letter = |c: char| c.is_alphanumeric() || c == SOFT_HYPHEN;
    let start = text.find(letter).unwrap_or(text.len());
    let rest = &text[start..];
    // Signs after a letter belong to it.
    let end = rest.trim_end_matches(|c: char| {
        c.is_whitespace()
            || c.is_ascii_punctuation()
            || "\u{964}\u{965}\u{201C}\u{201D}\u{2018}\u{2019}\u{2026}\u{2013}\u{2014}".contains(c)
    });
    (start, end)
}

impl ParaLayout {
    /// Divides words from now on, and lays the lines out again.
    pub(crate) fn hyphenate(&mut self, text: &str, hyphens: Hyphens) {
        self.hyphens = Some(hyphens);
        self.wrap(text, self.wrap_width);
    }

    fn dash(&self, end: usize) -> Option<(usize, &ShapedText)> {
        let dashes = &self.hyphens.as_ref()?.dashes;
        let k = dashes.partition_point(|d| d.0 < end);
        Some((k, &dashes.get(k)?.1))
    }

    /// Whether a line from `start` to `end` ends inside a word, and how wide
    /// its hyphen is.
    pub(crate) fn dash_width(&self, text: &str, start: usize, end: usize) -> Option<f32> {
        if self.hyphens.is_none() || end <= start || end >= text.len() {
            return None;
        }
        let soft = text[..end].ends_with(SOFT_HYPHEN);
        if !soft && self.breaks.binary_search(&end).is_ok() {
            return None;
        }
        let whole = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric());
        // A word too wide for the line is only cut.
        let cut = !soft && !self.divided.contains(&end);
        let inside = soft || whole(text[end..].chars().next());
        if cut || !inside {
            return None;
        }
        Some(self.dash(end)?.1.width)
    }

    /// The end of a line from `s` on inside the word that does not fit, if
    /// the word can be divided there. Without that it ends at `end`; the next
    /// place to break it is `next`.
    pub(crate) fn divided_end(
        &self,
        text: &str,
        s: usize,
        end: Option<usize>,
        next: usize,
        avail: f32,
    ) -> Option<usize> {
        let h = self.hyphens.as_ref()?;
        let divide = h.divide.as_ref()?;
        if h.limit > 0 && h.before >= h.limit {
            return None;
        }
        let from = end.unwrap_or(s);
        let x0 = self.x(text, s);
        if let Some(end) = end {
            let used = self.x(text, s + super::para::visible(&text[s..end])) - x0;
            if avail - used <= h.zone {
                return None;
            }
        }
        let (at, word) = word(text.get(from..next)?);
        let capitals = |w: &str| w == w.to_uppercase() && w != w.to_lowercase();
        if word.is_empty() || word.contains(SOFT_HYPHEN) || !h.caps && capitals(word) {
            return None;
        }
        divide(word)
            .into_iter()
            .map(|p| from + at + p)
            .filter(|p| *p > s && self.stops.binary_search(p).is_ok())
            .take_while(|p| {
                let dash = self.dash(*p).map_or(0.0, |d| d.1.width);
                self.x(text, *p) - x0 + dash <= avail + 0.01
            })
            .last()
    }

    /// The hyphen at the end of a line, from the column's left edge.
    pub(crate) fn dash_glyphs(&self, end: usize, x: f32) -> Option<GlyphRun> {
        let (k, dash) = self.dash(end)?;
        let size = dash.runs.first()?.size;
        let glyphs = dash
            .glyphs
            .iter()
            .map(|g| ed_text::Glyph { x: x + g.x, ..*g });
        Some(GlyphRun {
            paint: k,
            size,
            glyphs: glyphs.collect(),
        })
    }
}

impl<S: Shaper> Core<S> {
    /// Divides the words of a paragraph if it wants that.
    pub(crate) fn divide_words(
        &self,
        layout: &mut ParaLayout,
        id: BlockId,
        runs: &[StyledRun],
        never: bool,
    ) {
        let Some(p) = self.doc.paragraph(id) else {
            return;
        };
        let text = &p.text.text;
        let all = self.doc.hyphenation;
        let divide = self.divide.clone().filter(|_| all.auto && !never);
        if divide.is_none() && !text.contains(SOFT_HYPHEN) {
            return;
        }
        let mut at = 0;
        let dashes = runs.iter().map(|r| {
            at += r.len;
            let one = StyledRun {
                len: 1,
                style: r.style,
            };
            (at, self.shaper.shape_runs("-", &[one]))
        });
        let hyphens = Hyphens {
            divide,
            zone: twips(all.zone),
            limit: all.limit,
            caps: all.caps,
            dashes: dashes.collect(),
            before: 0,
        };
        layout.hyphenate(text, hyphens);
    }
}

impl<S: Shaper> DocEditor<S> {
    /// Who knows where words can be divided. Words in capitals are left out
    /// here if the document says so.
    pub fn set_divider(&mut self, divide: Divide) {
        self.core.divide = Some(divide);
        if self.core.doc.hyphenation.auto {
            self.core.in_body(|c| c.touch_all());
        }
    }

    pub fn hyphenation(&self) -> Hyphenation {
        self.core.doc.hyphenation
    }

    /// Divides words by themselves in the whole document, or not.
    pub fn set_hyphenation(&mut self, new: Hyphenation) -> bool {
        new.is_valid()
            && self
                .apply_ops("Hyphenation", vec![DocOp::SetHyphenation(new)])
                .is_ok()
    }
}
