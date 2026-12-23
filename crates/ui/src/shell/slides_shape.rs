//! What the ribbon has for a selected shape of a slide.

use gpui::{
    AnyElement, IntoElement, ParentElement, Styled, div, linear_color_stop, linear_gradient, px,
};

use super::ribbon::{Button, Choices, Entry};
use crate::actions::{SlideCommand as C, SlideHomeCommand as H};
use crate::colors::tinted;
use crate::theme::rgb;

/// The rows of the gallery of looks, as `ed_model::slides::QUICK_STYLES`.
const LOOKS: [&str; 11] = [
    "Colored Outline",
    "Colored Fill",
    "Light Outline, Colored Fill",
    "Subtle Effect",
    "Moderate Effect",
    "Intense Effect",
    "Transparent",
    "Transparent, Colored Outline",
    "Semitransparent, No Outline",
    "Plain Fill, No Outline",
    "Gradient Fill, No Outline",
];
const COLORS: usize = 7;

/// A small shape in one of the looks. `colors` are those of the theme.
fn sample(row: usize, column: usize, colors: &[u32; 12]) -> AnyElement {
    let color = if column == 0 {
        colors[0]
    } else {
        colors[3 + column]
    };
    let (dark, light) = (colors[0], colors[1]);
    let plain = |c: u32| Some((c, c));
    // What is inside, the line with its width, and the letters.
    let (fill, line, words) = match row {
        0 => (plain(light), Some((color, 1.5)), dark),
        1 => (plain(color), Some((tinted(color, -55), 1.5)), light),
        2 => (plain(color), Some((light, 2.)), light),
        3 => (
            Some((tinted(color, 45), tinted(color, 30))),
            Some((color, 1.)),
            dark,
        ),
        4 => (
            Some((tinted(color, 6), tinted(color, -10))),
            Some((color, 1.)),
            light,
        ),
        5 => (Some((tinted(color, 6), tinted(color, -10))), None, light),
        6 => (None, None, color),
        7 => (None, Some((color, 1.)), color),
        8 => (plain(tinted(color, 50)), None, light),
        9 => (plain(color), None, light),
        _ => (Some((tinted(color, 40), tinted(color, -33))), None, light),
    };
    let mut d = div()
        .flex()
        .items_center()
        .justify_center()
        .w(px(46.))
        .h(px(28.))
        .rounded(px(3.))
        .text_size(px(11.))
        .text_color(rgb(words))
        .child("Abc");
    if let Some((from, to)) = fill {
        d = match from == to {
            true => d.bg(rgb(from)),
            false => d.bg(linear_gradient(
                180.,
                linear_color_stop(rgb(from), 0.),
                linear_color_stop(rgb(to), 1.),
            )),
        };
    }
    if let Some((c, w)) = line {
        d = d.border(px(w)).border_color(rgb(c));
    }
    if row == 5 {
        d = d.shadow_sm();
    }
    d.into_any_element()
}

/// The gallery of looks for the selected shapes.
pub(super) fn quick_styles(letters: &'static str) -> Button {
    Button::new("quick-styles", "sparkles", "Shape Styles")
        .big()
        .letters(letters)
        .help("Fill, line and shadow that go together, in the colors of the theme.")
        .drop(|shell, _| {
            let state = &shell.slide_ribbon.state;
            let now = state.home.look;
            let colors = shell.slide_colors();
            let all = (0..LOOKS.len()).flat_map(|row| (0..COLORS).map(move |c| (row, c)));
            Choices::new(all.map(|(row, column)| {
                let name = match column {
                    0 => format!("{} - Dark", LOOKS[row]),
                    _ => format!("{} - Accent {column}", LOOKS[row]),
                };
                Entry::new(name)
                    .draw(move || sample(row, column, &colors))
                    .on(now == Some((row, column)))
                    .does(C::Home(H::Look(row, column)))
            }))
            .tiles(COLORS)
        })
}
