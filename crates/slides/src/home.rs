//! What the Home tab does with text besides fonts and lists: capitals,
//! highlight, room between letters, plain letters, where the text stands in
//! its box, its direction and columns, and the numbers of paragraphs.

use ed_editor::rich::{LetterCase, case_changes};
use ed_model::doc::{Align, CharProp, EffectiveChar, Emu, Highlight, RichText, VerticalAlign};
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    BodyProps, ShapeKind, SlideError, SlideParaProp, Spacing, TextAnchor, TextLoc, TextPos,
};
use ed_text::Shaper;

use crate::editor::SlideEditor;

/// What the selected text has, or the first of several texts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HomeState {
    /// There is a text whose box can be changed.
    pub text: bool,
    pub anchor: Option<TextAnchor>,
    /// `vert`, `vert270` and so on, or `horz`.
    pub direction: String,
    pub columns: u32,
    pub column_gap: Emu,
    /// 0xRRGGBB
    pub highlight: Option<u32>,
    /// Hundredths of a point.
    pub letter_spacing: i32,
    /// Superscript, or subscript.
    pub raised: Option<bool>,
}

/// The numbers of a paragraph.
#[derive(Clone, Debug, PartialEq)]
pub struct ParaNumbers {
    pub align: Align,
    pub margin_left: Emu,
    /// Of the first line, from the margin; negative for a hanging one.
    pub indent: Emu,
    pub before: Spacing,
    pub after: Spacing,
    pub lines: Spacing,
}

/// What letters have when nothing is said of them. Links and languages stay.
fn no_format() -> Vec<CharProp> {
    use CharProp as P;
    vec![
        P::Bold(None),
        P::BoldCs(None),
        P::Italic(None),
        P::ItalicCs(None),
        P::Underline(None),
        P::Strike(None),
        P::DoubleStrike(None),
        P::Font(None),
        P::FontEastAsia(None),
        P::FontCs(None),
        P::Size(None),
        P::SizeCs(None),
        P::Color(None),
        P::Highlight(None),
        P::Vertical(None),
        P::Kern(None),
        P::Ligatures(None),
        P::Spacing(None),
        P::Look(None),
    ]
}

impl<S: Shaper> SlideEditor<S> {
    /// The texts a command is for: the one being edited, or those of the
    /// selected shapes with the cells of tables and the shapes in groups.
    pub(crate) fn bodies(&self) -> Vec<TextLoc> {
        if let Some(loc) = self.editing_text() {
            return vec![loc];
        }
        let Some(id) = self.current_slide() else {
            return Vec::new();
        };
        let slide = self.deck.pres.slide(id);
        let picked = self.cell_selection().and_then(|_| self.target_cells());
        let mut out = Vec::new();
        for shape in self.deck.view.shapes.iter() {
            let Some(shape) = slide.and_then(|s| s.find_shape(*shape)) else {
                continue;
            };
            for x in shape.flattened() {
                match &x.kind {
                    ShapeKind::Auto(a) if a.text.is_some() => out.push(TextLoc::shape(id, x.id)),
                    ShapeKind::Table(t) => {
                        for (r, row) in t.rows.iter().enumerate() {
                            let cells = row.cells.iter().enumerate();
                            let seen = cells.filter(|(c, x)| {
                                let picked = picked.is_none_or(|p| p.holds((r, *c)));
                                picked && !x.h_merge && !x.v_merge
                            });
                            out.extend(seen.map(|(c, _)| TextLoc::cell(id, x.id, r, c)));
                        }
                    }
                    _ => {}
                }
            }
        }
        out
    }

    fn body_props(&self, loc: TextLoc) -> BodyProps {
        crate::text::Source::Slide(loc).body_props(&self.deck.pres)
    }

    pub fn home_state(&self) -> HomeState {
        let Some(loc) = self.bodies().first().copied() else {
            return HomeState::default();
        };
        let props = self.body_props(loc);
        let at = match self.text_selection() {
            Some((a, h)) if (h.para, h.offset) < (a.para, a.offset) => h,
            Some((a, _)) => a,
            None => loc.at(0, 0),
        };
        let chars: Option<EffectiveChar> = self.deck.pres.char_format(at).ok();
        let c = chars.as_ref();
        HomeState {
            text: true,
            anchor: props.anchor,
            direction: props.vertical.unwrap_or_default(),
            columns: props.columns.unwrap_or(1),
            column_gap: props.column_gap.unwrap_or(0),
            highlight: c.and_then(|c| c.highlight),
            letter_spacing: c.map_or(0, |c| c.spacing),
            raised: match c.map(|c| c.vertical) {
                Some(VerticalAlign::Superscript) => Some(true),
                Some(VerticalAlign::Subscript) => Some(false),
                _ => None,
            },
        }
    }

