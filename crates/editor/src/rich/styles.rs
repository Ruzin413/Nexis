//! Styles: what the gallery and the pane show, applying, changing, naming
//! and deleting them, and the theme behind them.

use std::mem::swap;

use ed_model::doc::{
    BlockId, CharFormat, CharProp, ParaFormat, ParaProp, Paragraph, Pos, Style, StyleKind, Theme,
};
use ed_model::doc_ops::DocOp;
use ed_text::Shaper;

use super::DocEditor;
use super::core::Core;

/// A style as a list of styles shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct StyleLook {
    pub id: String,
    /// As people read it: "Heading 1".
    pub name: String,
    /// For characters, not for paragraphs.
    pub characters: bool,
    pub font: String,
    /// Points.
    pub size: f32,
    /// 0xRRGGBB; `None` for automatic.
    pub color: Option<u32>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// Offered in the ribbon, not only in the pane.
    pub in_gallery: bool,
    /// Made by a user, who may give it another name.
    pub own: bool,
    pub can_delete: bool,
}

/// Word's own styles that are offered though a document lacks them, in the
/// order of the gallery.
const OFFERED: [&str; 13] = [
    "Normal",
    "No Spacing",
    "heading 1",
    "heading 2",
    "heading 3",
    "Title",
    "Subtitle",
    "Emphasis",
    "Strong",
    "Quote",
    "List Paragraph",
    "caption",
    "heading 4",
];

/// Styles that are only for what the program makes itself.
const UNSEEN: [&str; 8] = [
    "toc ",
    "index ",
    "annotation ",
    "balloon text",
    "footnote ",
    "endnote ",
    "default paragraph font",
    "placeholder text",
];

/// The character formatting that a paragraph style replaces.
pub(super) fn char_props(f: &CharFormat) -> [CharProp; 19] {
    use CharProp as P;
    [
        P::Bold(f.bold),
        P::BoldCs(f.bold_cs),
        P::Italic(f.italic),
        P::ItalicCs(f.italic_cs),
        P::Underline(f.underline.clone()),
        P::Strike(f.strike),
        P::DoubleStrike(f.double_strike),
        P::Font(f.font.clone()),
        P::FontEastAsia(f.font_east_asia.clone()),
        P::FontCs(f.font_cs.clone()),
        P::Size(f.size),
        P::SizeCs(f.size_cs),
        P::Color(f.color.clone()),
        P::Vertical(f.vertical),
        P::Raise(f.raise),
        P::Kern(f.kern),
        P::Ligatures(f.ligatures),
        P::Spacing(f.spacing),
        P::Look(f.look.clone()),
    ]
}

/// The paragraph properties set in `f`, as the changes that take them away.
fn own_para_props(f: &ParaFormat) -> Vec<ParaProp> {
    use ParaProp as P;
    let all = [
        (f.align.is_some(), P::Align(None)),
        (f.space_before.is_some(), P::SpaceBefore(None)),
        (f.space_after.is_some(), P::SpaceAfter(None)),
        (f.line_spacing.is_some(), P::LineSpacing(None)),
        (f.indent_left.is_some(), P::IndentLeft(None)),
        (f.indent_right.is_some(), P::IndentRight(None)),
        (f.indent_first.is_some(), P::IndentFirst(None)),
        (f.list.is_some(), P::List(None)),
        (f.list_level.is_some(), P::ListLevel(None)),
        (f.tabs.is_some(), P::Tabs(None)),
        (f.outline.is_some(), P::Outline(None)),
        (f.keep_next.is_some(), P::KeepNext(None)),
        (f.keep_lines.is_some(), P::KeepLines(None)),
        (f.page_break_before.is_some(), P::PageBreakBefore(None)),
        (f.widow_control.is_some(), P::WidowControl(None)),
        (f.contextual.is_some(), P::Contextual(None)),
        (f.no_line_numbers.is_some(), P::NoLineNumbers(None)),
        (f.no_hyphens.is_some(), P::NoHyphens(None)),
        (f.borders.is_some(), P::Borders(None)),
        (f.shading.is_some(), P::Shading(None)),
    ];
    all.into_iter().filter(|p| p.0).map(|p| p.1).collect()
}

/// Takes away the character formatting that more than half of the paragraph
/// has, as Word does when it gets a style.
fn common_props(p: &Paragraph) -> Vec<CharProp> {
    let plain = char_props(&CharFormat::default());
    let mut lens = [0; 18];
    for s in &p.text.spans {
        for ((len, own), none) in lens.iter_mut().zip(char_props(&s.format)).zip(&plain) {
            if own != *none {
                *len += s.len;
            }
        }
    }
    let common = lens.iter().zip(plain);
    common
        .filter(|(len, _)| **len * 2 > p.text.len())
        .map(|(_, none)| none)
        .collect()
}

