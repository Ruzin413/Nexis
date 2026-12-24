//! Typing in a shape or a table cell: the caret and selection, deleting,
//! new paragraphs, moving by character, word and line, the clipboard, the
//! input method's UTF-16 positions, and character and paragraph formatting.
//!
//! Cursor stops, line positions and hit tests come from the Word editor's
//! paragraph layout, through the slide's laid-out [`TextBox`]. Every change
//! is a [`SlideOp`] on the shared undo history.

use std::ops::Range;

use ed_editor::Motion;
use ed_editor::rich::text::is_devanagari;
use ed_model::doc::{Align, CharFormat, CharProp, Color, FontRef, Inline, RichText, Underline};
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    Bullet, SlideError, SlideField, SlidePara, SlideParaFormat, SlideParaProp, TextBody, TextLoc,
    TextPos, slide_char,
};
use ed_render::{Affine, Color as DrawColor, Item, Point, Rect, Scale};
use ed_text::Shaper;

use crate::editor::{SlideEditor, View};
use crate::headers::one_object;
use crate::shapes::NewShape;
use crate::text::TextBox;

/// Undo merge keys: consecutive edits with one key join one step.
pub(crate) const TYPING: u64 = 1;
pub(crate) const BACKSPACE: u64 = 2;
pub(crate) const DELETE: u64 = 3;
const PASTE: u64 = 6;

pub(crate) const SELECTION: DrawColor = DrawColor(0x3C78D866);
const CARET: DrawColor = DrawColor(0x000000FF);

/// Text copied in Nexis with its formatting, one piece per paragraph.
#[derive(Clone, Debug, PartialEq)]
pub struct TextClip {
    pub text: String,
    pub paras: Vec<SlidePara>,
}

/// Formatting at the caret, for the ribbon.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextState {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub align: Option<Align>,
    pub bullets: bool,
    pub numbers: bool,
    /// Points.
    pub size: Option<f32>,
    pub font: Option<String>,
    pub color: Option<u32>,
}

fn order(a: TextPos, b: TextPos) -> (TextPos, TextPos) {
    if (a.para, a.offset) <= (b.para, b.offset) {
        (a, b)
    } else {
        (b, a)
    }
}

fn len16(s: &str) -> usize {
    s.encode_utf16().count()
}

/// The byte offset of UTF-16 offset `u` in `s`, on a char boundary.
fn byte_of_utf16(s: &str, u: usize) -> usize {
    let mut n = 0;
    for (i, c) in s.char_indices() {
        if n >= u {
            return i;
        }
        n += c.len_utf16();
    }
    s.len()
}

/// Text a slide can hold: line ends made paragraphs, nothing it cannot.
fn clean(text: &str) -> String {
    ed_model::doc::clean_text(text)
        .chars()
        .filter(|c| slide_char(*c) || *c == '\n')
        .collect()
}

impl<S: Shaper> SlideEditor<S> {
    /// Where text is being edited.
    pub fn editing_text(&self) -> Option<TextLoc> {
        self.deck.view.text.map(|(a, _)| a.loc)
    }

    /// Anchor and head of the text selection.
    pub fn text_selection(&self) -> Option<(TextPos, TextPos)> {
        self.deck.view.text
    }

    fn ordered_text(&self) -> Option<(TextPos, TextPos)> {
        self.deck.view.text.map(|(a, h)| order(a, h))
    }

    pub(crate) fn para_text(&self, loc: TextLoc, para: usize) -> &str {
        self.deck
            .pres
            .paragraph(loc, para)
            .map_or("", |p| p.text.text.as_str())
    }

    fn para_count(&self, loc: TextLoc) -> usize {
        self.deck
            .pres
            .text(loc)
            .map_or(1, |t| t.paragraphs.len().max(1))
    }

    /// The laid-out text at `loc`, from the current slide's scene.
    pub fn text_box(&mut self, loc: TextLoc) -> Option<TextBox> {
        let index = self.deck.pres.slide_index(loc.slide)?;
        let scene = self.scene(index)?;
        scene.shape(loc.shape)?.text_at(loc).cloned()
    }

    /// Starts editing the text at `loc` with the caret at `at`.
    pub fn edit_text_at(&mut self, at: TextPos) {
        let at = self.valid_pos(at);
        self.deck.view = View {
            slide: Some(at.loc.slide),
            shapes: vec![at.loc.shape],
            text: Some((at, at)),
            cells: None,
        };
        self.reset_typing();
    }

    /// Stops editing text; the shape stays selected.
    pub fn end_text(&mut self) {
        if let Some((a, _)) = self.deck.view.text.take() {
            self.deck.view.shapes = vec![a.loc.shape];
        }
        self.reset_typing();
    }

    pub(crate) fn reset_typing(&mut self) {
        self.composition = None;
        self.pending.clear();
        self.goal_x = None;
        self.history.end_merge();
    }

    /// `at` moved onto a paragraph and character boundary that exist.
    fn valid_pos(&self, at: TextPos) -> TextPos {
        let n = self.para_count(at.loc);
        let para = at.para.min(n - 1);
        let text = self.para_text(at.loc, para);
        let mut offset = at.offset.min(text.len());
        while !text.is_char_boundary(offset) {
            offset -= 1;
        }
        at.loc.at(para, offset)
    }

    fn set_text_selection(&mut self, anchor: TextPos, head: TextPos) {
        self.deck.view.text = Some((self.valid_pos(anchor), self.valid_pos(head)));
        self.composition = None;
    }

    /// Places the caret at `p`, slide pixels in the text's unturned frame;
    /// `extend` moves only the head.
    pub fn click_text(&mut self, loc: TextLoc, p: Point, extend: bool) {
        let Some(tb) = self.text_box(loc) else {
            self.edit_text_at(loc.at(0, 0));
            return;
        };
        let (para, offset) = tb.hit(tb.upright(p));
        let head = loc.at(para, offset);
        match self.deck.view.text {
            Some((anchor, _)) if extend && anchor.loc == loc => {
                self.set_text_selection(anchor, head)
            }
            Some((a, _)) if a.loc == loc => self.set_text_selection(head, head),
            _ => self.edit_text_at(head),
        }
        self.goal_x = None;
        self.history.end_merge();
    }

