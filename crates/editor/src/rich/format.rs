//! Character and paragraph formatting, styles, lists, and the formatted
//! clipboard.

use ed_model::doc::{
    Align, Block, BlockId, CharFormat, CharProp, Color, FontRef, Fragment, Highlight, LineSpacing,
    ParaFormat, ParaProp, Paragraph, Pos, RichText, Style, StyleKind, Underline, VerticalAlign,
};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::clip::fitting_format;

use super::core::Core;
use super::edit::Plan;
use super::lists::ListKind;
use super::{DocEditor, Selection};

/// Character formatting at the caret or over the whole selection, for the
/// ribbon. A flag is set only when all the selected text has it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CharState {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// Points; `None` when the selection mixes sizes.
    pub size: Option<f32>,
    /// `None` when the selection mixes fonts.
    pub font: Option<String>,
    /// 0xRRGGBB; `None` for automatic.
    pub color: Option<u32>,
    pub highlight: Option<u32>,
    /// Above the line (superscript) or below it (subscript).
    pub raised: Option<bool>,
}

/// Paragraph formatting at the caret, for the ribbon.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParaState {
    pub align: Option<Align>,
    /// The style's id and name.
    pub style: Option<(String, String)>,
    pub bullets: bool,
    pub numbers: bool,
    pub level: u8,
}

/// The styles the ribbon offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleChoice {
    Normal,
    Heading1,
    Heading2,
    Title,
}

impl StyleChoice {
    fn id(self) -> &'static str {
        match self {
            StyleChoice::Normal => "Normal",
            StyleChoice::Heading1 => "Heading1",
            StyleChoice::Heading2 => "Heading2",
            StyleChoice::Title => "Title",
        }
    }

    fn name(self) -> &'static str {
        match self {
            StyleChoice::Normal => "Normal",
            StyleChoice::Heading1 => "heading 1",
            StyleChoice::Heading2 => "heading 2",
            StyleChoice::Title => "Title",
        }
    }

    /// Word's definition, for a document that lacks the style.
    fn definition(self) -> Style {
        let mut s = Style::new(self.id(), self.name(), StyleKind::Paragraph);
        if self != StyleChoice::Normal {
            s.based_on = Some("Normal".into());
            s.next = Some("Normal".into());
        }
        let blue = Color::Rgb(0x2F5496);
        match self {
            StyleChoice::Normal => s.is_default = true,
            StyleChoice::Heading1 => {
                s.para.space_before = Some(240);
                s.para.space_after = Some(0);
                s.chars.size = Some(32);
                s.chars.size_cs = Some(32);
                s.chars.color = Some(blue);
            }
            StyleChoice::Heading2 => {
                s.para.space_before = Some(40);
                s.para.space_after = Some(0);
                s.chars.size = Some(26);
                s.chars.size_cs = Some(26);
                s.chars.color = Some(blue);
            }
            StyleChoice::Title => {
                s.para.space_after = Some(0);
                s.para.line_spacing = Some(LineSpacing::Auto(240));
                s.chars.size = Some(56);
                s.chars.size_cs = Some(56);
            }
        }
        s
    }
}

/// Formatted text copied in Nexis, with its plain text for other programs.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub text: String,
    pub paragraphs: Vec<Paragraph>,
    /// All of it, if there is a table in it.
    pub blocks: Option<Fragment>,
    /// The notes in it are there only for this copy. Others stay behind, for
    /// a note is there once.
    pub own_notes: bool,
}

impl<S: Shaper> Core<S> {
    /// The paragraphs the selection touches, in reading order. One of which
    /// no letter is selected, as it ends before the first, is not among them.
    pub(crate) fn selected_paras(&self) -> Vec<BlockId> {
        let (a, b) = self.ordered();
        let mut out = self.covered_paras(a.block, b.block);
        let untouched = b.offset == 0 && a.block != b.block && !self.para_text(b.block).is_empty();
        if untouched && out.len() > 1 && self.chosen_paras(a.block, b.block).is_none() {
            out.pop();
        }
        out
    }

