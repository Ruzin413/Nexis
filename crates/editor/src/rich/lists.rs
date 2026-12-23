//! Bullets and numbering: what the menus offer, levels, restarting, and
//! lists that begin by typing.

use ed_model::doc::{BlockId, Level, ListPreset, NumFormat, ParaProp, Paragraph, Pos, Style};
use ed_model::doc_ops::DocOp;
use ed_model::history::Document;
use ed_text::Shaper;

use super::DocEditor;
use super::core::Core;
use super::edit::Plan;

/// A list a menu offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListChoice {
    /// A list with this bullet.
    Bullet(&'static str),
    /// A list numbered like this, with what follows the number.
    Number(Counting, &'static str),
    /// A list with a look for every level.
    Levels(ListPreset),
}

/// How numbers are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counting {
    Digits,
    DevanagariDigits,
    /// क, ख, ग
    DevanagariLetters,
    Letters,
    Capitals,
    Roman,
    RomanCapitals,
}

impl Counting {
    fn format(self) -> NumFormat {
        match self {
            Counting::Digits => NumFormat::Decimal,
            Counting::DevanagariDigits => NumFormat::Devanagari,
            // Word's name for them.
            Counting::DevanagariLetters => NumFormat::Other("hindiVowels".into()),
            Counting::Letters => NumFormat::LowerLetter,
            Counting::Capitals => NumFormat::UpperLetter,
            Counting::Roman => NumFormat::LowerRoman,
            Counting::RomanCapitals => NumFormat::UpperRoman,
        }
    }
}

pub const BULLETS: [&str; 8] = ["•", "◦", "▪", "–", "➢", "✓", "◆", "★"];

pub const NUMBERINGS: [(Counting, &str); 9] = [
    (Counting::Digits, "."),
    (Counting::Digits, ")"),
    (Counting::DevanagariDigits, "."),
    (Counting::DevanagariLetters, ")"),
    (Counting::Letters, ")"),
    (Counting::Letters, "."),
    (Counting::Capitals, "."),
    (Counting::Roman, "."),
    (Counting::RomanCapitals, "."),
];

pub const MULTILEVELS: [ListPreset; 5] = [
    ListPreset::Numbers,
    ListPreset::Multilevel,
    ListPreset::Outline,
    ListPreset::Devanagari,
    ListPreset::DevanagariMultilevel,
];

/// The list at the caret, for the ribbon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ListState {
    pub on: bool,
    pub numbered: bool,
    pub level: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListKind {
    Bullets,
    Numbers,
}

impl ListChoice {
    /// The look of its level `at`.
    fn level(self, at: u8) -> Option<Level> {
        let number = usize::from(at) + 1;
        match self {
            ListChoice::Bullet(b) => Some(Level::new(NumFormat::Bullet, b)),
            ListChoice::Number(c, end) => Some(Level::new(c.format(), &format!("%{number}{end}"))),
            ListChoice::Levels(_) => None,
        }
    }

    fn levels(self) -> Vec<Level> {
        let preset = match self {
            ListChoice::Bullet(_) => ListPreset::Bullets,
            ListChoice::Number(Counting::DevanagariDigits, _) => ListPreset::Devanagari,
            ListChoice::Number(..) => ListPreset::Numbers,
            ListChoice::Levels(p) => p,
        };
        let mut levels = preset.levels();
        if let (Some(own), Some(first)) = (self.level(0), levels.first_mut()) {
            *first = with_look(first, own);
        }
        levels
    }
}

/// `level` with the format and text of `look`, where it was.
fn with_look(level: &Level, look: Level) -> Level {
    Level {
        format: look.format,
        text: look.text,
        // The font was for the bullet that it had.
        chars: Default::default(),
        origin: None,
        ..level.clone()
    }
}

fn same_look(a: &Level, b: &Level) -> bool {
    a.format == b.format && a.text == b.text
}

/// What typed at the start of a paragraph, before a space, begins a list.
fn typed_choice(marker: &str) -> Option<ListChoice> {
    use Counting::*;
    Some(match marker {
        "*" | "•" => ListChoice::Bullet("•"),
        "-" | "–" => ListChoice::Bullet("–"),
        ">" => ListChoice::Bullet("➢"),
        "1." => ListChoice::Number(Digits, "."),
        "1)" => ListChoice::Number(Digits, ")"),
        "१." => ListChoice::Number(DevanagariDigits, "."),
        "१)" => ListChoice::Number(DevanagariDigits, ")"),
        "क)" => ListChoice::Number(DevanagariLetters, ")"),
        "a)" => ListChoice::Number(Letters, ")"),
        "a." => ListChoice::Number(Letters, "."),
        "A." => ListChoice::Number(Capitals, "."),
        "i." => ListChoice::Number(Roman, "."),
        "I." => ListChoice::Number(RomanCapitals, "."),
        _ => return None,
    })
}

