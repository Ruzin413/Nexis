//! Drop caps: the large first letter of a paragraph. As Word has it, the
//! letter is a paragraph of its own that takes no room; the lines of the
//! next one go around it.

use ed_model::doc::{
    Block, BlockId, CharFormat, CharProp, DropCap, LineSpacing, ParaFormat, ParaProp, Pos,
};
use ed_model::doc_ops::DocOp;
use ed_render::PathCmd;
use ed_text::Shaper;

use super::DocEditor;
use super::core::Core;
use super::edit::Plan;
use super::objects::Float;
use super::objects_wrap::{Sides, Zone};
use super::para::Pages;
use super::runs::{is_complex, style_of, twips};
use super::{Selection, notes::NoteLines};

/// Letters are measured this large, in pixels.
const MEASURED: f32 = 100.0;
/// A letter that ends this little below a line does not push the next one
/// aside, whatever the rounding.
const SLACK: f64 = 2.0;
/// Text beside a cap is in one of this many items after it.
const REACH: usize = 6;

/// Where the first letter of a text ends, with the quotation mark before it.
fn first_letter(text: &str, ends: &[usize]) -> usize {
    let mut from = 0;
    for end in ends.iter().filter(|e| **e > 0) {
        let part = &text[from..*end];
        if part
            .chars()
            .all(|c| c.is_alphanumeric() || is_complex(c, false))
        {
            return *end;
        }
        let opens = |c: char| "\"'“‘«„(¿¡".contains(c);
        if from > 0 || !part.chars().all(opens) {
            return 0;
        }
        from = *end;
    }
    0
}

impl<S: Shaper> Core<S> {
    /// How paragraph `id` is a cap, if it is one with text beside it.
    pub(crate) fn cap_of(&self, id: BlockId) -> Option<DropCap> {
        let p = self.doc.paragraph(id)?;
        p.format.drop_cap.filter(|_| !p.text.is_empty())
    }

    /// Whether item `i` is a cap: another paragraph has to follow it.
    fn cap_at(&self, i: usize) -> Option<DropCap> {
        let cap = self.cap_of(self.items.get(i)?.id)?;
        let next = self.doc.block(self.items.get(i + 1)?.id)?;
        matches!(next, Block::Paragraph(_)).then_some(cap)
    }

    /// Lays out item `i` if it is a cap: beside the next paragraph, without
    /// a height of its own.
    pub(super) fn flow_cap(
        &mut self,
        i: usize,
        y: f64,
        pages: &Pages,
        feet: &[(usize, NoteLines)],
    ) -> Option<f32> {
        let cap = self.cap_at(i)?;
        let id = self.items[i].id;
        let left = self.sheet(i).left;
        let mut l = self.layouts.remove(&id)?;
        l.feet = feet.to_vec();
        l.flow(y, pages);
        self.items[i].foot = l.foot;
        let first = l.lines.first()?;
        let from = f64::from(first.top);
        let tall: f64 = l.lines.iter().map(|l| f64::from(l.height)).sum();
        let text = self.para_text(id);
        let wide = |k: usize| l.line_x(text, k, l.lines[k].end);
        let wide = (0..l.lines.len()).map(wide).fold(0.0, f32::max);
        let top = y + from;
        let zone = (!cap.in_margin).then(|| Zone {
            left,
            right: left + wide + twips(cap.gap),
            top,
            bottom: top + (tall - SLACK).max(1.0),
            sides: Sides::Right,
            outline: None,
            distance: [0.0; 4],
        });
        let page = pages.page_of(top + 1e-3);
        self.layouts.insert(id, l);
        self.floats
            .set_cap(id, y, page, (left, top, wide, tall as f32), zone);
        // Only what sent the letter to the next page.
        Some((from - f64::from(self.layouts[&id].lead())).max(0.0) as f32)
    }

    /// How far right of the column a paragraph starts: a cap in the margin
    /// is left of it.
    pub(crate) fn cap_shift(&self, id: BlockId) -> f32 {
        if !self.floats.has_anchor(id) {
            return 0.0;
        }
        let Some(cap) = self.cap_of(id).filter(|c| c.in_margin) else {
            return 0.0;
        };
        self.floats.cap(id).map_or(0.0, |f| -f.w - twips(cap.gap))
    }