    // ---- The box of the text ----

    pub(crate) fn change_boxes(
        &mut self,
        label: &str,
        change: impl Fn(&mut BodyProps),
    ) -> Result<(), SlideError> {
        let mut ops = Vec::new();
        for loc in self.bodies() {
            let Some(old) = self.deck.pres.text(loc) else {
                continue;
            };
            let mut body = old.clone();
            change(&mut body.props);
            if body != *old {
                ops.push(SlideOp::SetText {
                    loc,
                    body: Some(Box::new(body)),
                });
            }
        }
        if ops.is_empty() {
            return Ok(());
        }
        self.history.end_merge();
        self.edit_keeping_view(label, ops)
    }

    /// Puts the text at the top, in the middle or at the bottom of its box.
    pub fn set_text_anchor(&mut self, to: TextAnchor) -> Result<(), SlideError> {
        self.change_boxes("Align Text", |p| p.anchor = Some(to))
    }

    /// `horz`, `vert` or `vert270`.
    pub fn set_text_direction(&mut self, to: &str) -> Result<(), SlideError> {
        self.change_boxes("Text Direction", |p| p.vertical = Some(to.to_string()))
    }

    /// Text in table cells has no columns.
    pub fn set_text_columns(&mut self, count: u32, gap: Option<Emu>) -> Result<(), SlideError> {
        if self.bodies().iter().any(|loc| loc.cell.is_some()) {
            return Ok(());
        }
        self.change_boxes("Columns", |p| {
            p.columns = Some(count.clamp(1, 16));
            if gap.is_some() {
                p.column_gap = gap;
            }
        })
    }

    // ---- Letters ----

    pub fn set_highlight(&mut self, to: Option<Highlight>) -> Result<(), SlideError> {
        self.format_chars("Text Highlight", vec![CharProp::Highlight(to)])
    }

    /// Hundredths of a point between letters; negative for less than usual.
    pub fn set_letter_spacing(&mut self, to: i32) -> Result<(), SlideError> {
        let to = to.clamp(-158_400, 158_400);
        self.format_chars("Character Spacing", vec![CharProp::Spacing(Some(to))])
    }

    /// Superscript or subscript, or neither where it is so already.
    pub fn toggle_raised(&mut self, up: bool) -> Result<(), SlideError> {
        let to = match (self.home_state().raised == Some(up), up) {
            (true, _) => VerticalAlign::Baseline,
            (_, true) => VerticalAlign::Superscript,
            (_, false) => VerticalAlign::Subscript,
        };
        let label = if up { "Superscript" } else { "Subscript" };
        self.format_chars(label, vec![CharProp::Vertical(Some(to))])
    }

    /// Letters as the place they stand in has them.
    pub fn clear_format(&mut self) -> Result<(), SlideError> {
        self.format_chars("Clear Formatting", no_format())
    }

    /// What of the texts a command for letters changes: the selection, the
    /// word at the caret, or all of the selected shapes.
    fn letters(&self) -> Vec<(TextPos, usize)> {
        let Some((a, h)) = self.text_selection() else {
            let whole = |loc: TextLoc| {
                let count = self.deck.pres.text(loc).map_or(0, |t| t.paragraphs.len());
                (0..count).map(move |p| loc.at(p, 0))
            };
            let all = self.bodies().into_iter().flat_map(whole);
            return all
                .map(|at| (at, self.para_text(at.loc, at.para).len()))
                .collect();
        };
        if a == h {
            let word = self.words_here().map(|w| w.0);
            return word
                .map(|w| (w.loc.at(w.para, w.range.start), w.range.end))
                .into_iter()
                .collect();
        }
        let (a, b) = match (a.para, a.offset) <= (h.para, h.offset) {
            true => (a, h),
            false => (h, a),
        };
        let part = |p: usize| {
            let from = if p == a.para { a.offset } else { 0 };
            let len = self.para_text(a.loc, p).len();
            let to = if p == b.para { b.offset } else { len };
            (a.loc.at(p, from), to)
        };
        (a.para..=b.para).map(part).collect()
    }

