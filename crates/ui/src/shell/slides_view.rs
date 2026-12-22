//! The presentation's View tab.

use super::Shell;
use super::ribbon::{Button, Group};
use crate::actions::SlideCommand;

impl Shell {
    pub(super) fn slide_view_groups(&self) -> Vec<Group> {
        use SlideCommand as C;
        let s = &self.slide_ribbon.state;
        let views = Group::new("views", "Views", "layout-template").items([
            Button::new("view-sorter", "layout-template", "Slide Sorter")
                .big()
                .letters("I")
                .help("See all slides small, to put them in order.")
                .on(s.sorter)
                .does(C::ToggleSorter),
            Button::new("view-notes", "file-text", "Notes")
                .letters("PN")
                .help("Write what you want to say below the slide.")
                .on(s.notes)
                .does(C::ToggleNotes),
        ]);
        let show = Group::new("show", "Show", "borders").items([
            Button::new("view-grid", "borders", "Grid")
                .letters("G")
                .help("Lines to place shapes by; they are not in the slide show.")
                .on(s.grid)
                .does(C::ToggleGrid),
            Button::new("view-guides", "align-middle", "Guides")
                .letters("A")
                .help("Two lines you can drag; shapes snap to them.")
                .on(s.guides)
                .does(C::ToggleGuides),
        ]);
        vec![views, show]
    }
}
