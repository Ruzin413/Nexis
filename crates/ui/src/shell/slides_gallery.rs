//! Galleries of the presentation's ribbon: pictures beside each other, and
//! all of them in a list.

use std::rc::Rc;

use gpui::{AnyElement, Context, Div, MouseButton, SharedString, Stateful, div, prelude::*, px};

use super::ribbon::{Button, Choices, Entry, Group, tip};
use super::{DISABLED, Shell};
use crate::actions::SlideCommand;
use crate::names::Named;
use crate::theme::{self, rgb};

pub(super) const PICTURE: (f32, f32) = (56., 34.);
const SPACE: f32 = 70.;

pub(super) struct Tile {
    pub name: SharedString,
    /// Stands above this one and those after it in the list.
    pub heading: Option<&'static str>,
    pub help: &'static str,
    pub on: bool,
    pub enabled: bool,
    pub picture: Rc<dyn Fn() -> AnyElement>,
    pub command: SlideCommand,
}

impl Tile {
    pub(super) fn new(
        name: impl Into<SharedString>,
        picture: impl Fn() -> AnyElement + 'static,
        command: SlideCommand,
    ) -> Tile {
        Tile {
            name: name.into(),
            heading: None,
            help: "",
            on: false,
            enabled: true,
            picture: Rc::new(picture),
            command,
        }
    }
}

/// A picture made of boxes: left, top, width and height in parts of it,
/// and a color.
pub(super) fn boxes(parts: &[([f32; 4], u32)]) -> AnyElement {
    let (w, h) = PICTURE;
    let part = |([x, y, pw, ph], color): &([f32; 4], u32)| {
        div()
            .absolute()
            .left(px(x * w))
            .top(px(y * h))
            .w(px(pw * w))
            .h(px(ph * h))
            .bg(rgb(*color))
    };
    frame().children(parts.iter().map(part)).into_any_element()
}

pub(super) fn frame() -> Div {
    div()
        .relative()
        .overflow_hidden()
        .w(px(PICTURE.0))
        .h(px(PICTURE.1))
        .bg(gpui::white())
        .border_1()
        .border_color(rgb(theme::BORDER))
}

/// Puts the tiles and the button for the whole list into `group`.
pub(super) fn gallery(
    group: Group,
    id: &'static str,
    tiles: fn(&Shell) -> Vec<Tile>,
    all: Button,
) -> Group {
    gallery_of(&[7. * SPACE, 5. * SPACE, 3. * SPACE], group, id, tiles, all)
}

/// The same for a few tiles only.
pub(super) fn small_gallery(
    group: Group,
    id: &'static str,
    tiles: fn(&Shell) -> Vec<Tile>,
    all: Button,
) -> Group {
    gallery_of(&[4. * SPACE, 3. * SPACE, 2. * SPACE], group, id, tiles, all)
}

fn gallery_of(
    widths: &'static [f32],
    group: Group,
    id: &'static str,
    tiles: fn(&Shell) -> Vec<Tile>,
    all: Button,
) -> Group {
    group
        .own(widths, move |shell, width, _, cx| {
            strip(shell, id, tiles(shell), width, cx)
        })
        .item(all.big().drop(move |shell, _| list(tiles(shell))))
}

fn strip(
    shell: &Shell,
    id: &'static str,
    tiles: Vec<Tile>,
    width: f32,
    cx: &mut Context<Shell>,
) -> Div {
    let fit = ((width / SPACE) as usize).max(1);
    // The row with the chosen one.
    let at = tiles.iter().position(|t| t.on).unwrap_or(0);
    let first = at / fit * fit;
    let tiles = tiles.into_iter().enumerate().skip(first).take(fit);
    div()
        .flex()
        .items_center()
        .h_full()
        .children(tiles.map(|(i, t)| tile(shell, (id, i), t, cx)))
}

fn tile(
    shell: &Shell,
    id: (&'static str, usize),
    t: Tile,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let look = div()
        .id(id)
        .named(t.name.clone())
        .w(px(SPACE))
        .flex()
        .flex_col()
        .items_center()
        .gap_0p5()
        .py_1()
        .rounded_sm()
        .when(t.on, |d| d.bg(rgb(theme::PRESSED)))
        .child((t.picture)())
        .child(
            div()
                .w_full()
                .px_0p5()
                .text_size(px(11.))
                .text_center()
                .truncate()
                .child(t.name.clone()),
        )
        .tooltip(tip(t.name, "", t.help));
    if !t.enabled {
        return look.opacity(DISABLED);
    }
    look.cursor_pointer()
        .hover(|s| s.bg(rgb(theme::HOVER)))
        // The text on the slide keeps the keyboard.
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(shell.slide(t.command, cx))
}

/// A picture in a list of tiles with its name below it.
pub(super) fn named(picture: AnyElement, name: SharedString) -> AnyElement {
    let name = div().w_full().text_center().line_clamp(2).child(name);
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap_0p5()
        .w(px(SPACE))
        .text_size(px(11.))
        .child(picture)
        .child(name)
        .into_any_element()
}

pub(super) fn list(tiles: Vec<Tile>) -> Choices {
    let mut entries = Vec::new();
    for t in tiles {
        entries.extend(t.heading.map(Entry::heading));
        let (picture, name) = (t.picture, t.name.clone());
        entries.push(
            Entry::new(t.name)
                .help(t.help)
                .draw(move || named(picture(), name.clone()))
                .on(t.on)
                .enabled(t.enabled)
                .does(t.command),
        );
    }
    Choices::new(entries).tiles(6)
}