    /// Changes small and capital letters. Scripts without them, such as
    /// Devanagari, stay as they are.
    pub fn change_case(&mut self, case: LetterCase) -> Result<(), SlideError> {
        let mut ops = Vec::new();
        let mut view = self.deck.view.clone();
        for (at, to) in self.letters() {
            let Some(p) = self.deck.pres.paragraph(at.loc, at.para) else {
                continue;
            };
            let changes = case_changes(&p.text.text, at.offset, to, case);
            // Letters beside each other in one format change together.
            let mut runs: Vec<(usize, usize, RichText)> = Vec::new();
            for (i, c, new) in changes {
                let Some(format) = p.text.format_at(i) else {
                    continue;
                };
                let end = i + c.len_utf8();
                // Behind the letter the ends of the selection move with it.
                let more = new.len() as isize - c.len_utf8() as isize;
                if let (Some((a, h)), true) = (&mut view.text, more != 0) {
                    let old = self.deck.view.text.unwrap_or((*a, *h));
                    for (new, old) in [(a, old.0), (h, old.1)] {
                        if (old.loc, old.para) == (at.loc, at.para) && old.offset >= end {
                            new.offset = new.offset.saturating_add_signed(more);
                        }
                    }
                }
                match runs.last_mut() {
                    Some((_, last, text)) if *last == i && text.spans[0].format == *format => {
                        *last = end;
                        text.text.push_str(&new);
                        text.spans[0].len += new.len();
                    }
                    _ => runs.push((i, end, RichText::plain(&new, format.clone()))),
                }
            }
            // From the end, so that the places before stay right.
            for (from, end, text) in runs.into_iter().rev() {
                let at = at.loc.at(at.para, from);
                ops.push(SlideOp::DeleteText {
                    at,
                    len: end - from,
                });
                ops.push(SlideOp::InsertText { at, text });
            }
        }
        if ops.is_empty() {
            return Ok(());
        }
        self.history.end_merge();
        self.edit("Change Case", None, ops, move |_, _| view.clone())?;
        self.history.end_merge();
        Ok(())
    }

    /// Goes through capitals, small letters and capitals at the start of
    /// words, as Shift+F3 does.
    pub fn next_case(&mut self) -> Result<(), SlideError> {
        let mut text = String::new();
        for (at, to) in self.letters() {
            text.push_str(&self.para_text(at.loc, at.para)[at.offset..to]);
        }
        let upper = text.chars().any(char::is_uppercase);
        let lower = text.chars().any(char::is_lowercase);
        self.change_case(match (upper, lower) {
            (true, false) => LetterCase::Lower,
            (false, true) => LetterCase::Words,
            _ => LetterCase::Upper,
        })
    }

    // ---- Paragraphs ----

    /// The numbers of the first paragraph selected.
    pub fn para_numbers(&self) -> Option<ParaNumbers> {
        let (loc, para) = match self.text_selection() {
            Some((a, h)) => (a.loc, a.para.min(h.para)),
            None => (*self.bodies().first()?, 0),
        };
        let f = self.deck.pres.para_format(loc, para).ok()?;
        Some(ParaNumbers {
            align: f.align,
            margin_left: f.margin_left,
            indent: f.indent,
            before: f.space_before,
            after: f.space_after,
            lines: f.line_spacing,
        })
    }

    /// Sets what is different between the two for the selected paragraphs.
    pub fn set_para_numbers(
        &mut self,
        old: &ParaNumbers,
        new: &ParaNumbers,
    ) -> Result<(), SlideError> {
        use SlideParaProp as P;
        let props = [
            (old.align != new.align).then(|| P::Align(Some(new.align.clone()))),
            (old.margin_left != new.margin_left).then_some(P::MarginLeft(Some(new.margin_left))),
            (old.indent != new.indent).then_some(P::Indent(Some(new.indent))),
            (old.before != new.before).then_some(P::SpaceBefore(Some(new.before))),
            (old.after != new.after).then_some(P::SpaceAfter(Some(new.after))),
            (old.lines != new.lines).then_some(P::LineSpacing(Some(new.lines))),
        ];
        let props: Vec<_> = props.into_iter().flatten().collect();
        match props.is_empty() {
            true => Ok(()),
            false => self.format_paragraphs("Paragraph", props),
        }
    }
}

#[cfg(test)]
#[path = "home_tests.rs"]
mod tests;
