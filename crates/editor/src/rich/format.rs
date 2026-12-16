//! Character and paragraph formatting, styles, lists, and the formatted
//! clipboard.

use ed_model::doc::{
    AbstractNum, Align, Block, BlockId, CharFormat, CharProp, Color, FontRef, Highlight, Level,
    LineSpacing, Num, NumFormat, ParaFormat, ParaProp, Paragraph, Pos, RichText, Style, StyleKind,
    Underline,
};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::core::Core;
use super::edit::Plan;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListKind {
    Bullets,
    Numbers,
}

/// Formatted text copied in Nexis, with its plain text for other programs.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub text: String,
    pub paragraphs: Vec<Paragraph>,
}

impl<S: Shaper> Core<S> {
    /// The paragraphs the selection touches, in reading order.
    pub(crate) fn selected_paras(&self) -> Vec<BlockId> {
        let (a, b) = self.ordered();
        self.paras_between(a.block, b.block)
    }

    fn list_kind(&self, id: BlockId) -> Option<(ListKind, u32, u8)> {
        let p = self.doc.paragraph(id)?;
        let f = self.doc.resolve_para(&p.format);
        let num = f.list.filter(|n| *n != 0)?;
        let level = f.list_level.unwrap_or(0);
        let lvl = self.doc.list_level(num, level)?;
        let kind = if lvl.format == NumFormat::Bullet {
            ListKind::Bullets
        } else {
            ListKind::Numbers
        };
        Some((kind, num, level))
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
                .paras_between(a.block, b.block)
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
        let effs: Vec<_> = formats.iter().map(|f| self.doc.effective_char(f)).collect();
        let all = |f: &dyn Fn(&ed_model::doc::EffectiveChar) -> bool| effs.iter().all(f);
        let same = |f: &dyn Fn(&ed_model::doc::EffectiveChar) -> String| {
            let first = f(&effs[0]);
            effs.iter().all(|e| f(e) == first).then_some(first)
        };
        CharState {
            bold: all(&|e| e.bold),
            italic: all(&|e| e.italic),
            underline: all(&|e| e.underline != Underline::None),
            strike: all(&|e| e.strike),
            size: same(&|e| e.size.to_string())
                .and_then(|s| s.parse::<f32>().ok())
                .map(|h| h / 2.0),
            font: same(&|e| e.font.clone()),
            color: effs[0]
                .color
                .filter(|_| same(&|e| format!("{:?}", e.color)).is_some()),
            highlight: effs[0]
                .highlight
                .filter(|_| same(&|e| format!("{:?}", e.highlight)).is_some()),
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

    /// Enter: a new paragraph, in the next style after a heading; on an
    /// empty list item it ends the list instead.
    pub(crate) fn plan_newline(&mut self) -> Plan {
        let (a, b) = self.ordered();
        if a == b
            && self.para_text(a.block).is_empty()
            && let Some(plan) = self.leave_list(a.block)
        {
            return plan;
        }
        let mut ops = self.delete_range(a, b);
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
        ops.push(DocOp::Split {
            at: a,
            new_id,
            format,
        });
        let plan = Plan::at(ops, Pos::new(new_id, 0));
        self.pending =
            (a.offset >= len_after_delete && carry != CharFormat::default()).then_some(carry);
        plan
    }

    /// Takes an empty list item out of its list.
    fn leave_list(&self, id: BlockId) -> Option<Plan> {
        self.list_kind(id)?;
        let p = self.doc.paragraph(id)?;
        Some(Plan::at(
            vec![DocOp::FormatParagraph {
                block: id,
                props: self.unlist_props(p),
            }],
            Pos::new(id, 0),
        ))
    }

    fn unlist_props(&self, p: &Paragraph) -> Vec<ParaProp> {
        // A style that puts paragraphs in a list is overridden with list 0.
        let styled = {
            let mut q = p.format.clone();
            q.list = None;
            q.list_level = None;
            self.doc.resolve_para(&q).list.is_some_and(|n| n != 0)
        };
        let mut props = vec![
            ParaProp::List(if styled { Some(0) } else { None }),
            ParaProp::ListLevel(None),
        ];
        if p.format.indent_left.is_some() || p.format.indent_first.is_some() {
            props.push(ParaProp::IndentLeft(None));
            props.push(ParaProp::IndentFirst(None));
        }
        props
    }

    /// Backspace at the start of a list item takes it out of the list.
    pub(crate) fn plan_list_backspace(&self) -> Option<Plan> {
        let (a, b) = self.ordered();
        if a != b || a.offset != 0 {
            return None;
        }
        self.leave_list(a.block)
    }

    /// A list instance of `kind`, existing or new, and the operations that
    /// make it.
    fn list_for(&self, kind: ListKind) -> (u32, Vec<DocOp>) {
        for (id, n) in &self.doc.numbering.nums {
            let Some(abs) = self.doc.numbering.abstracts.get(&n.abstract_id) else {
                continue;
            };
            let Some(l0) = abs.levels.first() else {
                continue;
            };
            let bullet = l0.format == NumFormat::Bullet;
            let fits = match kind {
                ListKind::Bullets => bullet,
                ListKind::Numbers => l0.format == NumFormat::Decimal,
            };
            if fits && n.start_overrides.is_empty() && abs.levels.len() >= 9 {
                return (*id, Vec::new());
            }
        }
        let abs_id = self
            .doc
            .numbering
            .abstracts
            .keys()
            .max()
            .map_or(0, |m| m + 1);
        let num_id = self
            .doc
            .numbering
            .nums
            .keys()
            .max()
            .map_or(1, |m| m + 1)
            .max(1);
        let bullets = ["\u{2022}", "\u{25E6}", "\u{25AA}"];
        let numbers = [
            (NumFormat::Decimal, "."),
            (NumFormat::LowerLetter, ")"),
            (NumFormat::LowerRoman, "."),
        ];
        let levels = (0..9)
            .map(|i| {
                let mut l = match kind {
                    ListKind::Bullets => Level::new(NumFormat::Bullet, bullets[i % 3]),
                    ListKind::Numbers => {
                        let (f, end) = numbers[i % 3].clone();
                        Level::new(f, &format!("%{}{end}", i + 1))
                    }
                };
                l.para.indent_left = Some(720 * (i as i32 + 1));
                l.para.indent_first = Some(-360);
                l
            })
            .collect();
        let ops = vec![
            DocOp::SetAbstractNum {
                id: abs_id,
                def: Some(AbstractNum {
                    levels,
                    origin: None,
                }),
            },
            DocOp::SetNum {
                id: num_id,
                def: Some(Num {
                    abstract_id: abs_id,
                    ..Num::default()
                }),
            },
        ];
        (num_id, ops)
    }

    /// Bullets or numbers on the selected paragraphs, or off when they all
    /// have them already.
    pub(crate) fn plan_list(&self, kind: ListKind) -> Vec<DocOp> {
        let paras = self.selected_paras();
        let all = paras
            .iter()
            .all(|p| matches!(self.list_kind(*p), Some((k, ..)) if k == kind));
        let mut ops = Vec::new();
        if all {
            for id in paras {
                if let Some(p) = self.doc.paragraph(id) {
                    ops.push(DocOp::FormatParagraph {
                        block: id,
                        props: self.unlist_props(p),
                    });
                }
            }
            return ops;
        }
        let (num, make) = self.list_for(kind);
        ops.extend(make);
        for id in paras {
            let level = self.list_kind(id).map_or(0, |l| l.2);
            ops.push(DocOp::FormatParagraph {
                block: id,
                props: vec![
                    ParaProp::List(Some(num)),
                    ParaProp::ListLevel(Some(level)),
                    ParaProp::IndentLeft(None),
                    ParaProp::IndentFirst(None),
                ],
            });
        }
        ops
    }

    /// Tab and Shift+Tab in a list: one level deeper or shallower. `None`
    /// when the selection is not in a list.
    pub(crate) fn plan_level(&self, deeper: bool) -> Option<Vec<DocOp>> {
        let paras = self.selected_paras();
        let (a, b) = self.ordered();
        // In a list, Tab at an item's start or over several items indents.
        let applies = paras.iter().all(|p| self.list_kind(*p).is_some())
            && (a.block != b.block || a.offset == 0 || a != b);
        if !applies {
            return None;
        }
        let ops = paras
            .iter()
            .filter_map(|id| {
                let (_, _, level) = self.list_kind(*id)?;
                let new = if deeper {
                    (level + 1).min(8)
                } else {
                    level.checked_sub(1)?
                };
                Some(DocOp::FormatParagraph {
                    block: *id,
                    props: vec![ParaProp::ListLevel(Some(new))],
                })
            })
            .collect();
        Some(ops)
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
        for p in self.selected_paras() {
            ops.push(DocOp::FormatParagraph {
                block: p,
                props: vec![ParaProp::Style(Some(id.clone()))],
            });
        }
        ops
    }

    /// The selection as formatted paragraphs.
    pub(crate) fn copy_clip(&self) -> Option<Clip> {
        let (a, b) = self.ordered();
        if a == b {
            return None;
        }
        let mut paragraphs = Vec::new();
        for id in self.paras_between(a.block, b.block) {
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
                text: p.text.slice(s..e),
                format: ParaFormat {
                    origin: None,
                    ..p.format.clone()
                },
            });
        }
        // Other programs get the text without object characters.
        let text = self
            .text_between(a, b)
            .chars()
            .filter(|c| *c != ed_model::doc::OBJECT)
            .collect();
        Some(Clip { text, paragraphs })
    }