fn shown_name(name: &str) -> String {
    let mut chars = name.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + chars.as_str()
}

impl<S: Shaper> Core<S> {
    /// Runs `f` with the colours and fonts that are being tried.
    pub(crate) fn with_shown_theme<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let Some(mut theme) = self.shown_theme.take() else {
            return f(self);
        };
        swap(&mut self.doc.theme, &mut *theme);
        let out = f(self);
        swap(&mut self.doc.theme, &mut *theme);
        self.shown_theme = Some(theme);
        out
    }

    /// The operations that give the selected paragraphs a style. Their own
    /// formatting goes, apart from words that are set off.
    pub(crate) fn restyle(&self, id: &str) -> Vec<DocOp> {
        self.restyle_these(self.selected_paras(), id)
    }

    pub(crate) fn restyle_these(&self, paras: Vec<BlockId>, id: &str) -> Vec<DocOp> {
        let mut ops = Vec::new();
        for block in paras {
            let Some(p) = self.doc.paragraph(block) else {
                continue;
            };
            let mut props = own_para_props(&p.format);
            props.push(ParaProp::Style(Some(id.into())));
            ops.push(DocOp::FormatParagraph { block, props });
            let props = common_props(p);
            if !props.is_empty() {
                ops.push(DocOp::FormatText {
                    at: Pos::new(block, 0),
                    len: p.text.len(),
                    props,
                });
            }
        }
        ops
    }

    fn look_of(&self, style: &Style, made: bool) -> StyleLook {
        let doc = &self.doc;
        let id = Some(style.id.clone());
        let chars = match (made, style.kind) {
            (true, StyleKind::Character) => {
                let format = CharFormat {
                    style: id,
                    ..CharFormat::default()
                };
                doc.resolve_char(&ParaFormat::default(), &format)
            }
            (true, _) => {
                let format = ParaFormat {
                    style: id,
                    ..ParaFormat::default()
                };
                doc.resolve_char(&format, &CharFormat::default())
            }
            (false, _) => doc
                .resolve_char(&ParaFormat::default(), &CharFormat::default())
                .overlay(&style.chars),
        };
        let c = doc.effective_char(&chars);
        let own = made && doc.builtin_style(&style.name).is_none() && !style.is_default;
        StyleLook {
            id: style.id.clone(),
            name: shown_name(&style.name),
            characters: style.kind == StyleKind::Character,
            font: c.font,
            size: c.size as f32 / 2.0,
            color: c.color,
            bold: c.bold,
            italic: c.italic,
            underline: c.underline != ed_model::doc::Underline::None,
            in_gallery: style.in_gallery || style.is_default || !made,
            own,
            can_delete: made && !style.is_default,
        }
    }

    /// The styles for the pane, first those that Word puts first.
    fn style_looks(&self) -> Vec<StyleLook> {
        let place = |name: &str| {
            let at = OFFERED.iter().position(|o| o.eq_ignore_ascii_case(name));
            at.unwrap_or(OFFERED.len())
        };
        let seen = |s: &&Style| {
            let name = s.name.to_lowercase();
            matches!(s.kind, StyleKind::Paragraph | StyleKind::Character)
                && !UNSEEN.iter().any(|u| name.starts_with(u))
        };
        let there = self.doc.styles.values().filter(seen);
        let mut looks: Vec<StyleLook> = there.map(|s| self.look_of(s, true)).collect();
        for name in OFFERED {
            if self.doc.style_named(name).is_none()
                && let Some(s) = self.doc.builtin_style(name)
            {
                looks.push(self.look_of(&s, false));
            }
        }
        looks.sort_by_cached_key(|l| (place(&l.name), l.name.to_lowercase()));
        looks
    }
}

impl<S: Shaper> DocEditor<S> {
    /// Goes up when a style, the theme or the document changes, and with
    /// them [`DocEditor::styles`].
    pub fn styles_version(&self) -> u64 {
        self.core.styles_rev
    }

    /// Every style that is offered, with its look. For when
    /// [`DocEditor::styles_version`] has changed, not for every frame.
    pub fn styles(&self) -> Vec<StyleLook> {
        self.core.style_looks()
    }

    /// The operations that make a built-in style the document lacks.
    fn missing_style(&self, id: &str) -> Option<Vec<DocOp>> {
        let doc = &self.core.doc;
        if doc.styles.contains_key(id) {
            return Some(Vec::new());
        }
        let mut found = OFFERED.iter().filter_map(|n| doc.builtin_style(n));
        // Once it is in the document, only this keeps it in the ribbon, here
        // and in Word.
        let style = Style {
            in_gallery: true,
            ..found.find(|s| s.id == id)?
        };
        Some(vec![DocOp::SetStyle {
            id: id.into(),
            style: Some(style),
        }])
    }