    /// The paragraphs between two in reading order, or those of the cells
    /// between them when both are in one table.
    pub(crate) fn covered_paras(&self, a: BlockId, b: BlockId) -> Vec<BlockId> {
        match self.chosen_paras(a, b) {
            Some(cells) => cells.into_iter().flatten().collect(),
            None => self.paras_between(a, b),
        }
    }

    /// Operations that change the letters between two positions.
    pub(crate) fn char_ops(&self, a: Pos, b: Pos, props: &[CharProp]) -> Vec<DocOp> {
        let ranges = self.ranges_between(a, b).into_iter();
        let ops = ranges
            .filter(|(_, r)| !r.is_empty())
            .map(|(block, r)| DocOp::FormatText {
                at: Pos::new(block, r.start),
                len: r.len(),
                props: props.to_vec(),
            })
            .collect();
        self.track_formats(ops)
    }

    /// Operations that change whole paragraphs.
    pub(crate) fn para_ops(&self, paras: Vec<BlockId>, props: &[ParaProp]) -> Vec<DocOp> {
        let one = |block| DocOp::FormatParagraph {
            block,
            props: props.to_vec(),
        };
        self.track_formats(paras.into_iter().map(one).collect())
    }

    /// `r` without the places of notes and comments, which are there once.
    pub(super) fn without_anchors(r: &RichText) -> RichText {
        let mut out = r.clone();
        let anchors = r.objects_at().filter(|(_, o)| {
            let number = matches!(o, ed_model::doc::Inline::Opaque(o) if o.kind == ed_model::doc::NOTE_NUMBER);
            o.anchor().is_some() || o.is_marker() || number
        });
        let anchors: Vec<usize> = anchors.map(|a| a.0).collect();
        for at in anchors.into_iter().rev() {
            let end = at + ed_model::doc::OBJECT.len_utf8();
            let rest = out.slice(end..out.len());
            out = out.slice(0..at);
            out.append(rest);
        }
        out
    }

    pub(crate) fn char_state(&self) -> CharState {
        let (a, b) = self.ordered();
        let formats: Vec<CharFormat> = if a == b {
            let mut f = self.typing_format(a);
            if let Some(p) = self.doc.paragraph(a.block) {
                f = self.doc.resolve_char(&p.format, &f);
            }
            vec![f]
        } else {
            let mut v = Vec::new();
            for (k, id) in self
                .covered_paras(a.block, b.block)
                .iter()
                .enumerate()
                .take(2000)
            {
                let Some(p) = self.doc.paragraph(*id) else {
                    continue;
                };
                let s = if *id == a.block { a.offset } else { 0 };
                let e = if *id == b.block {
                    b.offset
                } else {
                    p.text.len()
                };
                let mut at = 0;
                for span in &p.text.spans {
                    let (x, y) = (at, at + span.len);
                    at = y;
                    if y <= s || x >= e {
                        continue;
                    }
                    v.push(self.doc.resolve_char(&p.format, &span.format));
                }
                if v.is_empty() && k == 0 && s == e {
                    v.push(self.doc.resolve_char(&p.format, &CharFormat::default()));
                }
            }
            if v.is_empty() {
                v.push(self.typing_format(a));
            }
            v
        };
        self.state_of(&formats)
    }

    /// What all of these have in common; there is one at least.
    pub(crate) fn state_of(&self, formats: &[CharFormat]) -> CharState {
        let effs: Vec<_> = formats.iter().map(|f| self.doc.effective_char(f)).collect();
        let all = |f: &dyn Fn(&ed_model::doc::EffectiveChar) -> bool| effs.iter().all(f);
        let same = |f: &dyn Fn(&ed_model::doc::EffectiveChar) -> String| {
            let first = f(&effs[0]);
            effs.iter().all(|e| f(e) == first).then_some(first)
        };
        CharState {
            bold: all(&|e| if e.complex { e.bold_cs } else { e.bold }),
            italic: all(&|e| if e.complex { e.italic_cs } else { e.italic }),
            underline: all(&|e| e.underline != Underline::None),
            strike: all(&|e| e.strike),
            size: same(&|e| if e.complex { e.size_cs } else { e.size }.to_string())
                .and_then(|s| s.parse::<f32>().ok())
                .map(|h| h / 2.0),
            font: same(&|e| if e.complex { &e.font_cs } else { &e.font }.clone()),
            color: effs[0]
                .color
                .filter(|_| same(&|e| format!("{:?}", e.color)).is_some()),
            highlight: effs[0]
                .highlight
                .filter(|_| same(&|e| format!("{:?}", e.highlight)).is_some()),
            raised: match effs[0].vertical {
                VerticalAlign::Superscript => Some(true),
                VerticalAlign::Subscript => Some(false),
                VerticalAlign::Baseline => None,
            }
            .filter(|_| all(&|e| e.vertical == effs[0].vertical)),
        }
    }

