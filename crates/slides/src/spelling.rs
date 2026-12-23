//! What a spelling checker reads of the slides, putting right what it found,
//! and the waved lines under it.

use std::ops::Range;

use ed_editor::rich::{ProofText, UNCHECKED};
use ed_model::doc::{CharFormat, CharProp, VerticalAlign};
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{ShapeId, SlideError, SlideId, TextLoc, TextPos};
use ed_render::{Color, Item, PathCmd, Point, Rect, Scale};
use ed_text::Shaper;

use crate::editor::{SlideEditor, View};
use crate::find::{Found, clean, texts};
use crate::scene::ShapeBox;

const WRONG: Color = Color(0xD1242FFF);
const GRAMMAR: Color = Color(0x2F6FDEFF);
/// How wide and high half a wave is on the screen.
const STEP: f32 = 2.0;
/// Text before the caret further away than this is not looked at.
const NEAR: usize = 4_000;

/// Stands for the speaker notes of a slide, whose lines are its paragraphs.
pub const NOTES: ShapeId = ShapeId(u64::MAX);

/// Something wrong in the text of the slide shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProofMark {
    pub loc: TextLoc,
    pub para: usize,
    pub range: Range<usize>,
    /// Not the spelling of a word: a blue line.
    pub grammar: bool,
}

/// A waved line whose middle is at `y`; `px` is one pixel of the screen.
fn wave(x0: f32, x1: f32, y: f32, px: f32, grammar: bool) -> Item {
    let step = STEP * px;
    let mut cmds = vec![PathCmd::MoveTo(Point::new(x0, y + step / 2.0))];
    // The numbers of a file can be anything.
    let steps = (((x1 - x0) / step).ceil().max(1.0) as usize).min(5_000);
    for i in 1..=steps {
        let up = if i % 2 == 1 { -step } else { step } / 2.0;
        let x = (x0 + i as f32 * step).min(x1);
        cmds.push(PathCmd::LineTo(Point::new(x, y + up)));
    }
    Item::Path {
        cmds,
        color: if grammar { GRAMMAR } else { WRONG },
        stroke: Some(px),
    }
}

fn waves(sb: &ShapeBox, m: &ProofMark, px: f32, out: &mut Vec<Item>) {
    let Some(text) = sb.text_at(m.loc) else {
        return;
    };
    let Some(b) = text.paras.get(m.para) else {
        return;
    };
    let mut items = Vec::new();
    for (k, line) in b.layout.lines.iter().enumerate() {
        let (from, to) = (m.range.start.max(line.start), m.range.end.min(line.end));
        if from >= to {
            continue;
        }
        let a = b.x + b.layout.line_x(&b.text, k, from);
        let e = b.x + b.layout.line_x(&b.text, k, to);
        let foot = b.y + line.top + line.height;
        let y = (b.y + line.top + line.baseline + 3.0 * px).min(foot - px);
        items.push(wave(a.min(e), a.max(e), y, px, m.grammar));
    }
    let mut items = text.turned(items);
    match sb.text_degrees().rem_euclid(360.0) == 0.0 {
        true => out.append(&mut items),
        false => out.push(Item::Rotated {
            center: Point::new(sb.frame.x + sb.frame.w / 2.0, sb.frame.y + sb.frame.h / 2.0),
            degrees: sb.text_degrees(),
            flip_h: false,
            flip_v: false,
            items,
        }),
    }
}

impl<S: Shaper> SlideEditor<S> {
    /// Every paragraph with text, in reading order, the notes of a slide
    /// after it.
    pub fn proof_order(&self) -> Vec<(TextLoc, usize)> {
        let mut out = Vec::new();
        for &id in self.deck.pres.slide_ids() {
            self.full_paragraphs(id, &mut out);
            let lines = self.notes_of(id).split('\n').enumerate();
            let full = lines.filter(|(_, l)| !l.is_empty());
            out.extend(full.map(|(i, _)| (TextLoc::shape(id, NOTES), i)));
        }
        out
    }