impl<S: Shaper> Core<S> {
    /// Kind, instance and level of the list a paragraph is in.
    pub(crate) fn list_kind(&self, id: BlockId) -> Option<(ListKind, u32, u8)> {
        let p = self.doc.paragraph(id)?;
        let f = self.doc.resolve_para(&p.format);
        let num = f.list.filter(|n| *n != 0)?;
        let level = f.list_level.unwrap_or(0);
        let kind = match self.doc.list_level(num, level)?.format {
            NumFormat::Bullet => ListKind::Bullets,
            _ => ListKind::Numbers,
        };
        Some((kind, num, level))
    }

    pub(crate) fn list_state(&self) -> ListState {
        let list = self.list_kind(self.sel.head.block);
        list.map_or(ListState::default(), |(kind, _, level)| ListState {
            on: true,
            numbered: kind == ListKind::Numbers,
            level,
        })
    }

    /// Enter on an empty item: one level up, and from the first level out of
    /// the list.
    pub(crate) fn plan_list_end(&self, id: BlockId) -> Option<Plan> {
        let (_, _, level) = self.list_kind(id)?;
        if level == 0 || self.level_from_style(id) {
            return self.leave_list(id);
        }
        let ops = vec![DocOp::FormatParagraph {
            block: id,
            props: vec![ParaProp::ListLevel(Some(level - 1))],
        }];
        Some(Plan::at(self.track_formats(ops), Pos::new(id, 0)))
    }

    fn leave_list(&self, id: BlockId) -> Option<Plan> {
        self.list_kind(id)?;
        Some(Plan::at(self.unlist(&[id]), Pos::new(id, 0)))
    }

