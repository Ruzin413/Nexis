//! The cover pages, drop caps and fancy text of the Insert tab.

use gpui::{AnyElement, IntoElement, ParentElement, Styled, div, px};

use super::pickers;
use super::ribbon::{Button, Choices, Entry};
use crate::actions::{WordCommand, WordObjectCommand as C, WordState};
use crate::theme::{self, rgb};

const PAGE: (f32, f32) = (76., 104.);

/// The designs in the order of [`C::Cover`].
const DESIGNS: [&str; 5] = ["Band", "Color Block", "Frame", "Night", "Plain"];

/// A piece of a small page: left, top, width and height in parts of it.
fn part([x, y, w, h]: [f32; 4], color: u32) -> gpui::Div {
    div()
        .absolute()
        .left(px(x * PAGE.0))
        .top(px(y * PAGE.1))
        .w(px(w * PAGE.0))
        .h(px(h * PAGE.1))
        .bg(rgb(color))
}

fn page(design: u8, colors: [u32; 12]) -> AnyElement {
    let [ink, paper, dark, _, accent, second, ..] = colors;
    const GREY: u32 = 0x9A_A0A6;
    let round = |at: [f32; 4], color| part(at, color).rounded_full();
    let parts = match design {
        0 => vec![
            part([0., 0., 0.27, 1.], accent),
            part([0.27, 0., 0.02, 1.], second),
            part([0.35, 0.46, 0.5, 0.05], dark),
            part([0.35, 0.53, 0.35, 0.02], GREY),
            part([0.35, 0.6, 0.15, 0.012], accent),
            part([0.35, 0.65, 0.25, 0.02], GREY),
        ],
        1 => vec![
            part([0., 0., 1., 0.52], accent),
            part([0.11, 0.39, 0.6, 0.06], paper),
            part([0.11, 0.57, 0.4, 0.025], dark),
            part([0.11, 0.88, 0.25, 0.02], GREY),
            part([0.67, 0.88, 0.22, 0.02], GREY),
        ],
        2 => vec![
            part([0.06, 0.05, 0.87, 0.89], paper)
                .border_1()
                .border_color(rgb(accent)),
            part([0.2, 0.38, 0.6, 0.05], accent),
            part([0.38, 0.47, 0.24, 0.01], accent),
            part([0.3, 0.52, 0.4, 0.02], dark),
            part([0.35, 0.85, 0.3, 0.02], GREY),
        ],
        3 => vec![
            part([0., 0., 1., 1.], dark),
            round([0.38, 0., 0.62, 0.45], accent).opacity(0.6),
            round([0.28, 0.25, 0.3, 0.22], second).opacity(0.65),
            part([0.11, 0.54, 0.6, 0.05], paper),
            part([0.11, 0.62, 0.35, 0.02], paper),
            part([0.11, 0.88, 0.25, 0.02], paper),
        ],
        _ => vec![
            part([0.12, 0.12, 0.18, 0.015], accent),
            part([0.12, 0.17, 0.7, 0.06], ink),
            part([0.12, 0.26, 0.45, 0.06], ink),
            part([0.12, 0.35, 0.35, 0.02], accent),
            part([0.12, 0.88, 0.25, 0.02], GREY),
        ],
    };
    div()
        .relative()
        .overflow_hidden()
        .w(px(PAGE.0))
        .h(px(PAGE.1))
        .bg(rgb(paper))
        .border_1()
        .border_color(rgb(theme::BORDER))
        .children(parts)
        .into_any_element()
}

pub(super) fn cover_button() -> Button {
    let act = WordCommand::Object;
    Button::new("cover-page", "file-text", "Cover Page")
        .big()
        .letters("V")
        .help("A first page with the title, the author and the date, before everything else.")
        .drop(move |shell, _| {
            let ribbon = &shell.word_ribbon;
            let has = ribbon.state.cover;
            let set = ribbon.state.colors;
            let set = set.and_then(|i| ribbon.catalog.colors.get(i));
            let colors = set.map_or(crate::colors::OFFICE, |s| s.1);
            let designs = (0u8..).zip(DESIGNS).map(move |(i, name)| {
                Entry::new(name)
                    .draw(move || page(i, colors))
                    .does(act(C::Cover(i)))
            });
            let rest = [
                Entry::line(),
                Entry::new("Remove Cover Page")
                    .enabled(has)
                    .does(act(C::RemoveCover)),
            ];
            Choices::new(designs.chain(rest)).tiles(3)
        })
}

/// Lines of text with a large letter: in them, beside them, or none.
fn cap(in_margin: Option<bool>) -> AnyElement {
    const GREY: u32 = 0x9A_A0A6;
    let lines = (0..6u8).map(|i| {
        let y = 0.12 + 0.14 * f32::from(i);
        let from = match in_margin {
            Some(false) if i < 3 => 0.42,
            _ => 0.2,
        };
        part([from, y, 0.92 - from, 0.03], GREY)
    });
    let letter = in_margin.map(|m| {
        let left = if m { 0.02 } else { 0.2 };
        div()
            .absolute()
            .left(px(left * PAGE.0))
            .top(px(0.03 * PAGE.1))
            .text_size(px(30.))
            .line_height(px(40.))
            .text_color(rgb(0x20_2124))
            .child("A")
    });
    div()
        .relative()
        .w(px(PAGE.0))
        .h(px(PAGE.1 * 0.85))
        .bg(rgb(0xFF_FFFF))
        .border_1()
        .border_color(rgb(theme::BORDER))
        .children(lines)
        .children(letter)
        .into_any_element()
}

pub(super) fn fancy_button() -> Button {
    let act = WordCommand::Object;
    Button::new("fancy-text", "sparkles", "Fancy Text")
        .letters("W")
        .help("Large letters with a gradient, a line or a shadow, for a heading: the selected words, or new ones.")
        .opens(pickers::fancy_styles(
            |shell| shell.word_ribbon.catalog.fancy.clone(),
            move |i| act(C::FancyText(i)).into(),
        ))
}

pub(super) fn drop_cap_button(s: &WordState) -> Button {
    let act = WordCommand::Object;
    Button::new("drop-cap", "drop-cap", "Drop Cap")
        .letters("RC")
        .help("Begin the paragraph with a large letter.")
        .enabled(s.can_drop_cap)
        .drop(move |shell, _| {
            let now = shell.word_ribbon.state.drop_cap;
            let looks = [
                ("None", None),
                ("In the Text", Some(false)),
                ("In the Margin", Some(true)),
            ];
            let looks = looks.map(|(name, how)| {
                Entry::new(name)
                    .draw(move || cap(how))
                    .on(now == how)
                    .does(act(C::DropCap(how)))
            });
            let rest = [
                Entry::line(),
                Entry::new("Options…").does(act(C::DropCapOptions)),
            ];
            Choices::new(looks.into_iter().chain(rest)).tiles(3)
        })
}