    fn notes_of(&self, slide: SlideId) -> &str {
        let slide = self.deck.pres.slide(slide);
        slide.and_then(|s| s.notes.as_deref()).unwrap_or("")
    }

    /// The text of a paragraph or a line of notes.
    fn proof_words(&self, loc: TextLoc, para: usize) -> &str {
        match loc.shape == NOTES {
            true => self.notes_of(loc.slide).split('\n').nth(para),
            false => Some(self.para_text(loc, para)),
        }
        .unwrap_or("")
    }

    /// What to check of the lines of the notes of the slide shown.
    pub fn proof_notes(&self) -> Vec<((TextLoc, usize), ProofText)> {
        let Some(slide) = self.current_slide() else {
            return Vec::new();
        };
        let lines = self.notes_of(slide).split('\n').enumerate();
        let full = lines.filter(|(_, l)| !l.is_empty());
        full.map(|(i, l)| ((TextLoc::shape(slide, NOTES), i), plain(l)))
            .collect()
    }

    /// The same of the slide shown only, without its notes.
    pub fn proof_shown(&self) -> Vec<(TextLoc, usize)> {
        let mut out = Vec::new();
        if let Some(id) = self.current_slide() {
            self.full_paragraphs(id, &mut out);
        }
        out
    }

    fn full_paragraphs(&self, slide: SlideId, out: &mut Vec<(TextLoc, usize)>) {
        let slides = self.deck.pres.slide(slide).into_iter();
        for shape in slides.flat_map(|s| &s.shapes) {
            texts(slide, shape, &mut |loc, paras| {
                let full = paras.iter().enumerate();
                let full = full.filter(|(_, p)| !p.text.text.is_empty());
                out.extend(full.map(|(i, _)| (loc, i)));
            });
        }
    }

    /// What to check of a paragraph, with the languages it is marked as.
    pub fn proof_text(&self, loc: TextLoc, para: usize) -> Option<ProofText> {
        if loc.shape == NOTES {
            return Some(plain(self.proof_words(loc, para)));
        }
        self.proof_part(loc, para, 0, usize::MAX)
    }

    /// The text before the caret, or what of it is near, while nothing is
    /// selected.
    pub fn proof_before_caret(&self) -> Option<ProofText> {
        let (a, h) = self.deck.view.text?;
        if a != h || self.composition.is_some() {
            return None;
        }
        let text = self.para_text(h.loc, h.para);
        let mut from = h.offset.saturating_sub(NEAR);
        while !text.is_char_boundary(from) {
            from += 1;
        }
        self.proof_part(h.loc, h.para, from, h.offset)
    }

    fn proof_part(&self, loc: TextLoc, para: usize, from: usize, to: usize) -> Option<ProofText> {
        let p = self.deck.pres.paragraph(loc, para)?;
        let mut out = ProofText::default();
        let mut next = 0;
        for s in &p.text.spans {
            let start = next.max(from);
            next += s.len;
            let end = next.min(to);
            if start < end {
                out.push_as(p.text.text.get(start..end)?, start, &s.format);
            }
        }
        Some(out)
    }

    /// Selects a part of a paragraph and shows its slide; of notes, only
    /// shows the slide.
    pub fn show_part(&mut self, loc: TextLoc, para: usize, range: Range<usize>) -> bool {
        if self.proof_words(loc, para).get(range.clone()).is_none() || range.is_empty() {
            return false;
        }
        if loc.shape == NOTES {
            self.end_text();
            if let Some(i) = self.deck.pres.slide_index(loc.slide) {
                self.go_to(i);
            }
            return true;
        }
        self.edit_text_at(loc.at(para, range.start));
        self.deck.view.text = Some((loc.at(para, range.start), loc.at(para, range.end)));
        true
    }

    fn holds(&self, f: &Found) -> bool {
        let text = self.proof_words(f.loc, f.para);
        !f.range.is_empty() && text.get(f.range.clone()).is_some()
    }