    /// Selects the word at `p`.
    pub fn select_word_at(&mut self, loc: TextLoc, p: Point) {
        self.click_text(loc, p, false);
        let Some((_, h)) = self.deck.view.text else {
            return;
        };
        let text = self.para_text(loc, h.para).to_string();
        let r = self.renderer.shaper().word_at(&text, h.offset);
        self.set_text_selection(loc.at(h.para, r.start), loc.at(h.para, r.end));
    }

    /// Selects all the text being edited.
    pub fn select_all_text(&mut self) {
        let Some(loc) = self.editing_text() else {
            return;
        };
        let last = self.para_count(loc) - 1;
        let end = self.para_text(loc, last).len();
        self.set_text_selection(loc.at(0, 0), loc.at(last, end));
    }

    pub fn selected_text(&self) -> String {
        let Some((a, b)) = self.ordered_text() else {
            return String::new();
        };
        let mut out = String::new();
        for p in a.para..=b.para {
            let t = self.para_text(a.loc, p);
            let s = if p == a.para { a.offset } else { 0 };
            let e = if p == b.para { b.offset } else { t.len() };
            out.push_str(t.get(s..e).unwrap_or(""));
            if p != b.para {
                out.push('\n');
            }
        }
        out
    }

    // ---- Motion ----

    /// Moves the caret; `extend` keeps the anchor.
    pub fn move_caret(&mut self, m: Motion, extend: bool) {
        let Some((anchor, head)) = self.deck.view.text else {
            return;
        };
        let (a, b) = order(anchor, head);
        if !extend && a != b && matches!(m, Motion::Left | Motion::Right) {
            let to = if m == Motion::Left { a } else { b };
            self.set_text_selection(to, to);
            self.goal_x = None;
            self.history.end_merge();
            return;
        }
        let tb = self.text_box(head.loc);
        if !extend
            && head.loc.cell.is_some()
            && self.at_edge(tb.as_ref(), head, m)
            && self.leave_cell(m)
        {
            return;
        }
        let to = self.motion_target(tb.as_ref(), head, m);
        if !matches!(m, Motion::Up | Motion::Down) {
            self.goal_x = None;
        }
        let anchor = if extend { anchor } else { to };
        self.set_text_selection(anchor, to);
        self.history.end_merge();
    }

    /// Whether an arrow key has nowhere left to go in this text.
    fn at_edge(&self, tb: Option<&TextBox>, at: TextPos, m: Motion) -> bool {
        let last = at.para + 1 == self.para_count(at.loc);
        let line = |tb: &TextBox| {
            let l = &tb.paras.get(at.para)?.layout;
            Some((l.line_index(at.offset, false), l.lines.len()))
        };
        match m {
            Motion::Left => at.para == 0 && at.offset == 0,
            Motion::Right => last && at.offset == self.para_text(at.loc, at.para).len(),
            Motion::Up => at.para == 0 && tb.and_then(line).is_some_and(|(k, _)| k == 0),
            Motion::Down => last && tb.and_then(line).is_some_and(|(k, n)| k + 1 >= n),
            _ => false,
        }
    }

    /// An arrow key at the edge of a cell goes on into the next one.
    fn leave_cell(&mut self, m: Motion) -> bool {
        let (down, right) = match m {
            Motion::Up => (-1, 0),
            Motion::Down => (1, 0),
            Motion::Left => (0, -1),
            Motion::Right => (0, 1),
            _ => return false,
        };
        let Some(loc) = self.neighbour_cell(down, right) else {
            return false;
        };
        let at = if down < 0 || right < 0 {
            let last = self.para_count(loc) - 1;
            loc.at(last, self.para_text(loc, last).len())
        } else {
            loc.at(0, 0)
        };
        self.edit_text_at(at);
        true
    }

    fn motion_target(&mut self, tb: Option<&TextBox>, at: TextPos, m: Motion) -> TextPos {
        let loc = at.loc;
        let text = self.para_text(loc, at.para).to_string();
        let last = self.para_count(loc) - 1;
        let layout = tb.and_then(|t| t.paras.get(at.para)).map(|p| &p.layout);
        match m {
            Motion::Left => {
                if at.offset > 0 {
                    let prev = layout
                        .map_or_else(|| prev_char(&text, at.offset), |l| l.prev_stop(at.offset));
                    loc.at(at.para, prev)
                } else if at.para > 0 {
                    loc.at(at.para - 1, self.para_text(loc, at.para - 1).len())
                } else {
                    at
                }
            }
            Motion::Right => {
                if at.offset < text.len() {
                    let next = layout
                        .map_or_else(|| next_char(&text, at.offset), |l| l.next_stop(at.offset));
                    loc.at(at.para, next)
                } else if at.para < last {
                    loc.at(at.para + 1, 0)
                } else {
                    at
                }
            }
            Motion::WordLeft => {
                if at.offset == 0 {
                    return self.motion_target(tb, at, Motion::Left);
                }
                loc.at(at.para, word_left(&text, at.offset))
            }
            Motion::WordRight => {
                if at.offset >= text.len() {
                    return self.motion_target(tb, at, Motion::Right);
                }
                loc.at(at.para, word_right(&text, at.offset))
            }
            Motion::LineStart | Motion::LineEnd => {
                let Some(l) = layout else {
                    return loc.at(
                        at.para,
                        if m == Motion::LineStart {
                            0
                        } else {
                            text.len()
                        },
                    );
                };
                let k = l.line_index(at.offset, false);
                if m == Motion::LineStart {
                    loc.at(at.para, l.lines[k].start)
                } else {
                    loc.at(at.para, l.line_end_stop(&text, k))
                }
            }
            Motion::DocStart => loc.at(0, 0),
            Motion::DocEnd => loc.at(last, self.para_text(loc, last).len()),
            Motion::Up | Motion::Down => {
                let Some(tb) = tb else {
                    return at;
                };
                let Some(b) = tb.paras.get(at.para) else {
                    return at;
                };
                let k = b.layout.line_index(at.offset, false);
                let x = *self
                    .goal_x
                    .get_or_insert_with(|| b.layout.line_x(&text, k, at.offset) - b.shift(k));
                let (para, line) = if m == Motion::Up {
                    if k > 0 {
                        (at.para, Some(k - 1))
                    } else if at.para > 0 {
                        (at.para - 1, None)
                    } else {
                        return loc.at(0, 0);
                    }
                } else if k + 1 < b.layout.lines.len() {
                    (at.para, Some(k + 1))
                } else if at.para < last {
                    (at.para + 1, Some(0))
                } else {
                    return loc.at(last, text.len());
                };
                let Some(pb) = tb.paras.get(para) else {
                    return at;
                };
                let line = line.unwrap_or(pb.layout.lines.len().saturating_sub(1));
                let (off, _) = pb.layout.hit(&pb.text, line, x + pb.shift(line));
                loc.at(para, off)
            }
        }
    }

