//! The Design tab: the look of the whole document.

use gpui::{AnyElement, IntoElement, ParentElement, Styled, div, px};

use super::ribbon::{Button, Choices, Entry, Group};
use super::word::{end_try, try_out};
use super::word_design_themes::{default_button, effects_button, themes_button};
use super::{Shell, pickers};
use crate::actions::{DesignCommand as D, WATERMARKS, WordCommand};
use crate::color_picker::{Colors, Picked};
use crate::theme::{self, rgb};

const GREY: u32 = 0x9A_A0A6;

pub(super) fn act(command: D) -> WordCommand {
    WordCommand::Design(command)
}

/// An entry that shows on the page while the mouse is on it.
pub(super) fn choice(name: impl Into<gpui::SharedString>, on: bool, command: D) -> Entry {
    Entry::new(name)
        .on(on)
        .tries(try_out(act(command)))
        .does(act(command))
}

pub(super) fn swatches(colors: [u32; 12]) -> AnyElement {
    // Dark and light text, then the accents.
    let shown = colors.into_iter().skip(2).take(8);
    let boxes = shown.map(|c| div().size(px(14.)).bg(rgb(c)));
    div().flex().flex_none().children(boxes).into_any_element()
}

/// A small page with words behind its lines.
fn marked(text: &'static str, diagonal: bool) -> AnyElement {
    let line = |_: u8| div().h(px(2.)).mx_2().mt(px(9.)).bg(rgb(0xE3_E5E8));
    let words = match diagonal {
        // Letters on steps: what is drawn here cannot be turned.
        true => {
            let count = text.chars().count().max(1) as f32;
            let step = |(i, c): (usize, char)| {
                let at = (i as f32 + 0.5) / count;
                div()
                    .absolute()
                    .left(px(8. + at * 78.))
                    .top(px(84. - at * 78.))
                    .child(c.to_string())
            };
            let letters: Vec<_> = text.chars().enumerate().map(step).collect();
            div().absolute().inset_0().children(letters)
        }
        false => div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(text),
    };
    div()
        .relative()
        .overflow_hidden()
        .w(px(104.))
        .h(px(112.))
        .bg(rgb(0xFF_FFFF))
        .border_1()
        .border_color(rgb(theme::BORDER))
        .children((0..9).map(line))
        .child(
            words
                .text_size(px(12.))
                .line_height(px(14.))
                .text_color(rgb(GREY)),
        )
        .into_any_element()
}

fn watermark_button(has: bool) -> Button {
    Button::new("watermark", "droplet", "Watermark")
        .big()
        .letters("PW")
        .help("Large pale words behind the text of every page, such as CONFIDENTIAL.")
        .drop(move |_, _| {
            let mut entries = Vec::new();
            for (diagonal, name) in [(true, "Diagonal"), (false, "Straight")] {
                entries.push(Entry::heading(name));
                entries.extend((0..).zip(WATERMARKS).map(|(i, text)| {
                    let command = D::Watermark { text: i, diagonal };
                    Entry::new(text)
                        .draw(move || marked(text, diagonal))
                        .does(act(command))
                }));
            }
            entries.extend([
                Entry::line(),
                Entry::new("Own Words…").does(act(D::AskWatermark)),
                Entry::new("Remove Watermark")
                    .enabled(has)
                    .does(act(D::NoWatermark)),
            ]);
            Choices::new(entries).tiles(3)
        })
}

