//! The View tab: how the document is shown.

use gpui::{Context, Div, div, prelude::*};

use super::word::{Entry, WordMenu};
use super::{Shell, column, group};
use crate::actions::{ViewCommand, WordCommand};

const ZOOMS: [u16; 8] = [50, 75, 90, 100, 125, 150, 200, 300];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ViewMenu {
    Zoom,
}

impl Shell {
    pub(super) fn view_menu_items(&self, menu: ViewMenu) -> Vec<Entry> {
        use WordCommand as C;
        let s = self.word_ribbon.state;
        match menu {
            ViewMenu::Zoom => ZOOMS
                .iter()
                .map(|z| {
                    (
                        format!("{z}%").into(),
                        C::View(ViewCommand::Zoom(*z)),
                        s.zoom == *z,
                        None,
                    )
                })
                .collect(),
        }
    }

    pub(super) fn word_view_tab(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        use WordCommand as C;
        let zoom = self.word_ribbon.state.zoom;
        let step = |up: bool| match up {
            true => (zoom / 10 * 10 + 10).min(500),
            false => (zoom.div_ceil(10) * 10).saturating_sub(10).max(20),
        };
        let button = |id, name: &str, label, z: u16, cx: &mut Context<Self>| {
            self.word_button(
                id,
                name,
                label,
                (true, false),
                C::View(ViewCommand::Zoom(z)),
                cx,
            )
        };
        let zooms = div()
            .flex()
            .gap_1()
            .child(
                column()
                    .child(button("zoom-in", "plus", "Zoom In", step(true), cx))
                    .child(button("zoom-out", "minus", "Zoom Out", step(false), cx)),
            )
            .child(
                column()
                    .child(self.word_menu(
                        "zoom-list",
                        "search",
                        format!("{zoom}%"),
                        WordMenu::View(ViewMenu::Zoom),
                        cx,
                    ))
                    .child(button("zoom-100", "file-text", "Actual Size", 100, cx)),
            );
        bar.child(group("Zoom", zooms))
    }
}