    /// Operations pasting `clip` over the selection. Objects whose media
    /// this document lacks, and styles or lists it lacks, are left out.
    pub(crate) fn plan_paste(&mut self, clip: &Clip) -> Plan {
        let (a, b) = self.ordered();
        let mut ops = self.delete_range(a, b);
        let mut cur = a;
        let n = clip.paragraphs.len();
        let paste_text = |r: &RichText, doc: &ed_model::doc::Doc| -> RichText {
            let ok = r.objects.iter().all(|o| match o {
                ed_model::doc::Inline::Image(i) => doc.media.contains_key(&i.media),
                ed_model::doc::Inline::Opaque(_) => true,
            });
            if ok {
                let mut r = r.clone();
                for s in &mut r.spans {
                    if s.format
                        .style
                        .as_ref()
                        .is_some_and(|st| !doc.styles.contains_key(st))
                    {
                        s.format.style = None;
                    }
                }
                r.normalize();
                r
            } else {
                // Without its pictures: the text alone, in the first format.
                let text: String = r
                    .text
                    .chars()
                    .filter(|c| *c != ed_model::doc::OBJECT)
                    .collect();
                RichText::plain(
                    &text,
                    r.spans
                        .first()
                        .map(|s| s.format.clone())
                        .unwrap_or_default(),
                )
            }
        };
        let fix_format = |f: &ParaFormat, doc: &ed_model::doc::Doc| -> ParaFormat {
            let mut f = f.clone();
            if f.style
                .as_ref()
                .is_some_and(|s| !doc.styles.contains_key(s))
            {
                f.style = None;
            }
            if f.list
                .is_some_and(|l| l != 0 && !doc.numbering.nums.contains_key(&l))
            {
                f.list = None;
                f.list_level = None;
            }
            f
        };
        for (k, p) in clip.paragraphs.iter().enumerate() {
            if k > 0 {
                let new_id = self.doc.new_block_id();
                ops.push(DocOp::Split {
                    at: cur,
                    new_id,
                    format: None,
                });
                cur = Pos::new(new_id, 0);
            }
            let text = paste_text(&p.text, &self.doc);
            if !text.is_empty() {
                let len = text.len();
                ops.push(DocOp::InsertText { at: cur, text });
                cur.offset += len;
            }
            // Whole paragraphs bring their formatting; the last one, cut
            // short, takes the one it lands in.
            if n > 1 && k + 1 < n {
                ops.push(DocOp::SetParaFormat {
                    block: cur.block,
                    format: fix_format(&p.format, &self.doc),
                });
            }
        }
        Plan::at(ops, cur)
    }
}

