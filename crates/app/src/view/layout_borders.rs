//! The dialog for lines around paragraphs and the colour behind them.

use ed_editor::rich::{DocEditor, ParaFrame};
use ed_model::doc::{Color, PageBorder};
use ed_ui::color_picker::Colors;
use ed_ui::colors::Paint;
use ed_ui::dialog::{Dialog, Input, Row};

use super::AppShaper;
use super::design::LINES;
use super::layout_dialogs::Ask;

/// In the order of [`ParaFrame::lines`].
const SIDES: [(&str, &str); 5] = [
    ("top", "Top"),
    ("left", "Left"),
    ("bottom", "Bottom"),
    ("right", "Right"),
    ("between", "Between paragraphs"),
];

fn paint(color: Option<u32>) -> Paint {
    color.map_or(Paint::Clear, Paint::Rgb)
}

pub(super) fn ask(e: &DocEditor<AppShaper>) -> Ask {
    let old = e.para_frame();
    let theme = e.theme().colors;
    let is_new = old.lines.iter().all(Option::is_none);
    let first = old.lines.iter().flatten().next().copied();
    let first = first.unwrap_or_default();
    let line = LINES.iter().position(|l| l.1 == first.line);
    let shade = old.shading.as_ref().map(|c| e.doc().color_rgb(c));
    let space = |sides: [usize; 2], usual: f64| {
        let line = sides.iter().find_map(|s| old.lines[*s]);
        line.map_or(usual, |l| f64::from(l.space))
    };
    let mut checks = SIDES
        .iter()
        .zip(old.lines)
        .map(|((id, name), side)| Input::check(id, *name, side.is_some()));
    let borders = [
        Row::of("Lines", checks.by_ref().take(4)),
        Row::of("", checks),
        Row::new(
            "Kind",
            Input::choice("line", LINES.map(|l| l.0), line.unwrap_or(0)),
        ),
        Row::new(
            "Width",
            Input::points("width", f64::from(first.width) / 8.0)
                .range(0.25, 12.0)
                .step(0.25),
        ),
        Row::new(
            "Color",
            Input::color(
                "color",
                Colors::new(theme, paint(first.color)).clear("Automatic"),
            ),
        ),
        Row::new(
            "Distance above and below",
            Input::points("high", space([0, 2], 1.0)).range(0.0, 31.0),
        ),
        Row::new(
            "Distance at the sides",
            Input::points("wide", space([1, 3], 4.0)).range(0.0, 31.0),
        ),
    ];
    let shading = [
        Row::new(
            "Color",
            Input::color("shade", Colors::new(theme, paint(shade)).clear("None")),
        ),
        Row::note("The color goes behind the whole paragraph, up to its lines."),
    ];
    let dialog = Dialog::new("Borders and Shading")
        .page("Borders", borders)
        .page("Shading", shading);
    Ask::new(dialog, "This document cannot be changed.", move |form| {
        let number = |id, usual: f64| form.number(id).unwrap_or(usual);
        let one = |side: usize| PageBorder {
            line: match form.chosen("line") {
                // One of pictures stays until another is chosen.
                Some(0) if line.is_none() && !is_new => first.line,
                i => LINES[i.unwrap_or(0).min(LINES.len() - 1)].1,
            },
            width: (number("width", 0.5) * 8.0).round().clamp(2.0, 96.0) as u8,
            space: match side {
                1 | 3 => number("wide", 4.0),
                _ => number("high", 1.0),
            }
            .round()
            .clamp(0.0, 31.0) as u8,
            color: form.paint("color").rgb(&theme),
            shadow: first.shadow,
        };
        let shade_now = form.paint("shade").rgb(&theme);
        let new = ParaFrame {
            lines: std::array::from_fn(|i| form.is_on(SIDES[i].0).then(|| one(i))),
            shading: match shade_now == shade {
                // A colour of the theme stays one.
                true => old.shading.clone(),
                false => shade_now.map(Color::Rgb),
            },
        };
        Ok(Box::new(move |e| e.set_para_frame(&new)))
    })
}
