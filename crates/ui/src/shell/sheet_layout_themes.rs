//! Themes, Colors, Fonts and Effects of a spreadsheet. The lists are those
//! of documents; the mouse on an entry shows it on the sheet.

use gpui::{IntoElement, ParentElement, SharedString, Styled, div, px};

use super::Shell;
use super::ribbon::{Act, Button, Choices, Entry, Group};
use super::word_design::swatches;
use super::word_design_themes::{lifted, page};
use crate::actions::{PageCommand, SheetCommand, SheetDesign};

fn act(command: PageCommand) -> Act {
    SheetCommand::Page(command).into()
}

fn choice(name: &SharedString, on: bool, design: SheetDesign) -> Entry {
    Entry::new(name.clone())
        .on(on)
        .tries(act(PageCommand::TryDesign(Some(design))))
        .does(act(PageCommand::Design(design)))
}

fn list(entries: Vec<Entry>) -> Choices {
    Choices::new(entries).leave(act(PageCommand::TryDesign(None)))
}

pub(super) fn themes_group() -> Group {
    Group::new("sheet-themes", "Themes", "layout-template")
        .item(
            Button::new("sheet-theme", "layout-template", "Themes")
                .big()
                .letters("TH")
                .help("Colors, fonts and effects that go together, for the whole workbook.")
                .drop(|shell: &Shell, _| {
                    let now = shell.sheet_format.page.design.theme;
                    let themes = shell.word_ribbon.catalog.themes.iter().enumerate();
                    let mut all: Vec<Entry> = themes
                        .map(|(i, t)| {
                            let theme = t.clone();
                            choice(&t.name, now == Some(i), SheetDesign::Theme(i))
                                .draw(move || page(&theme))
                        })
                        .collect();
                    all.extend([
                        Entry::line(),
                        Entry::new("Browse for Themes…").does(act(PageCommand::BrowseTheme)),
                        Entry::new("Save Current Theme…").does(act(PageCommand::SaveTheme)),
                    ]);
                    list(all).tiles(4)
                }),
        )
        .item(
            Button::new("sheet-theme-colors", "paint-bucket", "Colors")
                .letters("TC")
                .help("The colors of the theme: cells, tables, charts and shapes that use them change along.")
                .drop(|shell: &Shell, _| {
                    let now = shell.sheet_format.page.design.colors;
                    let sets = shell.word_ribbon.catalog.colors.iter().enumerate();
                    list(
                        sets.map(|(i, (name, colors))| {
                            let colors = *colors;
                            choice(name, now == Some(i), SheetDesign::Colors(i))
                                .draw(move || swatches(colors))
                        })
                        .collect(),
                    )
                }),
        )
        .item(
            Button::new("sheet-theme-fonts", "type", "Fonts")
                .letters("TF")
                .help("The fonts of the theme, one for headings and one for cells.")
                .drop(|shell: &Shell, _| {
                    let now = shell.sheet_format.page.design.fonts;
                    let sets = shell.word_ribbon.catalog.fonts.iter().enumerate();
                    list(
                        sets.map(|(i, (name, headings, text))| {
                            let (headings, text) = (headings.clone(), text.clone());
                            choice(name, now == Some(i), SheetDesign::Fonts(i)).draw(move || {
                                let line = |size, font: &SharedString| {
                                    let text = div().text_size(px(size)).child(font.clone());
                                    crate::fonts::lettered(font.clone(), text)
                                };
                                div()
                                    .w(px(130.))
                                    .overflow_hidden()
                                    .child(line(15., &headings))
                                    .child(line(12., &text))
                                    .into_any_element()
                            })
                        })
                        .collect(),
                    )
                }),
        )
        .item(
            Button::new("sheet-theme-effects", "square", "Effects")
                .letters("TE")
                .help("How thick the lines of shapes are and what shadows they have, unless a shape says so itself.")
                .drop(|shell: &Shell, _| {
                    let design = &shell.sheet_format.page.design;
                    let (now, [fill, edge]) = (design.effects, design.sample);
                    let sets = shell.word_ribbon.catalog.effects.iter().enumerate();
                    list(
                        sets.map(|(i, e)| {
                            let set = e.clone();
                            choice(&e.name, now == Some(i), SheetDesign::Effects(i))
                                .draw(move || lifted(&set, fill, edge))
                        })
                        .collect(),
                    )
                    .tiles(4)
                }),
        )
}