impl Shell {
    pub(super) fn word_design_groups(&self) -> Vec<Group> {
        let s = self.word_ribbon.state;
        let theme = Group::new("theme", "Theme", "paint-bucket")
            .item(themes_button())
            .item(
                Button::new("theme-colors", "paint-bucket", "Colors")
                    .big()
                    .letters("TC")
                    .help("The colors of the theme: everything that uses them changes along.")
                    .drop(|shell, _| {
                        let ribbon = &shell.word_ribbon;
                        let now = ribbon.state.colors;
                        let sets = ribbon.catalog.colors.iter().enumerate();
                        let entry = |(i, (name, colors)): (usize, &(_, [u32; 12]))| {
                            let colors = *colors;
                            choice(
                                gpui::SharedString::clone(name),
                                now == Some(i),
                                D::Colors(i),
                            )
                            .draw(move || swatches(colors))
                        };
                        Choices::new(sets.map(entry).collect::<Vec<_>>()).leave(end_try())
                    }),
            )
            .item(
                Button::new("theme-fonts", "type", "Fonts")
                    .big()
                    .letters("TF")
                    .help("The fonts of the theme, one for headings and one for text.")
                    .drop(|shell, _| {
                        let ribbon = &shell.word_ribbon;
                        let now = ribbon.state.fonts;
                        let sets = ribbon.catalog.fonts.iter().enumerate();
                        let entry = |(i, (name, headings, text)): (usize, &(_, _, _))| {
                            let headings = gpui::SharedString::clone(headings);
                            let text = gpui::SharedString::clone(text);
                            let look = move || {
                                let line = |size, font: &gpui::SharedString| {
                                    let name = div().text_size(px(size)).child(font.clone());
                                    crate::fonts::lettered(font.clone(), name)
                                };
                                div()
                                    .w(px(130.))
                                    .overflow_hidden()
                                    .child(line(15., &headings))
                                    .child(line(12., &text))
                                    .into_any_element()
                            };
                            choice(gpui::SharedString::clone(name), now == Some(i), D::Fonts(i))
                                .draw(look)
                        };
                        Choices::new(sets.map(entry).collect::<Vec<_>>()).leave(end_try())
                    }),
            )
            .item(effects_button());
        let styles = Group::new("design-styles", "Styles", "pilcrow")
            .item(
                Button::new("style-sets", "book-text", "Style Set")
                    .big()
                    .letters("SE")
                    .help("Another look for all titles and headings at once.")
                    .drop(|shell, _| {
                        let ribbon = &shell.word_ribbon;
                        let now = ribbon.state.style_set;
                        let sets = ribbon.catalog.style_sets.iter().enumerate();
                        let entry = |(i, name): (usize, &gpui::SharedString)| {
                            choice(name.clone(), now == Some(i), D::StyleSet(i))
                        };
                        Choices::new(sets.map(entry).collect::<Vec<_>>()).leave(end_try())
                    }),
            )
            .item(
                Button::new("para-spacing", "line-spacing", "Paragraph Spacing")
                    .big()
                    .letters("PS")
                    .help("The space between lines and paragraphs in the whole document.")
                    .drop(|shell, _| {
                        let ribbon = &shell.word_ribbon;
                        let now = ribbon.state.para_spacing;
                        let sets = ribbon.catalog.para_spacings.iter().enumerate();
                        let entry = |(i, name): (usize, &gpui::SharedString)| {
                            choice(name.clone(), now == Some(i), D::ParaSpacing(i))
                        };
                        Choices::new(sets.map(entry).collect::<Vec<_>>()).leave(end_try())
                    }),
            )
            .item(default_button());
        let page = Group::new("page-background", "Page Background", "file-text")
            .item(watermark_button(s.watermark))
            .item(
                Button::new("page-color", "paint-bucket", "Page Color")
                    .big()
                    .letters("PC")
                    .help("The color of the paper on the screen. It is not printed.")
                    .opens(pickers::colors(
                        |shell| {
                            let s = shell.word_ribbon.state;
                            Colors::new(s.theme, s.page_color).clear("No color")
                        },
                        |picked| {
                            Some(match picked {
                                Picked::Choose(paint) => act(D::PageColor(paint)).into(),
                                Picked::Try(paint) => try_out(act(D::PageColor(paint))),
                                Picked::Leave => end_try(),
                            })
                        },
                    )),
            )
            .item(
                Button::new("page-borders", "square", "Page Borders")
                    .big()
                    .letters("PB")
                    .on(s.page_borders)
                    .help("A line around the pages.")
                    .does(act(D::AskBorders)),
            );
        vec![theme, styles, page]
    }
}