    pub(crate) fn para_state(&self) -> ParaState {
        let id = self.sel.head.block;
        let Some(p) = self.doc.paragraph(id) else {
            return ParaState::default();
        };
        let f = self.doc.resolve_para(&p.format);
        let style = f.style.as_ref().map(|s| {
            let name = self
                .doc
                .styles
                .get(s)
                .map_or(s.clone(), |st| st.name.clone());
            (s.clone(), name)
        });
        let list = self.list_kind(id);
        ParaState {
            align: Some(f.align.unwrap_or(Align::Left)),
            style,
            bullets: matches!(list, Some((ListKind::Bullets, ..))),
            numbers: matches!(list, Some((ListKind::Numbers, ..))),
            level: list.map_or(0, |l| l.2),
        }
    }

    /// Enter: a new paragraph, in the next style after a heading; an empty
    /// list item goes up a level or out of the list instead.
    pub(crate) fn plan_newline(&mut self) -> Plan {
        let (a, b) = self.ordered();
        if a == b
            && self.para_text(a.block).is_empty()
            && let Some(plan) = self.plan_list_end(a.block)
        {
            return plan;
        }
        let new_id = self.doc.new_block_id();
        let len_after_delete = if a.block == b.block {
            self.para_text(a.block).len() - (b.offset - a.offset)
        } else {
            a.offset
        };
        let mut format = None;
        if a.offset >= len_after_delete
            && let Some(p) = self.doc.paragraph(a.block)
        {
            let resolved = self.doc.resolve_para(&p.format);
            let style = resolved.style.clone();
            let next = style
                .as_ref()
                .and_then(|s| self.doc.styles.get(s))
                .and_then(|s| s.next.clone())
                .filter(|n| Some(n) != style.as_ref() && self.doc.styles.contains_key(n));
            if let Some(next) = next {
                format = Some(ParaFormat {
                    style: Some(next),
                    ..ParaFormat::default()
                });
            }
        }
        // Typing goes on in the formatting before the break.
        let carry = self.typing_format(a);
        let plan = self.insertion(a, b, |c, at| {
            (c.split_ops(at, new_id, format), Pos::new(new_id, 0))
        });
        self.pending =
            (a.offset >= len_after_delete && carry != CharFormat::default()).then_some(carry);
        plan
    }

    /// Operations applying `choice` to the selected paragraphs, defining
    /// the style first if the document lacks it.
    pub(crate) fn plan_style(&self, choice: StyleChoice) -> Vec<DocOp> {
        let mut ops = Vec::new();
        let id = self
            .doc
            .styles
            .values()
            .find(|s| {
                s.kind == StyleKind::Paragraph
                    && (s.id == choice.id() || s.name.eq_ignore_ascii_case(choice.name()))
            })
            .map(|s| s.id.clone());
        let id = match id {
            Some(id) => id,
            None => {
                let mut def = choice.definition();
                if def
                    .based_on
                    .as_ref()
                    .is_some_and(|b| !self.doc.styles.contains_key(b))
                {
                    def.based_on = None;
                    def.next = None;
                }
                if choice == StyleChoice::Normal
                    && self.doc.default_style(StyleKind::Paragraph).is_some()
                {
                    def.is_default = false;
                }
                ops.push(DocOp::SetStyle {
                    id: def.id.clone(),
                    style: Some(def.clone()),
                });
                def.id
            }
        };
        ops.extend(self.restyle(&id));
        ops
    }