    /// Puts `with` in place of a part of a paragraph, in the format of its
    /// first letter, as one undo step. The caret goes behind it.
    pub fn correct(&mut self, f: &Found, with: &str) -> Result<(), SlideError> {
        if !self.holds(f) {
            return Ok(());
        }
        if f.loc.shape == NOTES {
            return self.correct_all(std::slice::from_ref(f), with).map(|_| ());
        }
        let ops = self.replacing(f, with);
        let end = f.loc.at(f.para, f.range.start + added(&ops));
        self.correction("Correct", ops, end)
    }

    /// New notes for every slide with places in them. `places` are of notes,
    /// from the last one of a line on.
    fn replacing_notes(&self, places: &[&Found], with: &str) -> Vec<SlideOp> {
        let mut slides: Vec<(SlideId, Vec<String>)> = Vec::new();
        for f in places {
            let slide = f.loc.slide;
            let i = slides.iter().position(|s| s.0 == slide).unwrap_or_else(|| {
                let lines = self.notes_of(slide).split('\n').map(str::to_owned);
                slides.push((slide, lines.collect()));
                slides.len() - 1
            });
            if let Some(line) = slides[i].1.get_mut(f.para) {
                line.replace_range(f.range.clone(), &clean(with));
            }
        }
        let new = slides.into_iter().map(|(slide, lines)| SlideOp::SetNotes {
            slide,
            notes: Some(lines.join("\n")),
        });
        new.collect()
    }

    fn correction(
        &mut self,
        label: &str,
        ops: Vec<SlideOp>,
        caret: TextPos,
    ) -> Result<(), SlideError> {
        self.history.end_merge();
        self.edit(label, None, ops, move |_, _| View {
            slide: Some(caret.loc.slide),
            shapes: vec![caret.loc.shape],
            text: Some((caret, caret)),
            cells: None,
        })?;
        self.reset_typing();
        Ok(())
    }

    /// The same at many places as one step. `places` are in any order and
    /// apart from each other. Says how many were changed.
    pub fn correct_all(&mut self, places: &[Found], with: &str) -> Result<usize, SlideError> {
        let mut places: Vec<&Found> = places.iter().filter(|f| self.holds(f)).collect();
        // From the last one on, so that the places before it stay right.
        places.sort_by_key(|f| std::cmp::Reverse(f.range.start));
        let count = places.len();
        let (notes, texts): (Vec<&Found>, Vec<&Found>) =
            places.into_iter().partition(|f| f.loc.shape == NOTES);
        let ops = texts.iter().flat_map(|f| self.replacing(f, with));
        let mut ops: Vec<SlideOp> = ops.collect();
        ops.extend(self.replacing_notes(&notes, with));
        self.history.end_merge();
        self.edit("Correct all", None, ops, |_, v| View {
            text: None,
            ..v.clone()
        })?;
        self.reset_typing();
        Ok(count)
    }

    /// Corrects what was just typed: `range` is before the caret, which stays
    /// where it is in the text. A step of its own, so that undo gives back
    /// what was typed. `raised` is the part of `with` that is superscript.
    pub fn auto_correct(
        &mut self,
        range: Range<usize>,
        with: &str,
        raised: Option<Range<usize>>,
    ) -> Result<bool, SlideError> {
        let Some((_, head)) = self.deck.view.text else {
            return Ok(false);
        };
        let f = Found {
            loc: head.loc,
            para: head.para,
            range,
        };
        if f.range.end > head.offset || !self.holds(&f) {
            return Ok(false);
        }
        let mut ops = self.replacing(&f, with);
        let new = added(&ops);
        if let Some(r) = raised.filter(|r| with.get(r.clone()).is_some() && new == with.len()) {
            ops.push(SlideOp::FormatText {
                at: f.loc.at(f.para, f.range.start + r.start),
                len: r.len(),
                props: vec![CharProp::Vertical(Some(VerticalAlign::Superscript))],
            });
        }
        let caret = f.loc.at(f.para, head.offset - f.range.len() + new);
        self.correction("AutoCorrect", ops, caret)?;
        Ok(true)
    }