    // ---- Changes ----

    /// The format typed text takes at `at`: the character before it, else
    /// the paragraph mark's, with formatting chosen for the next typing.
    fn typing_format(&self, at: TextPos) -> CharFormat {
        let mut f = match self.deck.pres.paragraph(at.loc, at.para) {
            Some(p) if p.text.is_empty() => p.end.clone(),
            Some(p) => p
                .text
                .format_at(at.offset.saturating_sub(1))
                .cloned()
                .unwrap_or_default(),
            None => CharFormat::default(),
        };
        f.origin = None;
        // Typing inside a link stays in it; typing after it does not.
        let next = self
            .deck
            .pres
            .paragraph(at.loc, at.para)
            .filter(|p| at.offset > 0 && at.offset < p.text.len())
            .and_then(|p| p.text.format_at(at.offset));
        if next.is_none_or(|n| n.link != f.link) {
            f.link = None;
        }
        for prop in &self.pending {
            f.apply(prop);
        }
        f
    }

    /// Operations deleting `a..b` (in order), leaving the caret at `a`.
    fn delete_ops(&self, a: TextPos, b: TextPos) -> Vec<SlideOp> {
        let loc = a.loc;
        let mut ops = Vec::new();
        if a.para == b.para {
            if b.offset > a.offset {
                ops.push(SlideOp::DeleteText {
                    at: a,
                    len: b.offset - a.offset,
                });
            }
            return ops;
        }
        if b.offset > 0 {
            ops.push(SlideOp::DeleteText {
                at: loc.at(b.para, 0),
                len: b.offset,
            });
        }
        for p in (a.para + 1..b.para).rev() {
            let len = self.para_text(loc, p).len();
            if len > 0 {
                ops.push(SlideOp::DeleteText {
                    at: loc.at(p, 0),
                    len,
                });
            }
            ops.push(SlideOp::JoinParagraph { loc, para: p - 1 });
        }
        let first_len = self.para_text(loc, a.para).len();
        if first_len > a.offset {
            ops.push(SlideOp::DeleteText {
                at: a,
                len: first_len - a.offset,
            });
        }
        ops.push(SlideOp::JoinParagraph { loc, para: a.para });
        ops
    }

    /// Gives a shape without a text body an empty one before text is
    /// inserted into it.
    fn ensure_text(&self, loc: TextLoc, ops: &mut Vec<SlideOp>) {
        if self.deck.pres.text(loc).is_none() {
            ops.push(SlideOp::SetText {
                loc,
                body: Some(Box::new(TextBody::default())),
            });
        }
    }

    /// Operations replacing `a..b` with `text` (paragraphs split at line
    /// ends), and where the caret ends.
    fn replace_ops(&self, a: TextPos, b: TextPos, text: &str) -> (Vec<SlideOp>, TextPos) {
        let format = self.typing_format(a);
        let mut ops = Vec::new();
        self.ensure_text(a.loc, &mut ops);
        ops.extend(self.delete_ops(a, b));
        let mut caret = a;
        for (i, piece) in text.split('\n').enumerate() {
            if i > 0 {
                ops.push(SlideOp::SplitParagraph {
                    at: caret,
                    format: None,
                });
                caret = a.loc.at(caret.para + 1, 0);
            }
            if !piece.is_empty() {
                ops.push(SlideOp::InsertText {
                    at: caret,
                    text: RichText::plain(piece, format.clone()),
                });
                caret.offset += piece.len();
            }
        }
        (ops, caret)
    }

    fn apply_text(
        &mut self,
        label: &str,
        merge: Option<u64>,
        ops: Vec<SlideOp>,
        anchor: TextPos,
        head: TextPos,
    ) -> Result<(), SlideError> {
        if ops.is_empty() {
            self.set_text_selection(anchor, head);
            return Ok(());
        }
        let r = self.edit(label, merge, ops, move |_, v| View {
            text: Some((anchor, head)),
            shapes: vec![anchor.loc.shape],
            ..v.clone()
        });
        if r.is_ok() {
            self.goal_x = None;
        }
        r
    }

    /// Types `text` over the selection.
    pub fn type_text(&mut self, text: &str) -> Result<(), SlideError> {
        let Some((a, b)) = self.ordered_text() else {
            return Ok(());
        };
        if a != b && self.composition.is_none() {
            self.history.end_merge();
        }
        let text = clean(text);
        let (ops, caret) = self.replace_ops(a, b, &text);
        let merge = (!text.contains('\n')).then_some(TYPING);
        let r = self.apply_text("Typing", merge, ops, caret, caret);
        self.pending.clear();
        self.composition = None;
        r
    }

