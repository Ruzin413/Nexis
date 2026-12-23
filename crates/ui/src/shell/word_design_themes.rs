//! The gallery of whole themes, the effects, and the look for new documents.

use gpui::{AnyElement, IntoElement, ParentElement, SharedString, Styled, div, px, rgba};

use super::ribbon::{Button, Choices, Entry};
use super::word::{end_try, try_out};
use super::word_design::{act, choice};
use crate::actions::{DesignCommand as D, ThemeEffects, WordTheme};
use crate::theme::{self, rgb};

const WIDE: f32 = 124.0;
const HIGH: f32 = 72.0;

/// A small page in the colors and fonts of a theme.
pub(super) fn page(t: &WordTheme) -> AnyElement {
    let c = t.colors;
    let accents = c[4..10]
        .iter()
        .map(|c| div().flex_1().h(px(8.)).bg(rgb(*c)));
    let line = |font: &SharedString, size: f32, color: u32, words: &'static str| {
        let text = div()
            .text_size(px(size))
            .line_height(px(size * 1.25))
            .text_color(rgb(color))
            .whitespace_nowrap()
            .child(words);
        crate::fonts::lettered(font.clone(), text)
    };
    div()
        .flex()
        .flex_col()
        .justify_between()
        .overflow_hidden()
        .w(px(WIDE))
        .h(px(HIGH))
        .bg(rgb(c[1]))
        .border_1()
        .border_color(rgb(theme::BORDER))
        .child(
            div()
                .px(px(8.))
                .pt(px(4.))
                .child(line(&t.headings, 20., c[4], "Aa"))
                .child(line(&t.text, 12., c[0], "Text and more")),
        )
        .child(div().flex().children(accents))
        .into_any_element()
}

pub(super) fn themes_button() -> Button {
    Button::new("themes", "layout-template", "Themes")
        .big()
        .letters("TH")
        .help("Colors, fonts and effects that go together, for the whole document.")
        .drop(|shell, _| {
            let ribbon = &shell.word_ribbon;
            let now = ribbon.state.whole_theme;
            let themes = ribbon.catalog.themes.iter().enumerate();
            let tile = |(i, t): (usize, &WordTheme)| {
                let theme = t.clone();
                choice(t.name.clone(), now == Some(i), D::Theme(i)).draw(move || page(&theme))
            };
            let mut all: Vec<_> = themes.map(tile).collect();
            all.extend([
                Entry::line(),
                Entry::new("Browse for Themes…").does(act(D::BrowseTheme)),
                Entry::new("Save Current Theme…").does(act(D::SaveTheme)),
            ]);
            Choices::new(all).tiles(4).leave(end_try())
        })
}

/// A shape with the usual line and the strongest shadow of a set.
pub(super) fn lifted(e: &ThemeEffects, fill: u32, edge: u32) -> AnyElement {
    let shape = div()
        .absolute()
        .left(px(16.))
        .top(px(12.))
        .w(px(44.))
        .h(px(28.));
    // Soft edges in steps, from the widest.
    let shadow = e.shadow.into_iter().flat_map(|[x, y, soft, strong]| {
        let steps = if soft < 0.5 { 1 } else { 5 };
        (0..steps).map(move |i| {
            let out = soft * (0.5 - i as f32 / steps as f32);
            let alpha = (strong * 255. / steps as f32).round() as u32;
            div()
                .absolute()
                .left(px(16. + x - out))
                .top(px(12. + y - out))
                .w(px(44. + 2. * out))
                .h(px(28. + 2. * out))
                .rounded(px(out.max(0.)))
                .bg(rgba(alpha.min(255)))
        })
    });
    let parts: Vec<_> = shadow.collect();
    div()
        .relative()
        .w(px(76.))
        .h(px(52.))
        .children(parts)
        .child(
            shape
                .bg(rgb(edge))
                .p(px(e.line.clamp(0.5, 8.)))
                .child(div().size_full().bg(rgb(fill))),
        )
        .into_any_element()
}

pub(super) fn effects_button() -> Button {
    Button::new("theme-effects", "square", "Effects")
        .big()
        .letters("TE")
        .help("How thick the lines of shapes are and what shadows they have, unless a shape says so itself.")
        .drop(|shell, _| {
            let ribbon = &shell.word_ribbon;
            let now = ribbon.state.effects;
            let [fill, edge] = [ribbon.state.theme[4], ribbon.state.theme[3]];
            let sets = ribbon.catalog.effects.iter().enumerate();
            let tile = |(i, e): (usize, &ThemeEffects)| {
                let set = e.clone();
                choice(e.name.clone(), now == Some(i), D::Effects(i))
                    .draw(move || lifted(&set, fill, edge))
            };
            Choices::new(sets.map(tile).collect::<Vec<_>>())
                .tiles(4)
                .leave(end_try())
        })
}

pub(super) fn default_button() -> Button {
    Button::new("set-as-default", "check", "Set as Default")
        .big()
        .letters("SD")
        .help("New documents get the look of this one.")
        .does(act(D::AskDefault))
}