    /// The cap that has a place of the flow in it: x from the page's left.
    pub(crate) fn cap_under(&self, x: f32, y: f64, i: usize) -> Option<BlockId> {
        if self.floats.is_empty() {
            return None;
        }
        (i.saturating_sub(REACH)..=i).rev().find_map(|k| {
            let id = self.items.get(k)?.id;
            let f = self.floats.cap(id)?;
            let x = x - self.cap_shift(id);
            let top = self.item_top(k) + f.y;
            let on = x >= f.x && x < f.x + f.w && y >= top && y < top + f64::from(f.h);
            on.then_some(id)
        })
    }

    /// The first item to paint when item `i` is the first in view: a cap
    /// before it may reach down to it.
    pub(crate) fn before_caps(&self, i: usize) -> usize {
        if self.floats.is_empty() {
            return i;
        }
        let from = i.saturating_sub(REACH);
        (from..i).find(|k| self.cap_at(*k).is_some()).unwrap_or(i)
    }

    /// How high the letters of a font are, for a size of one: `H`, or the
    /// line over `क`.
    fn letter_height(&mut self, format: &CharFormat, para: &ParaFormat, complex: bool) -> f32 {
        let f = self.doc.resolve_char(para, format);
        let eff = self.doc.effective_char(&f);
        let (mut style, _) = style_of(&self.shaper, &mut self.fonts, &eff, complex);
        style.size = MEASURED;
        let sample = if complex { "क" } else { "H" };
        let run = ed_text::StyledRun {
            len: sample.len(),
            style,
        };
        let shaped = self.shaper.shape_runs(sample, &[run]);
        let mut top = 0.0f32;
        for g in &shaped.glyphs {
            for c in self.shaper.outline(g.font, g.id, MEASURED) {
                if let PathCmd::MoveTo(p) | PathCmd::LineTo(p) = c {
                    top = top.max(-p.y - g.y);
                }
            }
        }
        // A font without outlines: what most have.
        if top > 0.0 { top / MEASURED } else { 0.65 }
    }
}

/// A drop cap as the ribbon shows it.
impl<S: Shaper> DocEditor<S> {
    /// The cap of the paragraph the caret is in, or that is the caret's
    /// paragraph, and the paragraph beside it.
    fn cap_here(&self) -> Option<(BlockId, BlockId)> {
        let here = self.core.sel.head.block;
        let i = self
            .core
            .item_of(here)
            .filter(|i| self.core.items[*i].id == here)?;
        let pair = |i: usize| {
            self.core.cap_at(i)?;
            Some((self.core.items[i].id, self.core.items[i + 1].id))
        };
        pair(i).or_else(|| pair(i.checked_sub(1)?))
    }

    pub fn drop_cap(&self) -> Option<DropCap> {
        self.core.cap_of(self.cap_here()?.0)
    }

    /// Whether the paragraph with the caret can have a drop cap.
    pub fn can_drop_cap(&self) -> bool {
        if self.cap_here().is_some() {
            return true;
        }
        let doc = &self.core.doc;
        let here = self.core.sel.head.block;
        let own = |i: usize| self.core.items[i].id == here;
        let Some(p) = doc.paragraph(here) else {
            return false;
        };
        self.core.item_of(here).is_some_and(own)
            && doc.list_of(here).is_none()
            && p.text
                .text
                .starts_with(|c: char| !c.is_whitespace() && c != '\u{FFFC}')
    }