    /// The word the caret is in or behind, or the words selected in one
    /// paragraph.
    pub fn words_here(&self) -> Option<(Found, String)> {
        let (a, b) = self.deck.view.text?;
        if a.para != b.para {
            return None;
        }
        let (from, to) = (a.offset.min(b.offset), a.offset.max(b.offset));
        let text = self.para_text(a.loc, a.para);
        let range = if from != to {
            from..to
        } else {
            let (before, after) = text.split_at_checked(from)?;
            let letter = |c: &char| !c.is_whitespace() && *c != ed_model::doc::OBJECT;
            let at = match after.chars().next().filter(letter) {
                Some(_) => from,
                None => from - before.chars().next_back().filter(letter)?.len_utf8(),
            };
            self.renderer.shaper().word_at(text, at)
        };
        let part = text.get(range.clone())?;
        let start = range.start + part.len() - part.trim_start().len();
        let words = part.trim().to_string();
        let found = Found {
            loc: a.loc,
            para: a.para,
            range: start..start + words.len(),
        };
        (!words.is_empty()).then_some((found, words))
    }

    /// The language the text at the caret is marked as.
    pub fn language_here(&self) -> Option<String> {
        let (a, b) = self.deck.view.text?;
        let at = match (a.para, a.offset) <= (b.para, b.offset) {
            true => a,
            false => b,
        };
        let whole = self.proof_text(at.loc, at.para)?;
        let here = whole.languages.iter().rev();
        let mut here = here.filter(|l| l.0.start <= at.offset);
        here.next().map(|l| l.1.clone())
    }

    /// Marks the selected text, or what is typed next, as one of a language;
    /// [`UNCHECKED`] has it left alone.
    pub fn set_language(&mut self, tag: &str) -> Result<(), SlideError> {
        let props = match tag {
            UNCHECKED => vec![CharProp::NoProof(Some(true))],
            _ => vec![
                CharProp::Language(Some(tag.into())),
                CharProp::NoProof(None),
            ],
        };
        self.format_chars("Language", props)
    }

    /// The waved lines under what is wrong, over the slide shown.
    pub fn proof_lines(&mut self, marks: &[ProofMark], scale: f32, origin: Point) -> Vec<Item> {
        let current = self.current();
        let Some(scene) = self.scene(current).filter(|_| !marks.is_empty()) else {
            return Vec::new();
        };
        let mut items = Vec::new();
        for m in marks {
            if let Some(sb) = scene.shape(m.loc.shape) {
                waves(sb, m, 1.0 / scale.max(0.01), &mut items);
            }
        }
        let to = Scale {
            s: scale,
            dx: origin.x,
            dy: origin.y,
        };
        to.items(&items)
    }

    /// The place in the text of the slide shown that a point of the slide is
    /// on.
    pub fn text_under(&mut self, p: Point) -> Option<TextPos> {
        let scene = self.scene(self.current())?;
        let top = scene.shape_at(p, 0.0)?;
        let sb = scene.inside_at(top.id, p, 0.0).unwrap_or(top);
        let q = sb.text_affine().invert()?.apply(p);
        let inside = |r: &Rect| r.contains(q);
        let text = match sb.cells.is_empty() {
            true => sb.text.as_ref()?,
            false => sb.cells.iter().find(|c| inside(&c.frame))?,
        };
        let (para, offset) = text.hit(text.upright(q));
        Some(text.loc?.at(para, offset))
    }
}

/// Text without a language of its own.
fn plain(line: &str) -> ProofText {
    let mut out = ProofText::default();
    out.push_as(line, 0, &CharFormat::default());
    out
}

/// How long the text is that the operations put in.
fn added(ops: &[SlideOp]) -> usize {
    let of = |op: &SlideOp| match op {
        SlideOp::InsertText { text, .. } => text.len(),
        _ => 0,
    };
    ops.iter().map(of).sum()
}

#[cfg(test)]
#[path = "spelling_tests.rs"]
mod tests;
