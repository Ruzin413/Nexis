//! The presentation's View tab.

use gpui::{Context, Div, prelude::*};

use super::{Shell, column, group};
use crate::actions::{SlideCommand};

impl Shell {
    pub(super) fn slide_view_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        use SlideCommand as C;
        let s = self.slide_ribbon.state.clone();
        let button = |id, name: &str, label, on, command, cx: &mut Context<Self>| {
            self.slide_button(id, name, label, (true, on), command, cx)
        };
        let views = column()
            .gap_0p5()
            .child(button(
                "view-sorter",
                "layout-template",
                "Slide Sorter",
                s.sorter,
                C::ToggleSorter,
                cx,
            ))
            .child(button(
                "view-notes",
                "file-text",
                "Notes",
                s.notes,
                C::ToggleNotes,
                cx,
            ));
        let show = column()
            .gap_0p5()
            .child(button(
                "view-grid",
                "borders",
                "Grid",
                s.grid,
                C::ToggleGrid,
                cx,
            ))
            .child(button(
                "view-guides",
                "align-middle",
                "Guides",
                s.guides,
                C::ToggleGuides,
                cx,
            ));
        bar.child(group("Views", views))
            .child(group("Show", show))
    }
}
