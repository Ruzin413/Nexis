//! The Design tab: the look of the whole document.

use gpui::{Context, Div, Stateful, div, prelude::*, px};

use super::word::WordMenu;
use super::{Menu, Shell, ShellEvent, column, enable, group};
use crate::actions::{DesignCommand, WordCommand};
use crate::theme::{self, rgb};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DesignMenu {
    Colors,
    Fonts,
}

impl Shell {
    pub(super) fn word_design_tab(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        let looks = column()
            .child(self.word_menu(
                "theme-colors",
                "paint-bucket",
                "Colors",
                WordMenu::Design(DesignMenu::Colors),
                cx,
            ))
            .child(self.word_menu(
                "theme-fonts",
                "type",
                "Fonts",
                WordMenu::Design(DesignMenu::Fonts),
                cx,
            ));
        bar.child(group("Theme", looks))
    }

    /// Sets of colours or fonts; the pages show the one under the mouse.
    pub(super) fn word_theme_entries(
        &self,
        menu: DesignMenu,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let catalog = self.word_ribbon.catalog.clone();
        let state = self.word_ribbon.state;
        let entry = |i: usize, on: bool, cx: &mut Context<Self>| {
            let (set, try_) = match menu {
                DesignMenu::Colors => (
                    WordCommand::Design(DesignCommand::Colors(i)),
                    WordCommand::Design(DesignCommand::TryColors(i)),
                ),
                _ => (
                    WordCommand::Design(DesignCommand::Fonts(i)),
                    WordCommand::Design(DesignCommand::TryFonts(i)),
                ),
            };
            enable(
                div()
                    .id(("word-theme", i))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .when(on, |d| d.bg(rgb(theme::PRESSED))),
                Some(self.word(set, cx)),
                rgb(theme::HOVER),
            )
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                // Leaving comes after entering the next one, too.
                if *over {
                    this.word_ribbon.trying = true;
                    cx.emit(ShellEvent::Word(try_));
                }
            }))
        };
        if menu == DesignMenu::Colors {
            let sets = catalog.colors.iter().enumerate();
            return sets
                .map(|(i, (name, colors))| {
                    // Dark and light text, then the accents.
                    let shown = colors[2..10].iter();
                    let swatches = shown.map(|c| div().size(px(14.)).bg(rgb(*c)));
                    entry(i, state.colors == Some(i), cx)
                        .child(div().flex().flex_none().children(swatches))
                        .child(name.clone())
                })
                .collect();
        }
        let sets = catalog.fonts.iter().enumerate();
        sets.map(|(i, (name, headings, text))| {
            entry(i, state.fonts == Some(i), cx).child(
                column()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(theme::MUTED))
                            .child(name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_family(headings.clone())
                            .child(headings.clone()),
                    )
                    .child(div().font_family(text.clone()).child(text.clone())),
            )
        })
        .collect()
    }

    /// Puts the document's own theme back once the list of others is
    /// closed.
    pub(super) fn word_end_try(&mut self, cx: &mut Context<Self>) {
        let open = matches!(
            self.menu,
            Some(Menu::Word(
                WordMenu::Design(DesignMenu::Colors) | WordMenu::Design(DesignMenu::Fonts)
            ))
        );
        if self.word_ribbon.trying && !open {
            self.word_ribbon.trying = false;
            cx.emit(ShellEvent::Word(WordCommand::Design(DesignCommand::EndTry)));
        }
    }
}
