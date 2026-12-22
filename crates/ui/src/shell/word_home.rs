//! What the Home tab has for Word: lists, paragraphs, styles and finding.

use gpui::{Context, Div, FontWeight, Stateful, div, prelude::*, px};

use super::word::{Entry, WordMenu, plain};
use super::{Menu, Shell, button, column, enable, group, icon, tool_button};
use crate::actions::{
    BULLETS, FormatCommand, MULTILEVELS, NUMBERINGS, ParaAlign, WordCommand, WordList, WordStyle,
};
use crate::theme::{self, rgb};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HomeMenu {
    Bullets,
    Numbers,
    Levels,
    Styles,
}

/// The name of a style in its look, no larger than `most`.
fn looking_like(s: &WordStyle, most: f32) -> Div {
    div()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .font_family(s.font.clone())
        .text_size(px((s.size * 1.1).clamp(11., most)))
        .text_color(rgb(s.color.unwrap_or(theme::TEXT)))
        .when(s.bold, |d| d.font_weight(FontWeight::BOLD))
        .when(s.italic, |d| d.italic())
        .when(s.underline, |d| d.underline())
        .child(s.name.clone())
}

impl Shell {
    pub(super) fn word_paragraph_group(&self, cx: &mut Context<Self>) -> Div {
        use FormatCommand as F;
        let f = self.format.clone();
        let align = |this: &Self, id, name, a: ParaAlign, cx: &mut Context<Self>| {
            this.format_button(id, name, f.align == a, F::Align(a), cx)
        };
        group(
            "Paragraph",
            column()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .gap_0p5()
                        .child(self.format_button("bullets", "list", f.bullets, F::Bullets, cx))
                        .child(self.word_list_menu("bullet-kinds", HomeMenu::Bullets, cx))
                        .child(self.format_button(
                            "numbers",
                            "list-ordered",
                            f.numbers,
                            F::Numbers,
                            cx,
                        ))
                        .child(self.word_list_menu("number-kinds", HomeMenu::Numbers, cx))
                        .child(self.menu_button(
                            "levels",
                            "list-tree",
                            Menu::Word(WordMenu::Home(HomeMenu::Levels)),
                            cx,
                        ))
                        .child(tool_button(
                            "outdent",
                            "indent-less",
                            Some(self.format(F::Indent(false), cx)),
                        ))
                        .child(tool_button(
                            "indent",
                            "indent-more",
                            Some(self.format(F::Indent(true), cx)),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .gap_0p5()
                        .child(align(self, "left", "align-left", ParaAlign::Left, cx))
                        .child(align(self, "center", "align-center", ParaAlign::Center, cx))
                        .child(align(self, "right", "align-right", ParaAlign::Right, cx))
                        .child(align(
                            self,
                            "justify",
                            "align-justify",
                            ParaAlign::Justify,
                            cx,
                        ))
                        .child(self.menu_button("spacing", "line-spacing", Menu::Spacing, cx)),
                ),
        )
    }

    /// Find and the format painter, on the Home tab.
    pub(super) fn word_editing_group(&self, cx: &mut Context<Self>) -> Div {
        use WordCommand as C;
        let on = self.word_ribbon.state.painting;
        let button = |id, name: &str, label, on, command, cx: &mut Context<Self>| {
            self.word_button(id, name, label, (true, on), command, cx)
        };
        group(
            "Editing",
            column()
                .child(button("find", "search", "Find", false, C::Find, cx))
                .child(button("replace", "type", "Replace", false, C::Replace, cx))
                .child(button(
                    "word-painter",
                    "paintbrush",
                    "Format Painter",
                    on,
                    C::FormatPainter,
                    cx,
                )),
        )
    }

    pub(super) fn home_menu_items(&self, menu: HomeMenu) -> Vec<Entry> {
        // Drawn with their looks.
        if menu == HomeMenu::Styles {
            return Vec::new();
        }
        let list = |label: &str, l: WordList| plain(label.to_string(), WordCommand::List(l));
        let s = self.word_ribbon.state;
        let mut out: Vec<Entry> = match menu {
            HomeMenu::Bullets => (0..)
                .zip(&BULLETS)
                .map(|(i, (b, name))| list(&format!("{b}   {name}"), WordList::Bullet(i)))
                .collect(),
            HomeMenu::Numbers => (0..)
                .zip(&NUMBERINGS)
                .map(|(i, name)| list(name, WordList::Number(i)))
                .collect(),
            _ => (0..)
                .zip(&MULTILEVELS)
                .map(|(i, name)| list(name, WordList::Levels(i)))
                .collect(),
        };
        if menu == HomeMenu::Levels {
            match s.numbered_headings {
                true => out.push(list(
                    "Headings without numbers",
                    WordList::Headings { devanagari: false },
                )),
                false => out.extend([
                    list(
                        "Number the headings: 1   1.1   1.1.1",
                        WordList::Headings { devanagari: false },
                    ),
                    list(
                        "Number the headings: १   १.१   १.१.१",
                        WordList::Headings { devanagari: true },
                    ),
                ]),
            }
        }
        if menu == HomeMenu::Numbers && s.list == Some(true) {
            out.extend([
                list("Start again at 1", WordList::Restart),
                list("Go on from the list before", WordList::Continue),
                list("Start at...", WordList::StartAt),
            ]);
        }
        if s.list.is_some() {
            out.push(list("No list", WordList::Remove));
        }
        out
    }

    /// The arrow beside a list button, which opens its list.
    pub(super) fn word_list_menu(
        &self,
        id: &'static str,
        menu: HomeMenu,
        cx: &mut Context<Self>,
    ) -> Div {
        let menu = Menu::Word(WordMenu::Home(menu));
        let arrow = button(id, Some(self.toggle_menu(menu, cx)))
            .flex()
            .items_center()
            .justify_center()
            .w(px(14.))
            .h(px(26.))
            .child(icon("chevron-down", 12., theme::MUTED));
        column().child(arrow).children(self.menu_list(menu, cx))
    }

    /// The first styles as cards, the rest in a list.
    pub(super) fn word_styles_group(&self, cx: &mut Context<Self>) -> Div {
        let catalog = self.word_ribbon.catalog.clone();
        let here = self.word_ribbon.state.style;
        let offered = catalog.styles.iter().enumerate().filter(|s| s.1.in_gallery);
        let mut shown: Vec<(usize, &WordStyle)> = offered.take(4).collect();
        // The one in use is always among them.
        if let Some(i) = here
            && let Some(s) = catalog.styles.get(i)
            && !shown.iter().any(|s| s.0 == i)
        {
            shown.pop();
            shown.push((i, s));
        }
        let cards = shown.into_iter().map(|(i, s)| {
            let color = if here == Some(i) {
                theme::WORD
            } else {
                theme::BORDER
            };
            let card = enable(
                div()
                    .id(("word-style-card", i))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(88.))
                    .h(px(50.))
                    .px_1()
                    .overflow_hidden()
                    .rounded_sm()
                    .border_1()
                    .border_color(rgb(color))
                    .bg(rgb(theme::SURFACE)),
                Some(self.word(WordCommand::Style(i), cx)),
                rgb(theme::HOVER),
            );
            card.child(looking_like(s, 18.))
        });
        let more = Menu::Word(WordMenu::Home(HomeMenu::Styles));
        group(
            "Styles",
            div().flex().gap_1().children(cards).child(
                column()
                    .child(
                        button("more-styles", Some(self.toggle_menu(more, cx)))
                            .flex()
                            .items_center()
                            .h(px(50.))
                            .px_0p5()
                            .child(icon("chevron-down", 14., theme::TEXT)),
                    )
                    .children(self.menu_list(more, cx)),
            ),
        )
    }