    /// Puts an object such as a field over the selection.
    pub(crate) fn insert_inline(&mut self, label: &str, o: Inline) -> Result<(), SlideError> {
        let Some((a, b)) = self.ordered_text() else {
            return Ok(());
        };
        self.history.end_merge();
        let (mut ops, mut caret) = self.replace_ops(a, b, "");
        let mut format = self.typing_format(a);
        if let Inline::Opaque(o) = &o
            && let Some(field) = SlideField::of(o)
        {
            format.language = Some(field.language().into());
        }
        let text = one_object(o, format);
        let len = text.len();
        ops.push(SlideOp::InsertText { at: caret, text });
        caret.offset += len;
        let r = self.apply_text(label, None, ops, caret, caret);
        self.pending.clear();
        self.composition = None;
        r
    }

    /// Pastes or inserts text as its own undo step; a clip copied in Nexis
    /// keeps its formatting.
    pub fn paste_text(&mut self, text: &str, clip: Option<&TextClip>) -> Result<(), SlideError> {
        let Some((a, b)) = self.ordered_text() else {
            return Ok(());
        };
        self.history.end_merge();
        let Some(clip) = clip.filter(|c| !c.paras.is_empty()) else {
            let text = clean(text);
            let (ops, caret) = self.replace_ops(a, b, &text);
            let r = self.apply_text("Paste", None, ops, caret, caret);
            self.pending.clear();
            self.composition = None;
            return r;
        };
        let mut ops = Vec::new();
        self.ensure_text(a.loc, &mut ops);
        ops.extend(self.delete_ops(a, b));
        let mut caret = a;
        for (i, piece) in clip.paras.iter().enumerate() {
            if i > 0 {
                ops.push(SlideOp::SplitParagraph {
                    at: caret,
                    format: Some(Box::new((piece.format.clone(), piece.end.clone()))),
                });
                caret = a.loc.at(caret.para + 1, 0);
            }
            if !piece.text.is_empty() {
                ops.push(SlideOp::InsertText {
                    at: caret,
                    text: piece.text.clone(),
                });
                caret.offset += piece.text.len();
            }
        }
        let r = self.apply_text("Paste", None, ops, caret, caret);
        self.pending.clear();
        self.composition = None;
        r
    }

    /// Pastes text into a new text box, all in one step.
    pub fn paste_text_box(&mut self, text: &str, rect: Rect) -> Result<(), SlideError> {
        self.insert_shape_with("Paste", Some(PASTE), NewShape::TextBox, rect)?;
        let r = match self.ordered_text() {
            Some((a, b)) => {
                let (ops, caret) = self.replace_ops(a, b, &clean(text));
                self.apply_text("Paste", Some(PASTE), ops, caret, caret)
            }
            None => Ok(()),
        };
        self.history.end_merge();
        r
    }

    /// The selection with its formatting, for copying.
    pub fn copy_text(&self) -> Option<TextClip> {
        let (a, b) = self.ordered_text()?;
        if a == b {
            return None;
        }
        let body = self.deck.pres.text(a.loc)?;
        let mut paras = Vec::new();
        for p in a.para..=b.para {
            let para = body.paragraphs.get(p)?;
            let s = if p == a.para { a.offset } else { 0 };
            let e = if p == b.para {
                b.offset
            } else {
                para.text.len()
            };
            paras.push(SlidePara {
                text: para.text.slice(s..e),
                format: SlideParaFormat {
                    origin: None,
                    ..para.format.clone()
                },
                end: para.end.clone(),
            });
        }
        Some(TextClip {
            text: self.selected_text(),
            paras,
        })
    }

    /// Deletes the selection.
    pub fn delete_text_selection(&mut self, label: &str) -> Result<(), SlideError> {
        let Some((a, b)) = self.ordered_text() else {
            return Ok(());
        };
        self.history.end_merge();
        let ops = self.delete_ops(a, b);
        self.apply_text(label, None, ops, a, a)
    }

    pub fn backspace(&mut self) -> Result<(), SlideError> {
        let Some((a, b)) = self.ordered_text() else {
            return Ok(());
        };
        if a != b {
            return self.delete_text_selection("Delete");
        }
        let loc = a.loc;
        if a.offset > 0 {
            let text = self.para_text(loc, a.para).to_string();
            let tb = self.text_box(loc);
            let prev = tb.as_ref().and_then(|t| t.paras.get(a.para)).map_or_else(
                || prev_char(&text, a.offset),
                |p| p.layout.prev_stop(a.offset),
            );
            let cluster = &text[prev..a.offset];
            // In Devanagari, Backspace takes back the last sign typed, as
            // on the Word page.
            let from = match cluster.chars().next_back() {
                Some(last)
                    if cluster.chars().nth(1).is_some() && cluster.chars().any(is_devanagari) =>
                {
                    a.offset - last.len_utf8()
                }
                _ => prev,
            };
            let at = loc.at(a.para, from);
            let ops = vec![SlideOp::DeleteText {
                at,
                len: a.offset - from,
            }];
            return self.apply_text("Delete", Some(BACKSPACE), ops, at, at);
        }
        if a.para == 0 {
            return Ok(());
        }
        let prev = a.para - 1;
        let at = loc.at(prev, self.para_text(loc, prev).len());
        self.history.end_merge();
        let ops = vec![SlideOp::JoinParagraph { loc, para: prev }];
        self.apply_text("Delete", None, ops, at, at)
    }

