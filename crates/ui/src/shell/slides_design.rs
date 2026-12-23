//! The Design tab.

use gpui::{AnyElement, div, prelude::*, px};

use super::Shell;
use super::ribbon::{Button, Choices, Entry, Group};
use super::slides::background;
use super::slides_gallery::{PICTURE, Tile, frame, gallery, small_gallery};
use crate::actions::{FONT_THEMES, SLIDE_SIZES, SlideCommand as C, SlideDesignCommand as D};
use crate::theme::rgb;

/// The background, a letter in the text's color, and the accents.
fn picture(colors: [u32; 12], font: &'static str) -> AnyElement {
    let accents = colors[4..10].iter().map(|c| {
        let w = (PICTURE.0 - 10.) / 6.;
        div().w(px(w)).h(px(6.)).bg(rgb(*c))
    });
    frame()
        .bg(rgb(colors[1]))
        .p(px(4.))
        .flex()
        .flex_col()
        .justify_between()
        .child(crate::fonts::lettered(
            font,
            div()
                .text_size(px(14.))
                .line_height(px(16.))
                .text_color(rgb(colors[2]))
                .child("Aa"),
        ))
        .child(div().flex().children(accents))
        .into_any_element()
}

fn themes(shell: &Shell) -> Vec<Tile> {
    let s = &shell.slide_ribbon.state;
    s.themes
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let (colors, font) = (t.colors, t.font);
            let mut tile = Tile::new(t.name, move || picture(colors, font), C::Theme(i));
            tile.on = s.theme == Some(i);
            tile.help = "Colors and fonts for all slides.";
            tile
        })
        .collect()
}

const VARIANTS: [&str; 4] = ["Variant 1", "Variant 2", "Variant 3", "Variant 4"];

fn variants(shell: &Shell) -> Vec<Tile> {
    let s = &shell.slide_ribbon.state.design;
    let font = "Segoe UI";
    let all = s.variants.iter().flatten().enumerate();
    all.map(|(i, colors)| {
        let colors = *colors;
        let look = move || picture(colors, font);
        let mut tile = Tile::new(VARIANTS[i], look, C::Design(D::Variant(i)));
        tile.on = s.variant == Some(i);
        tile.help = "The same theme on a lighter or darker background.";
        tile
    })
    .collect()
}

fn sizes(shell: &Shell) -> Choices {
    let now = shell.slide_ribbon.state.design.size;
    let known = SLIDE_SIZES.iter().map(|(name, numbers, size)| {
        Entry::new(*name)
            .help(*numbers)
            .on(*size == now)
            .does(C::Design(D::Size(size.0, size.1)))
    });
    let own = !SLIDE_SIZES.iter().any(|s| s.2 == now);
    let ask = Entry::new("Custom Size…")
        .on(own)
        .does(C::Design(D::AskSize));
    Choices::new(known.chain([Entry::line(), ask]))
}

fn backgrounds(all: bool) -> Choices {
    let entries = background(all).into_iter();
    Choices::new(entries.map(|(name, command, color)| {
        let e = Entry::new(name).does(command);
        match color {
            Some(c) => e.swatch(c),
            None => e,
        }
    }))
}

impl Shell {
    pub(super) fn slide_design_groups(&self) -> Vec<Group> {
        let themes = gallery(
            Group::new("themes", "Themes", "paintbrush"),
            "theme",
            themes,
            Button::new("theme-list", "paintbrush", "All Themes")
                .letters("H")
                .help("Colors and fonts that go together, for all slides."),
        );
        let variants = small_gallery(
            Group::new("variants", "Variants", "variants"),
            "variant",
            variants,
            Button::new("variant-list", "variants", "All Variants")
                .letters("V")
                .help("The theme on lighter and darker backgrounds."),
        );
        let size = Group::new("slide-size", "Customize", "page-size").item(
            Button::new("slide-size", "page-size", "Slide Size")
                .big()
                .letters("S")
                .help("How wide and high all slides are. What is on them follows.")
                .drop(|shell, _| sizes(shell)),
        );
        let parts = Group::new("theme-parts", "Parts of the Theme", "type")
            .item(
                Button::new("theme-colors", "paintbrush", "Colors")
                    .letters("TC")
                    .help("Other colors for the whole presentation; the fonts stay.")
                    .drop(|shell, _| {
                        let s = &shell.slide_ribbon.state;
                        Choices::new(s.themes.iter().enumerate().map(|(i, t)| {
                            let colors = t.colors;
                            Entry::new(t.name)
                                .draw(move || picture(colors, "Segoe UI"))
                                .on(s.colors == Some(i))
                                .does(C::ThemeColors(i))
                        }))
                        .tiles(3)
                    }),
            )
            .item(
                Button::new("theme-fonts", "type", "Fonts")
                    .letters("TF")
                    .help("Other fonts for headings and text; Devanagari keeps its own.")
                    .drop(|shell, _| {
                        let now = shell.slide_ribbon.state.fonts;
                        Choices::new(FONT_THEMES.iter().enumerate().map(|(i, name)| {
                            Entry::new(*name).on(now == Some(i)).does(C::ThemeFonts(i))
                        }))
                    }),
            );
        let back = Group::new("slide-background", "Background", "paint-bucket")
            .item(
                Button::new("background", "paint-bucket", "This Slide")
                    .big()
                    .letters("B")
                    .help("A color, two colors or a picture behind this slide.")
                    .drop(|_, _| backgrounds(false)),
            )
            .item(
                Button::new("background-all", "layout-template", "All Slides")
                    .big()
                    .letters("G")
                    .help("A color, two colors or a picture behind every slide.")
                    .drop(|_, _| backgrounds(true)),
            );
        if self.slide_ribbon.state.view.master.is_some() {
            return vec![themes, variants, parts, back];
        }
        vec![themes, variants, parts, size, back]
    }
}