impl<S: Shaper> DocEditor<S> {
    pub fn char_state(&self) -> CharState {
        self.core.char_state()
    }

    pub fn para_state(&self) -> ParaState {
        self.core.para_state()
    }

    /// Sets character properties on the selection, or on what is typed next
    /// when nothing is selected.
    pub fn format_chars(&mut self, label: &str, props: &[CharProp]) {
        let (a, b) = self.core.ordered();
        if a == b {
            let mut f = self.core.typing_format(a);
            for p in props {
                f.apply(p);
            }
            self.core.pending = Some(f);
            return;
        }
        if let Ok(ops) = self.core.doc.format_range(a, b, props) {
            let _ = self.apply_ops(label, ops);
        }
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

    pub fn set_font(&mut self, name: &str) {
        self.format_chars("Font", &[CharProp::Font(Some(FontRef::Name(name.into())))]);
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

    fn format_paras(&mut self, label: &str, props: Vec<ParaProp>) {
        let ops: Vec<DocOp> = self
            .core
            .selected_paras()
            .into_iter()
            .map(|block| DocOp::FormatParagraph {
                block,
                props: props.clone(),
            })
            .collect();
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
        let _ = self.apply_ops("Indent", ops);
    }

    /// Tab: a list level deeper in a list, else a tab character.
    pub fn tab(&mut self, back: bool) {
        if let Some(ops) = self.core.plan_level(!back) {
            let _ = self.apply_ops("List level", ops);
        } else if !back {
            self.type_text("\t");
        }
    }

    pub fn apply_style(&mut self, choice: StyleChoice) {
        let ops = self.core.plan_style(choice);
        let _ = self.apply_ops("Style", ops);
    }

    pub fn toggle_bullets(&mut self) {
        let ops = self.core.plan_list(ListKind::Bullets);
        let _ = self.apply_ops("Bullets", ops);
    }

    pub fn toggle_numbers(&mut self) {
        let ops = self.core.plan_list(ListKind::Numbers);
        let _ = self.apply_ops("Numbering", ops);
    }

    /// The selection with its formatting, or `None` when nothing is
    /// selected.
    pub fn copy(&self) -> Option<Clip> {
        self.core.copy_clip()
    }

    /// Pastes formatted paragraphs copied in Nexis.
    pub fn paste_clip(&mut self, clip: &Clip) {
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