    pub fn delete_forward(&mut self) -> Result<(), SlideError> {
        let Some((a, b)) = self.ordered_text() else {
            return Ok(());
        };
        if a != b {
            return self.delete_text_selection("Delete");
        }
        let loc = a.loc;
        let text = self.para_text(loc, a.para).to_string();
        if a.offset < text.len() {
            let tb = self.text_box(loc);
            let next = tb.as_ref().and_then(|t| t.paras.get(a.para)).map_or_else(
                || next_char(&text, a.offset),
                |p| p.layout.next_stop(a.offset),
            );
            let ops = vec![SlideOp::DeleteText {
                at: a,
                len: next - a.offset,
            }];
            return self.apply_text("Delete", Some(DELETE), ops, a, a);
        }
        if a.para + 1 >= self.para_count(loc) {
            return Ok(());
        }
        self.history.end_merge();
        let ops = vec![SlideOp::JoinParagraph { loc, para: a.para }];
        self.apply_text("Delete", None, ops, a, a)
    }

    /// Enter: a new paragraph with the same formatting.
    pub fn newline(&mut self) -> Result<(), SlideError> {
        self.history.end_merge();
        let r = self.type_text("\n");
        self.history.end_merge();
        r
    }

    /// Shift+Enter: a line break inside the paragraph.
    pub fn line_break(&mut self) -> Result<(), SlideError> {
        let Some((a, b)) = self.ordered_text() else {
            return Ok(());
        };
        self.history.end_merge();
        let format = self.typing_format(a);
        let mut ops = Vec::new();
        self.ensure_text(a.loc, &mut ops);
        ops.extend(self.delete_ops(a, b));
        ops.push(SlideOp::InsertText {
            at: a,
            text: RichText::plain("\n", format),
        });
        let caret = a.loc.at(a.para, a.offset + 1);
        let r = self.apply_text("Line break", None, ops, caret, caret);
        self.pending.clear();
        self.composition = None;
        r
    }

    /// Tab: a list level deeper at the start of a paragraph or over
    /// several, else a tab character. Shift+Tab: a level higher.
    pub fn tab(&mut self, back: bool) -> Result<(), SlideError> {
        let Some((a, b)) = self.ordered_text() else {
            return Ok(());
        };
        if a.loc.cell.is_some() {
            return self.next_cell(back);
        }
        if a.para != b.para || (a.offset == 0 && a == b) {
            return self.change_level(if back { -1 } else { 1 });
        }
        if back {
            return Ok(());
        }
        self.type_text("\t")
    }

    /// Moves the selected paragraphs `by` list levels.
    pub fn change_level(&mut self, by: i32) -> Result<(), SlideError> {
        let paras = self.target_paragraphs();
        let mut ops = Vec::new();
        for (loc, p) in paras {
            let now = self
                .deck
                .pres
                .para_format(loc, p)
                .map_or(0, |f| f.level as i32);
            let level = (now + by).clamp(0, 8) as u8;
            if level as i32 != now {
                ops.push(SlideOp::FormatParagraph {
                    loc,
                    para: p,
                    props: vec![SlideParaProp::Level(Some(level))],
                });
            }
        }
        self.history.end_merge();
        self.edit_keeping_view(
            if by > 0 {
                "Increase level"
            } else {
                "Decrease level"
            },
            ops,
        )
    }

    pub(crate) fn edit_keeping_view(
        &mut self,
        label: &str,
        ops: Vec<SlideOp>,
    ) -> Result<(), SlideError> {
        self.edit(label, None, ops, |_, v| v.clone())
    }

    // ---- Formatting ----

    /// Paragraphs a paragraph format applies to: those the text selection
    /// touches, else every paragraph of the selected shapes.
    fn target_paragraphs(&self) -> Vec<(TextLoc, usize)> {
        if let Some((a, b)) = self.ordered_text() {
            return (a.para..=b.para).map(|p| (a.loc, p)).collect();
        }
        self.selected_bodies()
            .into_iter()
            .flat_map(|loc| (0..self.para_count(loc)).map(move |p| (loc, p)))
            .collect()
    }

    /// Text bodies of the selected shapes.
    fn selected_bodies(&self) -> Vec<TextLoc> {
        self.bodies()
    }

    /// Changes character formatting: of the selection, of the word at the
    /// caret, of the next typing, or of all the text of the selected shapes.
    pub fn format_chars(&mut self, label: &str, props: Vec<CharProp>) -> Result<(), SlideError> {
        let Some((a, b)) = self.ordered_text() else {
            let mut ops = Vec::new();
            for loc in self.selected_bodies() {
                for p in 0..self.para_count(loc) {
                    ops.extend(self.format_range_ops(loc, p, 0, usize::MAX, &props));
                }
            }
            self.history.end_merge();
            return self.edit_keeping_view(label, ops);
        };
        if a == b {
            let text = self.para_text(a.loc, a.para).to_string();
            let w = self.renderer.shaper().word_at(&text, a.offset);
            let inside = w.start < a.offset
                && a.offset < w.end
                && text[w.clone()].chars().all(|c| !c.is_whitespace());
            if inside {
                let ops = self.format_range_ops(a.loc, a.para, w.start, w.end, &props);
                self.history.end_merge();
                return self.edit_keeping_view(label, ops);
            }
            self.pending.extend(props.iter().cloned());
            if text.is_empty() {
                let ops = self.format_range_ops(a.loc, a.para, 0, 0, &props);
                self.history.end_merge();
                let pending = std::mem::take(&mut self.pending);
                let r = self.edit_keeping_view(label, ops);
                self.pending = pending;
                return r;
            }
            return Ok(());
        }
        let mut ops = Vec::new();
        for p in a.para..=b.para {
            let s = if p == a.para { a.offset } else { 0 };
            let e = if p == b.para { b.offset } else { usize::MAX };
            ops.extend(self.format_range_ops(a.loc, p, s, e, &props));
        }
        self.history.end_merge();
        self.edit_keeping_view(label, ops)
    }