    /// Every style of the ribbon, and what can be done with styles.
    pub(super) fn word_style_entries(&self, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let here = self.word_ribbon.state.style;
        let entry = |id: usize, on: bool, command: WordCommand, cx: &mut Context<Self>| {
            enable(
                div()
                    .id(("word-style", id))
                    .flex()
                    .items_center()
                    .min_w(px(200.))
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .when(on, |d| d.bg(rgb(theme::PRESSED))),
                Some(self.word(command, cx)),
                rgb(theme::HOVER),
            )
        };
        let styles = self.word_ribbon.catalog.styles.iter().enumerate();
        let mut out: Vec<Stateful<Div>> = styles
            .filter(|s| s.1.in_gallery)
            .map(|(i, s)| {
                entry(i, here == Some(i), WordCommand::Style(i), cx).child(looking_like(s, 22.))
            })
            .collect();
        let pane = match self.word_ribbon.state.style_pane {
            true => "Hide the styles pane",
            false => "All styles in a pane",
        };
        let more = [
            (
                "Update the style to match the paragraph",
                WordCommand::UpdateStyle,
            ),
            ("New style from the paragraph...", WordCommand::NewStyle),
            (pane, WordCommand::StylePane),
        ];
        for (i, (label, command)) in more.into_iter().enumerate() {
            let first = i == 0;
            let item = entry(100_000 + i, false, command, cx).child(label);
            out.push(item.when(first, |d| d.border_t_1().border_color(rgb(theme::BORDER))));
        }
        out
    }
}