    fn unlist(&self, paras: &[BlockId]) -> Vec<DocOp> {
        let one = |id: &BlockId| {
            Some(DocOp::FormatParagraph {
                block: *id,
                props: self.unlist_props(self.doc.paragraph(*id)?),
            })
        };
        paras.iter().filter_map(one).collect()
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

    /// The list of the paragraph right before `id`, if it looks like
    /// `levels`.
    fn list_before(&self, id: BlockId, levels: &[Level]) -> Option<u32> {
        let blocks = self.doc.children(self.doc.parent(id)?)?;
        // In the text itself the items say where the paragraph is.
        let at = match self.item_of(id) {
            Some(i) if blocks.get(i) == Some(&id) => i,
            _ => blocks.iter().position(|b| *b == id)?,
        };
        let (_, num, _) = self.list_kind(*blocks.get(at.checked_sub(1)?)?)?;
        let alike = |(l, look): (u8, &Level)| {
            let own = self.doc.list_level(num, l);
            own.is_some_and(|own| same_look(own, look))
        };
        (0..).zip(levels).all(alike).then_some(num)
    }

    fn put_in_list(&self, paras: &[BlockId], levels: Vec<Level>) -> Vec<DocOp> {
        let before = paras.first().and_then(|p| self.list_before(*p, &levels));
        let (num, mut ops) = match before {
            Some(num) => (num, Vec::new()),
            // Its own definition: instances of one count together.
            None => self.doc.add_list(levels),
        };
        for id in paras {
            let level = self.list_kind(*id).map_or(0, |l| l.2);
            ops.push(DocOp::FormatParagraph {
                block: *id,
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

    /// Bullets or numbers on the selected paragraphs, or off when they all
    /// have them already.
    pub(crate) fn plan_list(&self, kind: ListKind) -> Vec<DocOp> {
        let paras = self.selected_paras();
        let has = |p: &BlockId| matches!(self.list_kind(*p), Some((k, ..)) if k == kind);
        if paras.iter().all(has) {
            return self.unlist(&paras);
        }
        let choice = match kind {
            ListKind::Bullets => ListChoice::Levels(ListPreset::Bullets),
            ListKind::Numbers => ListChoice::Levels(ListPreset::Numbers),
        };
        self.put_in_list(&paras, choice.levels())
    }

    /// The list from a menu. With only the caret in a list, all of that list
    /// gets the new look, as in Word.
    pub(crate) fn plan_choice(&self, choice: ListChoice) -> Vec<DocOp> {
        let (a, b) = self.ordered();
        let here = self.list_kind(a.block).filter(|_| a == b);
        let Some((_, num, level)) = here else {
            return self.put_in_list(&self.selected_paras(), choice.levels());
        };
        let looks = match choice.level(level) {
            Some(look) => vec![(level, look)],
            None => (0..).zip(choice.levels()).collect(),
        };
        let one = looks.len() == 1;
        // The levels stand in one definition, which changes once for all.
        let mut doc = None;
        let mut out: Vec<DocOp> = Vec::new();
        for (l, look) in looks {
            let doc = doc.get_or_insert_with(|| self.list_only());
            let Some(own) = doc.list_level(num, l) else {
                continue;
            };
            let new = match one {
                true => with_look(own, look),
                false => Level {
                    para: look.para.clone(),
                    ..with_look(own, look)
                },
            };
            for op in doc.set_list_level(num, l, new).unwrap_or_default() {
                if doc.apply(&op).is_ok() {
                    // Only the last one counts, but an instance's own levels
                    // are another place.
                    let alike = |o: &DocOp| match (o, &op) {
                        (DocOp::SetNum { id: a, .. }, DocOp::SetNum { id: b, .. }) => a == b,
                        (
                            DocOp::SetAbstractNum { id: a, .. },
                            DocOp::SetAbstractNum { id: b, .. },
                        ) => a == b,
                        _ => false,
                    };
                    out.retain(|o| !alike(o));
                    out.push(op);
                }
            }
        }
        out
    }

    /// An empty document with the lists and styles of this one.
    fn list_only(&self) -> ed_model::doc::Doc {
        let mut doc = ed_model::doc::Doc::new();
        doc.numbering = self.doc.numbering.clone();
        doc.styles = self.doc.styles.clone();
        doc
    }

    /// Whether a paragraph is in a list only through its style, as numbered
    /// headings are.
    fn level_from_style(&self, id: BlockId) -> bool {
        let p = self.doc.paragraph(id);
        p.is_some_and(|p| p.format.list.is_none() && p.format.list_level.is_none())
    }

    /// Tab and Shift+Tab in a list: one level deeper or shallower. `None`
    /// when the selection is not in a list.
    pub(crate) fn plan_level(&self, deeper: bool) -> Option<Vec<DocOp>> {
        let (a, b) = self.ordered();
        // At an item's start or over several items, else Tab is a tab.
        if a == b && a.offset > 0 {
            return None;
        }
        let paras = self.selected_paras();
        let mut out = Vec::new();
        for id in paras {
            let (_, _, level) = self.list_kind(id)?;
            let new = match deeper {
                true => (level + 1).min(8),
                false => level.saturating_sub(1),
            };
            if new != level {
                out.push(self.level_op(id, new));
            }
        }
        Some(out)
    }

    fn level_op(&self, id: BlockId, level: u8) -> DocOp {
        let styled = || {
            let (_, num, _) = self.list_kind(id)?;
            let style = self.doc.list_level(num, level)?.style.clone()?;
            let there = self.doc.styles.contains_key(&style);
            (there && self.level_from_style(id)).then_some(style)
        };
        let prop = match styled() {
            Some(style) => ParaProp::Style(Some(style)),
            None => ParaProp::ListLevel(Some(level)),
        };
        DocOp::FormatParagraph {
            block: id,
            props: vec![prop],
        }
    }

    /// The list that the text before the caret begins, when a space was just
    /// typed after it.
    fn typed_list(&self) -> Option<Plan> {
        let head = self.sel.head;
        if self.sel.anchor != head || self.composition.is_some() || head.offset > 8 {
            return None;
        }
        let marker = self.para_text(head.block).get(..head.offset)?;
        let choice = typed_choice(marker.strip_suffix(' ')?)?;
        let p = self.doc.paragraph(head.block)?;
        if self.list_kind(head.block).is_some() || self.doc.outline_level(&p.format).is_some() {
            return None;
        }
        let start = Pos::new(head.block, 0);
        let mut ops = self.delete_range(start, head);
        ops.extend(self.track_formats(self.put_in_list(&[head.block], choice.levels())));
        Some(Plan::at(ops, start))
    }

    /// The heading styles that have numbers.
    fn numbered_styles(&self) -> impl Iterator<Item = &Style> {
        let styles = self.doc.styles.values();
        styles.filter(|s| s.para.list.is_some_and(|n| n != 0) && s.heading().is_some())
    }

    /// The selected headings one level up or down, in the styles for it.
    fn plan_heading_level(&self, up: bool) -> Option<Vec<DocOp>> {
        let mut ops: Vec<DocOp> = Vec::new();
        for block in self.selected_paras() {
            let style = self.doc.paragraph(block)?.format.style.as_ref()?;
            let level = self.doc.styles.get(style)?.heading()?;
            let new = match up {
                true => (level - 1).max(1),
                false => (level + 1).min(9),
            };
            if new == level {
                continue;
            }
            let name = format!("heading {new}");
            let id = match self.doc.style_named(&name) {
                Some(s) => s.id.clone(),
                None => {
                    let style = self.doc.builtin_style(&name)?;
                    let id = style.id.clone();
                    let made = |o: &DocOp| matches!(o, DocOp::SetStyle { id: i, .. } if *i == id);
                    if !ops.iter().any(made) {
                        ops.push(DocOp::SetStyle {
                            id: id.clone(),
                            style: Some(Style {
                                in_gallery: true,
                                ..style
                            }),
                        });
                    }
                    id
                }
            };
            ops.push(DocOp::FormatParagraph {
                block,
                props: vec![ParaProp::Style(Some(id))],
            });
        }
        Some(ops)
    }
}

impl<S: Shaper> DocEditor<S> {
    pub fn list_state(&self) -> ListState {
        self.core.list_state()
    }

    pub fn toggle_bullets(&mut self) {
        let ops = self.core.plan_list(ListKind::Bullets);
        self.apply_list("Bullets", ops);
    }

    pub fn toggle_numbers(&mut self) {
        let ops = self.core.plan_list(ListKind::Numbers);
        self.apply_list("Numbering", ops);
    }

    /// A list from a menu.
    pub fn set_list(&mut self, choice: ListChoice) {
        let ops = self.core.plan_choice(choice);
        self.apply_list("List", ops);
    }

    pub fn remove_list(&mut self) {
        let paras = self.core.selected_paras();
        let ops = self.core.unlist(&paras);
        self.apply_list("No list", ops);
    }

    pub(super) fn apply_list(&mut self, label: &str, ops: Vec<DocOp>) {
        let ops = self.core.track_formats(ops);
        let _ = self.apply_ops(label, ops);
    }

    /// Puts the selected list items on a level, the first being 0.
    pub fn set_level(&mut self, level: u8) {
        let paras = self.core.selected_paras();
        let listed = paras
            .into_iter()
            .filter(|p| self.core.list_kind(*p).is_some());
        let ops = listed.map(|p| self.core.level_op(p, level.min(8)));
        let ops = ops.collect();
        self.apply_list("List level", ops);
    }

    /// Numbers the item at the caret with `start`; those after it go on
    /// from there.
    pub fn restart_list(&mut self, start: u32) -> bool {
        let at = self.core.ordered().0.block;
        let Ok(ops) = self.core.doc.restart_list(at, start) else {
            return false;
        };
        self.apply_ops("Restart numbering", ops).is_ok()
    }

    /// Headings one level up or down; other text, or a list item, is
    /// indented less or more.
    pub fn promote(&mut self, up: bool) {
        match self.core.plan_heading_level(up) {
            Some(ops) => self.apply_list("Heading level", ops),
            None => self.indent(!up),
        }
    }

    /// Lets the list at the caret go on from the one before it.
    pub fn continue_list(&mut self) -> bool {
        let at = self.core.ordered().0.block;
        let ops = self.core.doc.continue_list(at).unwrap_or_default();
        !ops.is_empty() && self.apply_ops("Continue numbering", ops).is_ok()
    }

    pub fn headings_numbered(&self) -> bool {
        self.core.numbered_styles().next().is_some()
    }

    /// Numbers the headings 1, 1.1, 1.1.1, or takes their numbers away.
    pub fn number_headings(&mut self, devanagari: bool) {
        let styles: Vec<Style> = self.core.numbered_styles().cloned().collect();
        let doc = &self.core.doc;
        let ops = if styles.is_empty() {
            let mut levels = ListPreset::Headings.levels();
            if devanagari {
                levels
                    .iter_mut()
                    .for_each(|l| l.format = NumFormat::Devanagari);
            }
            doc.number_headings(levels)
        } else {
            let plain = styles.into_iter().map(|mut style| {
                style.para.list = None;
                style.para.list_level = None;
                DocOp::SetStyle {
                    id: style.id.clone(),
                    style: Some(style),
                }
            });
            plain.collect()
        };
        let _ = self.apply_ops("Heading numbers", ops);
    }

    /// After a typed space: "1. ", "- " and so on become a list. Undo brings
    /// back what was typed.
    pub(crate) fn begin_list(&mut self) {
        if let Some(plan) = self.core.typed_list() {
            self.history.end_merge();
            let _ = self.run("Automatic list", None, plan);
            self.history.end_merge();
        }
    }
}