    /// Formats `s..e` of a paragraph (to its end for `usize::MAX`, then
    /// also its mark).
    fn format_range_ops(
        &self,
        loc: TextLoc,
        para: usize,
        s: usize,
        e: usize,
        props: &[CharProp],
    ) -> Vec<SlideOp> {
        let mut ops = Vec::new();
        let Some(p) = self.deck.pres.paragraph(loc, para) else {
            return ops;
        };
        let len = p.text.len();
        let e = e.min(len);
        if e > s {
            ops.push(SlideOp::FormatText {
                at: loc.at(para, s),
                len: e - s,
                props: props.to_vec(),
            });
        }
        if e == len {
            let mut end = p.end.clone();
            for prop in props {
                end.apply(prop);
            }
            if end != p.end {
                ops.push(SlideOp::SetParaEnd { loc, para, end });
            }
        }
        ops
    }

    /// Changes paragraph formatting of the selected paragraphs.
    pub fn format_paragraphs(
        &mut self,
        label: &str,
        props: Vec<SlideParaProp>,
    ) -> Result<(), SlideError> {
        let ops: Vec<SlideOp> = self
            .target_paragraphs()
            .into_iter()
            .map(|(loc, para)| SlideOp::FormatParagraph {
                loc,
                para,
                props: props.clone(),
            })
            .collect();
        self.history.end_merge();
        self.edit_keeping_view(label, ops)
    }

    /// The formatting the selection starts with.
    pub fn text_state(&self) -> TextState {
        let at = match self.ordered_text() {
            Some((a, _)) => Some(a),
            None => self.selected_bodies().first().map(|loc| loc.at(0, 0)),
        };
        let Some(at) = at else {
            return TextState::default();
        };
        let pres = &self.deck.pres;
        let mut state = TextState::default();
        if let Ok(c) = pres.char_format(at) {
            let mut c = c;
            // Formatting chosen for the next typing shows at once.
            if self.deck.view.text.is_some_and(|(x, y)| x == y) && !self.pending.is_empty() {
                let mut f = pres.resolve_char(
                    at.loc,
                    pres.paragraph(at.loc, at.para)
                        .and_then(|p| p.format.level)
                        .unwrap_or(0),
                    &self.typing_format(at),
                );
                f.origin = None;
                c = pres.effective_char(at.loc.slide, &f);
            }
            state.bold = c.bold;
            state.italic = c.italic;
            state.underline = c.underline != Underline::None;
            state.strike = c.strike;
            state.size = Some(c.size as f32 / 2.0);
            let is_caret = self.deck.view.text.is_some_and(|(x, y)| x == y);
            state.font = Some(if self.is_in_nepali(at, is_caret) {
                c.font_cs
            } else {
                c.font
            });
            state.color = c.color;
        }
        if let Ok(p) = pres.para_format(at.loc, at.para) {
            state.align = Some(p.align);
            state.bullets = matches!(p.bullet, Some(Bullet::Char(_)) | Some(Bullet::Other(_)));
            state.numbers = matches!(p.bullet, Some(Bullet::AutoNumber { .. }));
        }
        state
    }

    pub fn toggle_bold(&mut self) -> Result<(), SlideError> {
        let on = !self.text_state().bold;
        self.format_chars("Bold", vec![CharProp::Bold(Some(on))])
    }

    pub fn toggle_italic(&mut self) -> Result<(), SlideError> {
        let on = !self.text_state().italic;
        self.format_chars("Italic", vec![CharProp::Italic(Some(on))])
    }

    pub fn toggle_underline(&mut self) -> Result<(), SlideError> {
        let u = if self.text_state().underline {
            Underline::None
        } else {
            Underline::Single
        };
        self.format_chars("Underline", vec![CharProp::Underline(Some(u))])
    }

    pub fn toggle_strike(&mut self) -> Result<(), SlideError> {
        let on = !self.text_state().strike;
        self.format_chars("Strikethrough", vec![CharProp::Strike(Some(on))])
    }

    /// Points; stored in half-points.
    pub fn set_size(&mut self, points: f32) -> Result<(), SlideError> {
        let half = (points * 2.0).round().clamp(2.0, 8000.0) as u32;
        self.format_chars("Font size", vec![CharProp::Size(Some(half))])
    }

    /// PowerPoint shows Nepali letters in the font for complex scripts only.
    /// A font without them leaves them in the one they have.
    pub fn set_font(&mut self, name: &str) -> Result<(), SlideError> {
        let font = Some(FontRef::Name(name.to_string()));
        let mut props = vec![CharProp::Font(font.clone())];
        if self.renderer.has_devanagari(name) {
            props.push(CharProp::FontCs(font));
        }
        self.format_chars("Font", props)
    }

    /// Whether the selection starts in Nepali text, or the caret is in it.
    fn is_in_nepali(&self, at: TextPos, is_caret: bool) -> bool {
        let text = self.para_text(at.loc, at.para);
        let Some((before, after)) = text.split_at_checked(at.offset) else {
            return false;
        };
        let is_letter = |c: &char| c.is_alphabetic() || is_devanagari(*c);
        let letter = if is_caret {
            before.chars().rev().find(is_letter)
        } else {
            None
        };
        let letter = letter.or_else(|| after.chars().find(is_letter));
        letter.is_some_and(is_devanagari)
    }

    /// 0xRRGGBB, or `None` for the colour the style gives.
    pub fn set_color(&mut self, rgb: Option<u32>) -> Result<(), SlideError> {
        self.format_chars("Font colour", vec![CharProp::Color(rgb.map(Color::Rgb))])
    }

    pub fn set_align(&mut self, align: Align) -> Result<(), SlideError> {
        self.format_paragraphs("Align", vec![SlideParaProp::Align(Some(align))])
    }

    /// Bullets on, or off where they are on.
    pub fn toggle_bullets(&mut self) -> Result<(), SlideError> {
        let on = self.text_state().bullets;
        self.set_bullet(if on {
            Bullet::None
        } else {
            Bullet::Char("•".into())
        })
    }

    pub fn toggle_numbers(&mut self) -> Result<(), SlideError> {
        let on = self.text_state().numbers;
        self.set_bullet(if on {
            Bullet::None
        } else {
            Bullet::AutoNumber {
                scheme: "arabicPeriod".into(),
                start: 1,
            }
        })
    }