    /// The selection as formatted paragraphs.
    pub(crate) fn copy_clip(&self) -> Option<Clip> {
        let (a, b) = self.ordered();
        if a == b {
            return None;
        }
        let mut paragraphs = Vec::new();
        for id in self.covered_paras(a.block, b.block) {
            let Some(p) = self.doc.paragraph(id) else {
                continue;
            };
            let s = if id == a.block { a.offset } else { 0 };
            let e = if id == b.block {
                b.offset
            } else {
                p.text.len()
            };
            paragraphs.push(Paragraph {
                text: Self::without_anchors(&p.text.slice(s..e)),
                format: ParaFormat {
                    origin: None,
                    ..p.format.clone()
                },
            });
        }
        let mut clip = Clip {
            text: self.selected_text(),
            paragraphs,
            blocks: self.copy_blocks(),
            own_notes: false,
        };
        // Other programs get what equations say, and no object characters.
        super::equation_edit::told(&mut clip);
        clip.text.retain(|c| c != ed_model::doc::OBJECT);
        Some(clip)
    }

    /// Operations pasting `clip` over the selection. Objects whose media
    /// this document lacks, and styles or lists it lacks, are left out.
    pub(crate) fn plan_paste(&mut self, clip: &Clip) -> Plan {
        let (a, b) = self.ordered();
        self.insertion(a, b, |c, at| c.paste_ops(at, clip))
    }

    fn paste_ops(&mut self, at: Pos, clip: &Clip) -> (Vec<DocOp>, Pos) {
        let blocks = clip.blocks.as_ref();
        if let Some(done) = blocks.and_then(|b| self.paste_blocks(at, b, clip.own_notes)) {
            return done;
        }
        let mut ops = Vec::new();
        let mut cur = at;
        let n = clip.paragraphs.len();
        let by = self.revision().map(std::sync::Arc::new);
        // Of the paragraph it lands in, for the last one.
        let landing = self.doc.paragraph(at.block).map(|p| p.format.clone());
        for (k, p) in clip.paragraphs.iter().enumerate() {
            if k > 0 {
                let new_id = self.doc.new_block_id();
                ops.extend(self.split_ops(cur, new_id, landing.clone()));
                cur = Pos::new(new_id, 0);
            }
            let mut text = self.text_to_paste(&p.text);
            if let Some(landing) = landing.as_ref().filter(|_| k + 1 == n) {
                self.keep_look(&mut text, &p.format, landing);
            }
            if !text.is_empty() {
                let len = text.len();
                ops.push(DocOp::InsertText { at: cur, text });
                cur.offset += len;
            }
            // Whole paragraphs bring their formatting; the last one, cut
            // short, takes the one it lands in.
            if n > 1 && k + 1 < n {
                let mut format = fitting_format(&p.format, &self.doc);
                format.change = None;
                format.comment = None;
                format.mark = by.as_ref().map(|by| {
                    let inserted = Some(by.clone());
                    std::sync::Arc::new(CharFormat {
                        inserted,
                        ..CharFormat::default()
                    })
                });
                ops.push(DocOp::SetParaFormat {
                    block: cur.block,
                    format,
                });
            }
        }
        (ops, cur)
    }
}

impl<S: Shaper> DocEditor<S> {
    pub fn char_state(&self) -> CharState {
        if let Some(state) = self.equation_char_state() {
            return state;
        }
        match self.chosen_text() {
            Some(paras) => self.state_inside(&paras),
            None => self.core.char_state(),
        }
    }

    pub fn para_state(&self) -> ParaState {
        self.core.para_state()
    }

    /// Sets character properties on the selection. When nothing is selected,
    /// on the word that the caret is in, or on what is typed next.
    pub fn format_chars(&mut self, label: &str, props: &[CharProp]) {
        if self.equation_format(label, props) {
            return;
        }
        if let Some(paras) = self.chosen_text() {
            return self.format_inside(label, &paras, props, &[]);
        }
        let (a, b) = self.core.ordered();
        if a == b && self.is_inside_word(a) {
            return self.format_word(label, props);
        }
        if a == b {
            let mut f = self.core.typing_format(a);
            for p in props {
                f.apply(p);
            }
            self.core.pending = Some(f);
            return;
        }
        let ops = self.core.char_ops(a, b, props);
        let _ = self.apply_ops(label, ops);
    }