    /// Makes the first letter of the paragraph a drop cap, changes the one
    /// it has, or takes it away.
    pub fn set_drop_cap(&mut self, cap: Option<DropCap>) -> bool {
        if self.drop_cap() == cap || !self.can_drop_cap() {
            return false;
        }
        let pair = self.cap_here();
        let Some(cap) = cap else {
            let Some((letter, body)) = pair else {
                return false;
            };
            let (ops, len) = self.uncapped(letter, body);
            let at = Pos::new(body, len);
            return self.put_step("Drop cap", Plan::at(ops, at));
        };
        let cap = DropCap {
            lines: cap.lines.clamp(1, 10),
            gap: cap.gap.clamp(0, 31_680),
            ..cap
        };
        let mut ops = Vec::new();
        let (letter, body, text) = match pair {
            Some((letter, body)) => (letter, body, self.core.para_text(letter).to_string()),
            None => {
                let letter = self.core.sel.head.block;
                let text = self.core.para_text(letter);
                let end = first_letter(text, &self.core.shaper.graphemes(text));
                if end == 0 {
                    return false;
                }
                let text = text[..end].to_string();
                let body = self.core.doc.new_block_id();
                ops.push(DocOp::Split {
                    at: Pos::new(letter, end),
                    new_id: body,
                    format: None,
                });
                (letter, body, text)
            }
        };
        // The lines beside it, before the letter is taken out of them.
        let beside = if pair.is_some() { body } else { letter };
        let Some((pitch, baseline)) = self.core.layout(beside).and_then(|l| {
            let first = l.lines.first()?;
            Some((first.height, first.baseline))
        }) else {
            return false;
        };
        let doc = &self.core.doc;
        let Some(p) = doc.paragraph(beside) else {
            return false;
        };
        let (format, para) = (
            p.text.format_at(0).cloned().unwrap_or_default(),
            p.format.clone(),
        );
        let eff = doc.effective_char(&doc.resolve_char(&para, &format));
        let complex = text.chars().any(|c| is_complex(c, false));
        let size = twips((if complex { eff.size_cs } else { eff.size }) as i32 * 10);
        let ratio = self.core.letter_height(&format, &para, complex);
        // Its top is the top of the letters in the first line, and it stands
        // on the last line.
        let down = pitch * f32::from(cap.lines - 1);
        let new = size + down / ratio;
        let line = (pitch * f32::from(cap.lines) * 15.0).floor() as i32;
        let raise = line as f32 / 15.0 * 0.8 - (down + baseline);
        let half = |px: f32| (px * 1.5).round() as i32;
        let new = Some(half(new).clamp(2, 3276) as u32);
        ops.push(DocOp::FormatText {
            at: Pos::new(letter, 0),
            len: text.len(),
            props: vec![
                CharProp::Size(new),
                CharProp::SizeCs(new),
                CharProp::Raise(Some(half(raise)).filter(|r| *r != 0)),
            ],
        });
        ops.push(DocOp::FormatParagraph {
            block: letter,
            props: vec![
                ParaProp::DropCap(Some(cap)),
                ParaProp::KeepNext(Some(true)),
                ParaProp::SpaceAfter(Some(0)),
                ParaProp::LineSpacing(Some(LineSpacing::Exact(line.max(20)))),
                ParaProp::IndentFirst(Some(0)),
            ],
        });
        // The caret stays with the text it was in.
        let old = self.core.sel;
        let moved = |p: Pos| match pair.is_none() && p.block == letter && p.offset >= text.len() {
            true => Pos::new(body, p.offset - text.len()),
            false => p,
        };
        let after = Selection {
            anchor: moved(old.anchor),
            head: moved(old.head),
        };
        self.put_step("Drop cap", Plan::new(ops, after))
    }

    /// The letter goes back into its paragraph. Also says how long it is.
    fn uncapped(&self, letter: BlockId, body: BlockId) -> (Vec<DocOp>, usize) {
        let doc = &self.core.doc;
        let Some(cap) = doc.paragraph(letter) else {
            return (Vec::new(), 0);
        };
        let beside = doc.paragraph(body);
        let like = beside.and_then(|p| p.text.format_at(0).cloned());
        let like = like.unwrap_or_default();
        let mut text = cap.text.clone();
        for s in &mut text.spans {
            s.format = CharFormat {
                size: like.size,
                size_cs: like.size_cs,
                raise: like.raise,
                origin: like.origin.clone(),
                ..s.format.clone()
            };
            // What the letter was read from belongs to its big size.
            if s.format != like {
                s.format.origin = None;
            }
        }
        text.normalize();
        let len = text.len();
        let ops = vec![
            DocOp::InsertText {
                at: Pos::new(body, 0),
                text,
            },
            DocOp::DeleteBlocks {
                first: letter,
                count: 1,
            },
        ];
        (ops, len)
    }
}

impl super::objects::Floats {
    /// A cap where it is: x from the page's left, absolute top, width and
    /// height.
    fn set_cap(
        &mut self,
        id: BlockId,
        y: f64,
        page: usize,
        (x, top, w, h): (f32, f64, f32, f32),
        zone: Option<Zone>,
    ) {
        let float = Float::cap(id, page, (x, top - y, w, h), zone);
        self.set(id, y, vec![float]);
    }
}

#[cfg(test)]
mod tests {
    use ed_text::TextShaper;

    use super::*;

    const T: &str = "The quick brown fox jumps over the lazy dog while seven wizards mix a potion of blue ink and silver dust near the old stone bridge. ";