    fn set_bullet(&mut self, bullet: Bullet) -> Result<(), SlideError> {
        let mut ops = Vec::new();
        for (loc, para) in self.target_paragraphs() {
            let mut props = vec![SlideParaProp::Bullet(Some(bullet.clone()))];
            let f = self.deck.pres.para_format(loc, para).ok();
            // A list item hangs its label left of the text.
            if bullet != Bullet::None && f.as_ref().is_some_and(|f| f.indent >= 0) {
                let margin = f.as_ref().map_or(0, |f| f.margin_left).max(342_900);
                props.push(SlideParaProp::MarginLeft(Some(margin)));
                props.push(SlideParaProp::Indent(Some(-342_900)));
            }
            ops.push(SlideOp::FormatParagraph { loc, para, props });
        }
        self.history.end_merge();
        self.edit_keeping_view("Bullets", ops)
    }

    // ---- Input method positions (UTF-16 over the paragraphs joined by
    // line ends) ----

    fn to_utf16(&self, at: TextPos) -> usize {
        let mut n = 0;
        for p in 0..at.para {
            n += len16(self.para_text(at.loc, p)) + 1;
        }
        let t = self.para_text(at.loc, at.para);
        n + len16(t.get(..at.offset).unwrap_or(t))
    }

    fn pos_at_utf16(&self, loc: TextLoc, mut u: usize) -> TextPos {
        let count = self.para_count(loc);
        for p in 0..count {
            let t = self.para_text(loc, p);
            let l = len16(t);
            if u <= l || p + 1 == count {
                return loc.at(p, byte_of_utf16(t, u));
            }
            u -= l + 1;
        }
        loc.at(0, 0)
    }

    pub fn text_utf16(&self, range: Range<usize>) -> String {
        let Some(loc) = self.editing_text() else {
            return String::new();
        };
        let all: Vec<&str> = (0..self.para_count(loc))
            .map(|p| self.para_text(loc, p))
            .collect();
        let all = all.join("\n");
        let units: Vec<u16> = all.encode_utf16().collect();
        let r = range.start.min(units.len())..range.end.min(units.len());
        String::from_utf16_lossy(&units[r])
    }

    pub fn selection_utf16(&self) -> Option<(Range<usize>, bool)> {
        let (anchor, head) = self.deck.view.text?;
        let (a, b) = order(anchor, head);
        Some((self.to_utf16(a)..self.to_utf16(b), head == a && a != b))
    }

    pub fn composition_utf16(&self) -> Option<Range<usize>> {
        let loc = self.editing_text()?;
        let (p, r) = self.composition.clone()?;
        Some(self.to_utf16(loc.at(p, r.start))..self.to_utf16(loc.at(p, r.end)))
    }

    pub fn replace_utf16(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
    ) -> Result<(), SlideError> {
        let Some(loc) = self.editing_text() else {
            return Ok(());
        };
        if let Some(r) = range {
            let (a, b) = (
                self.pos_at_utf16(loc, r.start),
                self.pos_at_utf16(loc, r.end),
            );
            self.set_text_selection(a, b);
        } else if let Some((p, r)) = self.composition.clone() {
            self.set_text_selection(loc.at(p, r.start), loc.at(p, r.end));
        }
        self.type_text(text)
    }

    /// Text being composed by the input method replaces `range`, the
    /// composition or the selection; it is underlined until done.
    pub fn compose_utf16(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) -> Result<(), SlideError> {
        let Some(loc) = self.editing_text() else {
            return Ok(());
        };
        let composing = self.composition.clone();
        if let Some(r) = range {
            let (a, b) = (
                self.pos_at_utf16(loc, r.start),
                self.pos_at_utf16(loc, r.end),
            );
            self.set_text_selection(a, b);
        } else if let Some((p, r)) = &composing {
            self.set_text_selection(loc.at(*p, r.start), loc.at(*p, r.end));
        }
        let text = clean(text).replace('\n', " ");
        let Some((a, b)) = self.ordered_text() else {
            return Ok(());
        };
        if a != b && composing.is_none() {
            self.history.end_merge();
        }
        let (ops, caret) = self.replace_ops(a, b, &text);
        self.apply_text("Typing", Some(TYPING), ops, caret, caret)?;
        if text.is_empty() {
            self.composition = None;
        } else {
            self.composition = Some((a.para, a.offset..a.offset + text.len()));
            if let Some(s) = selected {
                let byte = |u: usize| a.offset + byte_of_utf16(&text, u);
                let (x, y) = (loc.at(a.para, byte(s.start)), loc.at(a.para, byte(s.end)));
                self.deck.view.text = Some((x, y));
            }
        }
        Ok(())
    }

    pub fn end_composition(&mut self) {
        self.composition = None;
    }

    /// Where `range` is on the slide, slide pixels, for the input
    /// method's window: the box of its first line in the unturned text.
    pub fn bounds_utf16(&mut self, range: Range<usize>) -> Option<Rect> {
        let loc = self.editing_text()?;
        let a = self.pos_at_utf16(loc, range.start);
        let b = self.pos_at_utf16(loc, range.end);
        let tb = self.text_box(loc)?;
        let caret = tb.caret(a.para, a.offset, false)?;
        let end = if b.para == a.para {
            tb.caret(b.para, b.offset, false)
                .map_or(caret.x, |r| r.x)
                .max(caret.x)
        } else {
            caret.x
        };
        let r = Rect::new(caret.x, caret.y, (end - caret.x).max(1.0), caret.h);
        let scene = self.scene(self.deck.pres.slide_index(loc.slide)?)?;
        let turn = scene.shape(loc.shape)?.text_affine().then(&tb.affine());
        Some(turned_bounds(&turn, r))
    }