    /// Formats the selection, or the word that the caret is in.
    pub(crate) fn format_word(&mut self, label: &str, props: &[CharProp]) {
        let before = self.core.sel;
        let at = before.head;
        if before.anchor == at && self.is_inside_word(at) {
            self.core.select_word(at);
            if self.core.sel.anchor == self.core.sel.head {
                self.core.sel = before;
                return;
            }
        }
        self.format_chars(label, props);
        self.core.sel = before;
    }

    pub(crate) fn is_inside_word(&self, at: Pos) -> bool {
        let text = self.core.para_text(at.block);
        let (a, b) = text.split_at_checked(at.offset).unwrap_or_default();
        let ends =
            |c: char| c.is_whitespace() || c.is_ascii_punctuation() || "।॥“”‘’…–—".contains(c);
        let letter = |c: Option<char>| c.is_some_and(|c| !ends(c) && c != ed_model::doc::OBJECT);
        letter(a.chars().next_back()) && letter(b.chars().next())
    }

    pub fn toggle_bold(&mut self) {
        let v = !self.char_state().bold;
        self.format_chars(
            "Bold",
            &[CharProp::Bold(Some(v)), CharProp::BoldCs(Some(v))],
        );
    }

    pub fn toggle_italic(&mut self) {
        let v = !self.char_state().italic;
        self.format_chars(
            "Italic",
            &[CharProp::Italic(Some(v)), CharProp::ItalicCs(Some(v))],
        );
    }

    pub fn toggle_underline(&mut self) {
        let v = if self.char_state().underline {
            Underline::None
        } else {
            Underline::Single
        };
        self.format_chars("Underline", &[CharProp::Underline(Some(v))]);
    }

    pub fn toggle_strike(&mut self) {
        let v = !self.char_state().strike;
        self.format_chars("Strikethrough", &[CharProp::Strike(Some(v))]);
    }

    /// Font size in points, rounded to half points.
    pub fn set_size(&mut self, points: f32) {
        let half = (points * 2.0).round().clamp(2.0, 3276.0) as u32;
        self.format_chars(
            "Font size",
            &[CharProp::Size(Some(half)), CharProp::SizeCs(Some(half))],
        );
    }

    /// A font with Nepali letters is for these too. One without them leaves
    /// them in the font they have, for else Word would choose one itself.
    pub fn set_font(&mut self, name: &str) {
        let font = Some(FontRef::Name(name.into()));
        let mut props = vec![CharProp::Font(font.clone())];
        let core = &mut self.core;
        if core.fonts.has_devanagari(&core.shaper, name) {
            props.push(CharProp::FontCs(font));
        }
        self.format_chars("Font", &props);
    }

    /// 0xRRGGBB, or `None` for automatic.
    pub fn set_color(&mut self, rgb: Option<u32>) {
        let c = rgb.map_or(Color::Auto, Color::Rgb);
        self.format_chars("Font colour", &[CharProp::Color(Some(c))]);
    }

    pub fn set_highlight(&mut self, h: Option<Highlight>) {
        self.format_chars(
            "Highlight",
            &[CharProp::Highlight(Some(h.unwrap_or(Highlight::None)))],
        );
    }

    pub(crate) fn format_paras(&mut self, label: &str, props: Vec<ParaProp>) {
        let ops = self.core.para_ops(self.core.selected_paras(), &props);
        let _ = self.apply_ops(label, ops);
    }

    pub fn set_align(&mut self, align: Align) {
        self.format_paras("Align", vec![ParaProp::Align(Some(align))]);
    }

    /// Line spacing in lines: 1.0 single, 1.5, 2.0 double.
    pub fn set_line_spacing(&mut self, lines: f32) {
        let v = (lines * 240.0).round().clamp(24.0, 2400.0) as u32;
        self.format_paras(
            "Line spacing",
            vec![ParaProp::LineSpacing(Some(LineSpacing::Auto(v)))],
        );
    }

