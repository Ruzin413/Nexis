//! Find and replace over the text of every slide, tables and groups
//! included.

use std::ops::Range;

use ed_model::doc::RichText;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{Shape, ShapeKind, SlideError, SlidePara, TextLoc, TextPos};
use ed_text::Shaper;

use crate::editor::{SlideEditor, View};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    pub match_case: bool,
    pub whole_words: bool,
}

/// Where the text is found: a paragraph and byte range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub loc: TextLoc,
    pub para: usize,
    pub range: Range<usize>,
}

/// Lower case for comparing, each character with where it came from.
fn folded(text: &str, match_case: bool, out: &mut Vec<(char, usize, usize)>) {
    out.clear();
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        if match_case || !c.is_uppercase() {
            out.push((c, i, end));
        } else {
            out.extend(c.to_lowercase().map(|l| (l, i, end)));
        }
    }
}

/// The places of `needle` (folded the same way) in `text`, none
/// overlapping. A match starts and ends between letters as the reader sees
/// them: "क" is not found in "कि".
fn matches(
    text: &str,
    needle: &[char],
    q: &Query,
    shaper: &impl Shaper,
    buffer: &mut Vec<(char, usize, usize)>,
) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    folded(text, q.match_case, buffer);
    let mut bounds: Option<Vec<usize>> = None;
    let mut i = 0;
    while i + needle.len() <= buffer.len() {
        let part = &buffer[i..i + needle.len()];
        if !part.iter().map(|c| c.0).eq(needle.iter().copied()) {
            i += 1;
            continue;
        }
        let r = part[0].1..part[needle.len() - 1].2;
        let bounds = bounds.get_or_insert_with(|| {
            let mut b = shaper.graphemes(text);
            b.extend([0, text.len()]);
            b.sort_unstable();
            b
        });
        let whole = bounds.binary_search(&r.start).is_ok() && bounds.binary_search(&r.end).is_ok();
        if whole && (!q.whole_words || is_word(text, &r, bounds)) {
            i += needle.len();
            out.push(r);
        } else {
            i += 1;
        }
    }
    out
}

/// Whether no letter touches the range. A vowel sign counts with its letter.
fn is_word(text: &str, r: &Range<usize>, bounds: &[usize]) -> bool {
    let before = bounds.partition_point(|b| *b < r.start);
    let start = before.checked_sub(1).map_or(r.start, |i| bounds[i]);
    let letter = |s: &str| s.chars().any(|c| c.is_alphanumeric() || c == '_');
    !letter(&text[start..r.start])
        && !text[r.end..].starts_with(|c: char| letter(c.encode_utf8(&mut [0; 4])))
}

/// Every text of a shape: its own, its cells', and those in a group.
pub(crate) fn texts<'a>(
    slide: ed_model::slides::SlideId,
    shape: &'a Shape,
    f: &mut dyn FnMut(TextLoc, &'a [SlidePara]),
) {
    shape.visit(&mut |s| match &s.kind {
        ShapeKind::Auto(a) => {
            if let Some(t) = &a.text {
                f(TextLoc::shape(slide, s.id), &t.paragraphs);
            }
        }
        ShapeKind::Table(t) => {
            for (r, row) in t.rows.iter().enumerate() {
                for (c, cell) in row.cells.iter().enumerate() {
                    if !cell.h_merge && !cell.v_merge {
                        f(TextLoc::cell(slide, s.id, r, c), &cell.text.paragraphs);
                    }
                }
            }
        }
        _ => {}
    });
}

impl<S: Shaper> SlideEditor<S> {
    /// Every place the text is found, in reading order: slide by slide, the
    /// shapes from back to front.
    pub fn find_all(&self, q: &Query) -> Vec<Found> {
        let mut buffer = Vec::new();
        folded(&q.text, q.match_case, &mut buffer);
        let needle: Vec<char> = buffer.iter().map(|c| c.0).collect();
        let mut out = Vec::new();
        if needle.is_empty() {
            return out;
        }
        let pres = &self.deck.pres;
        let shaper = self.renderer.shaper();
        for &id in pres.slide_ids() {
            for shape in pres.slide(id).iter().flat_map(|s| &s.shapes) {
                texts(id, shape, &mut |loc, paras| {
                    for (para, p) in paras.iter().enumerate() {
                        let found = matches(&p.text.text, &needle, q, shaper, &mut buffer);
                        out.extend(found.into_iter().map(|range| Found { loc, para, range }));
                    }
                });
            }
        }
        out
    }