    /// The UTF-16 offset nearest to `p`, slide pixels.
    pub fn offset_utf16_at(&mut self, p: Point) -> Option<usize> {
        let loc = self.editing_text()?;
        let scene = self.scene(self.deck.pres.slide_index(loc.slide)?)?;
        let sb = scene.shape(loc.shape)?;
        let q = sb.text_affine().invert()?.apply(p);
        let text = sb.text_at(loc)?;
        let (para, off) = text.hit(text.upright(q));
        Some(self.to_utf16(loc.at(para, off)))
    }

    // ---- Drawing ----

    /// The selection, caret and composition underline, drawn over the slide
    /// at `scale` with its top left at `origin`.
    pub fn text_overlay(&mut self, scale: f32, origin: Point, caret: bool) -> Vec<Item> {
        let Some((anchor, head)) = self.deck.view.text else {
            return self.cells_overlay(scale, origin);
        };
        let loc = anchor.loc;
        let Some(index) = self.deck.pres.slide_index(loc.slide) else {
            return Vec::new();
        };
        let Some(scene) = self.scene(index) else {
            return Vec::new();
        };
        let Some(sb) = scene.shape(loc.shape) else {
            return Vec::new();
        };
        let mut items = Vec::new();
        let tb = sb.text_at(loc);
        let (a, b) = order(anchor, head);
        if let Some(tb) = tb {
            if a != b {
                for p in a.para..=b.para {
                    let s = if p == a.para { a.offset } else { 0 };
                    let e = if p == b.para {
                        b.offset
                    } else {
                        self.para_text(loc, p).len()
                    };
                    for r in tb.span_rects(p, s, e, p != b.para) {
                        items.push(Item::Rect {
                            rect: r,
                            color: SELECTION,
                        });
                    }
                }
            } else if caret && let Some(r) = tb.caret(head.para, head.offset, false) {
                items.push(Item::Rect {
                    rect: Rect::new(r.x, r.y, (1.0 / scale).max(0.75), r.h),
                    color: CARET,
                });
            }
            if let Some((p, r)) = &self.composition {
                for rect in tb.span_rects(*p, r.start, r.end, false) {
                    let y = rect.y + rect.h - 1.0;
                    items.push(Item::Line {
                        from: Point::new(rect.x, y),
                        to: Point::new(rect.x + rect.w, y),
                        width: (1.0 / scale).max(0.75),
                        color: CARET,
                    });
                }
            }
        } else if caret {
            // No text yet: the caret at the top left inside the box.
            let f = sb.frame;
            items.push(Item::Rect {
                rect: Rect::new(f.x + 9.6, f.y + 4.8, (1.0 / scale).max(0.75), 24.0),
                color: CARET,
            });
        }
        let items = match tb {
            Some(tb) => tb.turned(items),
            None => items,
        };
        let degrees = sb.text_degrees();
        let turned = degrees.rem_euclid(360.0) != 0.0;
        let items = if turned {
            vec![Item::Rotated {
                center: Point::new(sb.frame.x + sb.frame.w / 2.0, sb.frame.y + sb.frame.h / 2.0),
                degrees,
                flip_h: false,
                flip_v: false,
                items,
            }]
        } else {
            items
        };
        Scale {
            s: scale,
            dx: origin.x,
            dy: origin.y,
        }
        .items(&items)
    }
}

/// The box `r` covers once turned.
fn turned_bounds(turn: &Affine, r: Rect) -> Rect {
    let pts = [
        turn.apply(Point::new(r.x, r.y)),
        turn.apply(Point::new(r.x + r.w, r.y)),
        turn.apply(Point::new(r.x, r.y + r.h)),
        turn.apply(Point::new(r.x + r.w, r.y + r.h)),
    ];
    let x0 = pts.iter().map(|p| p.x).fold(f32::MAX, f32::min);
    let y0 = pts.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    let x1 = pts.iter().map(|p| p.x).fold(f32::MIN, f32::max);
    let y1 = pts.iter().map(|p| p.y).fold(f32::MIN, f32::max);
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

fn prev_char(text: &str, at: usize) -> usize {
    text[..at].char_indices().next_back().map_or(0, |(i, _)| i)
}

fn next_char(text: &str, at: usize) -> usize {
    text[at..].chars().next().map_or(at, |c| at + c.len_utf8())
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || is_devanagari(c) || c == '_'
}

/// The start of the word before `at`, skipping spaces first.
fn word_left(text: &str, at: usize) -> usize {
    let mut i = at;
    let mut chars = text[..at].char_indices().rev().peekable();
    while let Some((j, c)) = chars.peek().copied() {
        if is_word(c) {
            break;
        }
        i = j;
        chars.next();
    }
    for (j, c) in chars {
        if !is_word(c) {
            break;
        }
        i = j;
    }
    i
}

/// The start of the next word after `at`, past the spaces after this one.
fn word_right(text: &str, at: usize) -> usize {
    let mut i = at;
    let mut chars = text[at..]
        .char_indices()
        .map(|(j, c)| (at + j, c))
        .peekable();
    while let Some((j, c)) = chars.peek().copied() {
        if !is_word(c) {
            break;
        }
        i = j + c.len_utf8();
        chars.next();
    }
    for (j, c) in chars {
        if is_word(c) {
            return j;
        }
        i = j + c.len_utf8();
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_found_both_ways() {
        let t = "one  two नमस्ते";
        assert_eq!(word_right(t, 0), 5);
        assert_eq!(word_right(t, 5), 9);
        assert_eq!(word_left(t, t.len()), 9);
        assert_eq!(word_left(t, 9), 5);
        assert_eq!(word_left(t, 3), 0);
    }

    #[test]
    fn utf16_offsets_map_to_bytes() {
        assert_eq!(byte_of_utf16("aनb", 1), 1);
        assert_eq!(byte_of_utf16("aनb", 2), 4);
        assert_eq!(byte_of_utf16("a😀b", 3), 5);
        assert_eq!(byte_of_utf16("ab", 9), 2);
    }
}