    /// Space before and after the paragraph, in points.
    pub fn set_spacing(&mut self, before: f32, after: f32) {
        let t = |p: f32| (p * 20.0).round().clamp(0.0, 31680.0) as i32;
        self.format_paras(
            "Paragraph spacing",
            vec![
                ParaProp::SpaceBefore(Some(t(before))),
                ParaProp::SpaceAfter(Some(t(after))),
            ],
        );
    }

    /// Left, right and first-line indents in points.
    pub fn set_indents(&mut self, left: f32, right: f32, first: f32) {
        let t = |p: f32| (p * 20.0).round().clamp(-31680.0, 31680.0) as i32;
        self.format_paras(
            "Indent",
            vec![
                ParaProp::IndentLeft(Some(t(left))),
                ParaProp::IndentRight(Some(t(right))),
                ParaProp::IndentFirst(Some(t(first))),
            ],
        );
    }

    /// Moves the left indent by half an inch, or one level in a list.
    pub fn indent(&mut self, more: bool) {
        if let Some(ops) = self.core.plan_level(more) {
            let ops = self.core.track_formats(ops);
            let _ = self.apply_ops(if more { "Indent" } else { "Outdent" }, ops);
            return;
        }
        let ops: Vec<DocOp> = self
            .core
            .selected_paras()
            .into_iter()
            .filter_map(|block| {
                let p = self.core.doc.paragraph(block)?;
                let now = self
                    .core
                    .doc
                    .resolve_para(&p.format)
                    .indent_left
                    .unwrap_or(0);
                let new = if more { now + 720 } else { (now - 720).max(0) };
                (new != now).then_some(DocOp::FormatParagraph {
                    block,
                    props: vec![ParaProp::IndentLeft(Some(new))],
                })
            })
            .collect();
        let ops = self.core.track_formats(ops);
        let _ = self.apply_ops("Indent", ops);
    }

    /// Tab: the next cell of a table, a list level deeper in a list, else a tab character.
    pub fn tab(&mut self, back: bool) {
        if self.equation_tab(back) || self.tab_cell(back) {
            return;
        }
        if let Some(ops) = self.core.plan_level(!back) {
            let ops = self.core.track_formats(ops);
            let _ = self.apply_ops("List level", ops);
        } else if !back {
            self.type_text("\t");
        }
    }

    pub fn apply_style(&mut self, choice: StyleChoice) {
        let ops = self.core.plan_style(choice);
        let ops = self.core.track_formats(ops);
        let _ = self.apply_ops("Style", ops);
    }

    /// The selection with its formatting, or `None` when nothing is
    /// selected.
    pub fn copy(&self) -> Option<Clip> {
        if let Some(clip) = self.equation_copy() {
            return clip;
        }
        self.core.copy_clip()
    }

    /// Pastes formatted paragraphs copied in Nexis.
    pub fn paste_clip(&mut self, clip: &Clip) {
        if self.equation_paste(&clip.text) {
            return;
        }
        self.history.end_merge();
        let plan = self.core.plan_paste(clip);
        if self.run("Paste", None, plan).is_err() {
            // Something in the clip does not fit this document: its text.
            let text = clip.text.clone();
            self.insert_text(&text, "Paste");
        }
        self.core.composition = None;
    }

    /// The paragraph and character the selection starts at, with the
    /// whole selection.
    pub fn selection_range(&self) -> (Pos, Pos) {
        self.core.ordered()
    }

    /// Selects from `a` to `b`.
    pub fn select_range(&mut self, a: Pos, b: Pos) {
        self.select(Selection { anchor: a, head: b });
    }

    /// The kind of block at the top of the body at `i`, for tests and the
    /// AI.
    pub fn block_kinds(&self) -> Vec<&'static str> {
        self.core
            .doc
            .body()
            .iter()
            .map(|b| match self.core.doc.block(*b) {
                Some(Block::Paragraph(_)) => "paragraph",
                Some(Block::Table(_)) => "table",
                _ => "opaque",
            })
            .collect()
    }
}