    /// Gives the selected paragraphs, or the selected text, a style of
    /// [`DocEditor::styles`].
    pub fn use_style(&mut self, id: &str) -> bool {
        let Some(mut ops) = self.missing_style(id) else {
            return false;
        };
        let made = |o: &DocOp| match o {
            DocOp::SetStyle { style, .. } => style.as_ref().map(|s| s.kind),
            _ => None,
        };
        let kind = match ops.first().and_then(made) {
            Some(k) => k,
            None => self.core.doc.styles[id].kind,
        };
        if kind == StyleKind::Character {
            if !ops.is_empty() && self.apply_ops("Style", ops).is_err() {
                return false;
            }
            self.format_word("Style", &[CharProp::Style(Some(id.into()))]);
            return true;
        }
        ops.extend(self.core.track_formats(self.core.restyle(id)));
        self.apply_ops("Style", ops).is_ok()
    }

    /// The style of the paragraph at the caret looks like the paragraph.
    pub fn update_style(&mut self) -> bool {
        let at = self.core.ordered().0.block;
        let Ok(mut ops) = self.core.doc.update_style_from(at) else {
            return false;
        };
        // A list in the default style would number the whole document: it
        // stays with the paragraph.
        let mut default = false;
        for op in &mut ops {
            match op {
                DocOp::SetStyle {
                    id,
                    style: Some(style),
                } if style.is_default => {
                    let old = self.core.doc.styles.get(id);
                    let old = old.map_or((None, None), |s| (s.para.list, s.para.list_level));
                    (style.para.list, style.para.list_level) = old;
                    default = true;
                }
                DocOp::FormatParagraph { props, .. } if default => {
                    props.retain(|p| !matches!(p, ParaProp::List(_) | ParaProp::ListLevel(_)));
                }
                _ => {}
            }
        }
        self.apply_ops("Update style", ops).is_ok()
    }

    /// A new style that looks like the paragraph at the caret, which gets
    /// it. False when the name is empty, taken or has a comma.
    pub fn create_style(&mut self, name: &str) -> bool {
        let at = self.core.ordered().0.block;
        let Ok(style) = self.core.doc.style_from(at, name) else {
            return false;
        };
        let id = style.id.clone();
        let mut ops = vec![DocOp::SetStyle {
            id: id.clone(),
            style: Some(style),
        }];
        ops.extend(self.core.restyle(&id));
        self.apply_ops("New style", ops).is_ok()
    }

    pub fn rename_style(&mut self, id: &str, name: &str) -> bool {
        let ops = self.core.doc.rename_style(id, name);
        ops.is_ok_and(|ops| ops.is_empty() || self.apply_ops("Rename style", ops).is_ok())
    }

    /// Deletes a style; its text gets the style it was based on.
    pub fn delete_style(&mut self, id: &str) -> bool {
        let ops = self.core.doc.delete_style(id);
        ops.is_ok_and(|ops| self.apply_ops("Delete style", ops).is_ok())
    }

    /// Selects every paragraph after the caret that has the style, or the
    /// first in the text: goes from one to the next.
    pub fn next_with_style(&mut self, id: &str) -> bool {
        let at = self.core.sel.head.block;
        let doc = &self.core.doc;
        let default = doc.default_style(StyleKind::Paragraph).map(|s| &s.id);
        let has = |b: &&BlockId| {
            let p = doc.paragraph(**b);
            let style = p.and_then(|p| p.format.style.as_ref().or(default));
            style.is_some_and(|s| s == id)
        };
        let body = doc.body();
        let from = body.iter().position(|b| *b == at).map_or(0, |i| i + 1);
        let found = body[from..].iter().find(has);
        let Some(block) = found.or_else(|| body.iter().find(has)).copied() else {
            return false;
        };
        let end = doc.paragraph(block).map_or(0, |p| p.text.len());
        self.select_range(Pos::new(block, 0), Pos::new(block, end));
        true
    }

    // ---- Theme ----

    pub fn theme(&self) -> &Theme {
        &self.core.doc.theme
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.try_theme(None);
        if self.core.doc.theme != theme {
            let _ = self.apply_ops("Theme", vec![DocOp::SetTheme(Box::new(theme))]);
        }
    }

    /// Shows the pages with another theme, or with their own again. The
    /// document stays as it is.
    pub fn try_theme(&mut self, theme: Option<Theme>) {
        if self.core.shown_theme.as_deref() != theme.as_ref() {
            self.core.shown_theme = theme.map(Box::new);
            self.core.touch_all();
        }
    }
}
