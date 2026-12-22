//! What the Design tab does: the theme's colours and fonts.

use ed_model::doc::{COLOR_SETS, FONT_SETS, Theme};
use ed_ui::actions::DesignCommand;
use gpui::{Context, Window};

use super::DocumentView;

fn colors(theme: &Theme, i: usize) -> Option<Theme> {
    let (name, colors) = COLOR_SETS.get(i)?;
    Some(theme.with_colors(name, *colors))
}

fn fonts(theme: &Theme, i: usize) -> Option<Theme> {
    let (name, headings, text) = FONT_SETS.get(i)?;
    Some(theme.with_fonts(name, headings, text))
}

impl DocumentView {
    pub(super) fn design_command(
        &mut self,
        command: DesignCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use DesignCommand as D;
        let Some(e) = self.word_mut() else { return };
        let theme = match command {
            D::Colors(i) | D::TryColors(i) => colors(e.theme(), i),
            D::Fonts(i) | D::TryFonts(i) => fonts(e.theme(), i),
            D::EndTry => None,
        };
        match command {
            D::TryColors(_) | D::TryFonts(_) | D::EndTry => {
                e.try_theme(theme);
                cx.notify();
            }
            D::Colors(_) | D::Fonts(_) => {
                self.word_edit(window, cx, |e| {
                    if let Some(theme) = theme {
                        e.set_theme(theme);
                    }
                });
            }
        }
    }
}
