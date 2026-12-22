//! The tab of the Slide Master view, which is there while that view is open.

use super::Shell;
use super::ribbon::{Button, Choices, Entry, Group};
use crate::actions::{MasterCommand as M, PlaceKind, SlideCommand as C, SlideViewCommand as V};

pub(super) const MASTER_TAB: usize = 9;

fn button(id: &'static str, icon: &'static str, name: &'static str, command: M) -> Button {
    Button::new(id, icon, name).does(C::View(V::Master(command)))
}

const PLACES: [(PlaceKind, &str, &str); 6] = [
    (PlaceKind::Content, "Content", "layout-template"),
    (PlaceKind::Text, "Text", "type"),
    (PlaceKind::Picture, "Picture", "image"),
    (PlaceKind::Chart, "Chart", "chart-column"),
    (PlaceKind::Table, "Table", "table"),
    (PlaceKind::Media, "Media", "play"),
];

/// The button of the View tab.
pub(super) fn open(shown: bool) -> Button {
    let command = if shown { M::Close } else { M::Open };
    button("view-master", "panel-top", "Slide Master", command)
        .big()
        .letters("M")
        .help("Change the look and the layouts that all slides share, once for all of them.")
        .on(shown)
}

impl Shell {
    pub(super) fn slide_master_groups(&self) -> Vec<Group> {
        let now = self.slide_ribbon.state.view.master.clone();
        let s = now.unwrap_or_default();
        let layout = !s.master;
        let edit = Group::new("edit-master", "Edit Master", "panel-top").items([
            button("insert-layout", "plus", "Insert Layout", M::InsertLayout)
                .big()
                .letters("IL")
                .help("Add a layout with a title after this one. New slides can take it at once."),
            button("copy-layout", "copy-plus", "Duplicate", M::Duplicate)
                .letters("D")
                .help("Add a copy of this layout to change.")
                .enabled(layout),
            button("rename-layout", "pen-line", "Rename", M::Rename)
                .letters("RN")
                .help("Give this layout or master a name."),
            button("delete-layout", "trash-2", "Delete", M::Delete)
                .letters("DE")
                .help("Take this layout away. Layouts that slides use stay.")
                .enabled(s.can_delete),
        ]);
        let edit = edit.last_to_fold();
        let places = Group::new("master-layout", "Master Layout", "layout-template").items([
            Button::new("insert-place", "layout-template", "Insert Placeholder")
                .big()
                .letters("PH")
                .help("Add a place for text, pictures or other content to this layout.")
                .enabled(layout)
                .drop(|_, _| {
                    Choices::new(PLACES.map(|(kind, name, icon)| {
                        Entry::new(name)
                            .icon(icon)
                            .does(C::View(V::Master(M::Placeholder(kind))))
                    }))
                }),
            button("master-title", "panel-top", "Title", M::Title)
                .letters("T")
                .help("Whether this layout has a title.")
                .on(s.title)
                .enabled(layout),
            button("master-footers", "panel-bottom", "Footers", M::Footers)
                .letters("F")
                .help("Whether this layout has places for the date, the footer and the number.")
                .on(s.footers)
                .enabled(layout),
            button(
                "master-hide",
                "eye-off",
                "Hide Background Graphics",
                M::HideShapes,
            )
            .letters("G")
            .help("Leave the pictures and shapes of the master off this layout.")
            .on(s.hidden_shapes)
            .enabled(layout),
        ]);
        let places = places.last_to_fold();
        let close = Group::new("close-master", "Close", "x").item(
            button("close-master-view", "x", "Close Master View", M::Close)
                .big()
                .letters("C")
                .help("Back to the slides."),
        );
        let close = close.last_to_fold();
        let mut all = vec![edit, places];
        // Themes, colors, fonts and backgrounds are the same as for slides.
        all.extend(self.slide_design_groups());
        all.push(close);
        all
    }

    /// Shows the tab of the view when it opens, and the one before when it
    /// closes.
    pub(super) fn follow_master_view(&mut self, was_open: bool) {
        let open = self.slide_ribbon.state.view.master.is_some();
        if open && !was_open {
            self.slide_ribbon.before_master = self.tab;
            self.tab = MASTER_TAB;
        } else if was_open && !open && self.tab == MASTER_TAB {
            self.tab = self.slide_ribbon.before_master;
        }
        if open != was_open {
            self.menu = None;
        }
    }
}