    /// Which of `found` the selection is on, or would come next from the
    /// caret, from the top after the last.
    fn after_caret(&self, found: &[Found], back: bool) -> Option<usize> {
        let pres = &self.deck.pres;
        // Reading order, without searching the slide for every match.
        let order = |loc: &TextLoc, para: usize, at: usize| {
            let slide = pres.slide_index(loc.slide).unwrap_or(0);
            let mut n = 0;
            let mut shape = 0;
            for s in pres.slide(loc.slide).iter().flat_map(|s| &s.shapes) {
                s.visit(&mut |x| {
                    if x.id == loc.shape {
                        shape = n;
                    }
                    n += 1;
                });
            }
            (slide, shape, loc.cell, para, at)
        };
        let here = match self.deck.view.text {
            Some((a, h)) => {
                let (a, h) = ((a.para, a.offset), (h.para, h.offset));
                let p = if back { a.min(h) } else { a.max(h) };
                let loc = self.editing_text()?;
                order(&loc, p.0, p.1)
            }
            None => (self.current(), 0, None, 0, 0),
        };
        if found.is_empty() {
            return None;
        }
        let place = |f: &Found| order(&f.loc, f.para, f.range.start);
        Some(if back {
            let n = found.partition_point(|f| place(f) < here);
            n.checked_sub(1).unwrap_or(found.len() - 1)
        } else {
            found.partition_point(|f| place(f) < here) % found.len()
        })
    }

    fn select_found(&mut self, f: &Found) {
        self.edit_text_at(f.loc.at(f.para, f.range.start));
        let at = |o| f.loc.at(f.para, o);
        self.deck.view.text = Some((at(f.range.start), at(f.range.end)));
    }

    /// Selects the next match, or the one before, going round at the ends.
    /// Returns its number from 1 and how many there are.
    pub fn find_next(&mut self, q: &Query, back: bool) -> Option<(usize, usize)> {
        let found = self.find_all(q);
        let i = self.after_caret(&found, back)?;
        self.select_found(&found[i]);
        Some((i + 1, found.len()))
    }

    /// Replaces the selected match, if one is selected, and goes to the
    /// next. Returns the next one as [`SlideEditor::find_next`] does.
    pub fn replace_next(
        &mut self,
        q: &Query,
        with: &str,
    ) -> Result<Option<(usize, usize)>, SlideError> {
        let selected = self.deck.view.text.map(|(a, h)| {
            let (a, b) = (a.offset.min(h.offset), a.offset.max(h.offset));
            (h.loc, h.para, a..b)
        });
        if let Some((loc, para, range)) = selected {
            let f = Found { loc, para, range };
            if self.find_all(q).contains(&f) {
                let ops = self.replacing(&f, with);
                let end = f.loc.at(f.para, f.range.start + clean(with).len());
                self.history.end_merge();
                self.edit("Replace", None, ops, move |_, v| View {
                    text: Some((end, end)),
                    ..v.clone()
                })?;
                self.history.end_merge();
            }
        }
        Ok(self.find_next(q, false))
    }

    /// Replaces every match in one undo step and says how many.
    pub fn replace_all(&mut self, q: &Query, with: &str) -> Result<usize, SlideError> {
        let found = self.find_all(q);
        // From the end, so earlier places stay right.
        let ops = found.iter().rev().flat_map(|f| self.replacing(f, with));
        let ops: Vec<SlideOp> = ops.collect();
        self.history.end_merge();
        self.edit("Replace all", None, ops, |_, v| View {
            text: None,
            ..v.clone()
        })?;
        self.reset_typing();
        Ok(found.len())
    }

    /// Operations that put `with` in place of a match, in its format.
    pub(crate) fn replacing(&self, f: &Found, with: &str) -> Vec<SlideOp> {
        let at: TextPos = f.loc.at(f.para, f.range.start);
        let format = self
            .deck
            .pres
            .paragraph(f.loc, f.para)
            .and_then(|p| p.text.format_at(f.range.start).cloned())
            .unwrap_or_default();
        let mut ops = vec![SlideOp::DeleteText {
            at,
            len: f.range.len(),
        }];
        let with = clean(with);
        if !with.is_empty() {
            ops.push(SlideOp::InsertText {
                at,
                text: RichText::plain(&with, format),
            });
        }
        ops
    }
}

pub(crate) fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| ed_model::slides::slide_char(*c) && *c != '\n')
        .collect()
}