    fn editor(text: &str) -> DocEditor<TextShaper> {
        let mut e = DocEditor::new(TextShaper::bundled().unwrap(), ed_docx::blank());
        e.set_viewport(1000.0);
        e.type_text(text);
        e.move_cursor(crate::Motion::DocStart, false);
        e
    }

    const CAP: DropCap = DropCap {
        in_margin: false,
        lines: 3,
        gap: 0,
    };

    #[test]
    fn three_lines_go_around_the_letter() {
        let mut e = editor(&T.repeat(4));
        let before = e.doc().clone();
        e.lay_out_all();
        let whole = e.core.layouts[&before.body()[0]].lines.len();
        assert!(e.set_drop_cap(Some(CAP)));
        assert_eq!(e.drop_cap(), Some(CAP));
        e.lay_out_all();
        let [cap, body] = e.doc().body()[..] else {
            panic!()
        };
        assert_eq!(e.core.para_text(cap), "T");
        let l = &e.core.layouts[&body];
        let starts: Vec<bool> = l.lines.iter().take(5).map(|l| l.left > 10.0).collect();
        assert_eq!(starts, [true, true, true, false, false]);
        assert!(l.lines.len() <= whole + 1);
        // The first line is where it was, and the letter stands on the
        // third: at most half a point off.
        let top = |b| e.core.item_top(e.core.item_of(b).unwrap());
        assert_eq!(top(cap), top(body));
        let third = f64::from(l.lines[2].top + l.lines[2].baseline);
        let c = &e.core.layouts[&cap];
        let raise = c.paints[0].raise;
        let stands = f64::from(c.lines[0].top + c.lines[0].baseline - raise);
        assert!((third - stands).abs() < 0.7, "{third} {stands}");

        // Clicks find the letter and the text beside it.
        let x = e.core.sheet(0).left + 5.0;
        let y = top(body) + 20.0;
        assert_eq!(e.core.hit(x, y).0.block, cap);
        assert_eq!(e.core.hit(x + 200.0, y).0.block, body);

        assert!(e.set_drop_cap(None));
        assert_eq!(e.doc().body().len(), 1);
        assert_eq!(e.core.para_text(e.doc().body()[0]), T.repeat(4));
        assert!(e.undo() && e.undo());
        assert_eq!(e.doc().body(), before.body());
    }

    #[test]
    fn a_letter_in_the_margin_leaves_the_lines_alone() {
        let mut e = editor(&"नेपाल एक सुन्दर देश हो। ".repeat(12));
        let cap = DropCap {
            in_margin: true,
            lines: 2,
            ..CAP
        };
        assert!(e.set_drop_cap(Some(cap)));
        e.lay_out_all();
        let [letter, body] = e.doc().body()[..] else {
            panic!()
        };
        assert_eq!(e.core.para_text(letter), "ने");
        assert!(e.core.layouts[&body].lines.iter().all(|l| l.left < 1.0));
        assert!(e.core.cap_shift(letter) < -10.0);
    }

    #[test]
    fn without_the_cap_the_letter_is_like_the_others_again() {
        use ed_model::history::Document;
        let mut doc = ed_docx::blank();
        let block = doc.body()[0];
        let read = CharFormat {
            origin: Some("<w:rPr/>".into()),
            ..Default::default()
        };
        let text = ed_model::doc::RichText::plain("Words from a file", read);
        doc.apply(&DocOp::InsertText {
            at: Pos::new(block, 0),
            text,
        })
        .unwrap();
        let mut e = DocEditor::new(TextShaper::bundled().unwrap(), doc);
        e.set_viewport(1000.0);
        assert!(e.set_drop_cap(Some(CAP)));
        assert!(e.set_drop_cap(None));
        let p = e.doc().paragraph(e.doc().body()[0]).unwrap();
        assert_eq!(p.text.spans.len(), 1);
        assert_eq!(p.text.text, "Words from a file");
    }

    #[test]
    fn what_is_no_letter_makes_no_cap() {
        for (text, letter) in [
            ("“Hello” he said", "“H"),
            ("9 lives", "9"),
            ("- no", ""),
            (" x", ""),
        ] {
            let mut e = editor(text);
            assert_eq!(e.set_drop_cap(Some(CAP)), !letter.is_empty(), "{text}");
            if !letter.is_empty() {
                assert_eq!(e.core.para_text(e.doc().body()[0]), letter);
            }
        }
    }
}
