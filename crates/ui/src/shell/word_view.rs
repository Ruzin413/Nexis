//! The View tab: how the document is shown.

use super::Shell;
use super::ribbon::{Button, Choices, Entry, Group};
use crate::actions::{
    HomeCommand, PageFit, TextView, ViewCommand as V, WordCommand as C, WordState,
};

const ZOOMS: [u16; 9] = [50, 75, 90, 100, 125, 150, 200, 300, 500];

/// The next round number above or below `zoom`.
fn step(zoom: u16, up: bool) -> u16 {
    match up {
        true => (zoom / 10 * 10 + 10).min(500),
        false => (zoom.div_ceil(10) * 10).saturating_sub(10).max(20),
    }
}

impl Shell {
    pub(super) fn word_view_groups(&self) -> Vec<Group> {
        let s = self.word_ribbon.state;
        vec![views(s), show(s), zoom(s), window(s)]
    }
}

fn views(s: WordState) -> Group {
    let view = |id, icon, name, letters, view, help: &'static str| {
        Button::new(id, icon, name)
            .letters(letters)
            .on(s.view == view)
            .help(help)
            .does(C::View(V::Show(view)))
    };
    Group::new("views", "Views", "book-text")
        .item(
            view(
                "view-read",
                "book-text",
                "Read",
                "F",
                TextView::Read,
                "Large columns that fill the window, one screen after the other. Nothing can be changed by accident. Esc goes back.",
            )
            .big(),
        )
        .item(
            view(
                "view-print",
                "file-text",
                "Print Layout",
                "P",
                TextView::Print,
                "Pages as they come out of the printer.",
            )
            .big(),
        )
        .items([
            view(
                "view-web",
                "globe",
                "Web Layout",
                "L",
                TextView::Web,
                "One long page as wide as the window.",
            ),
            view(
                "view-draft",
                "align-left",
                "Draft",
                "E",
                TextView::Draft,
                "Only the text, without margins, headers and footnotes. For writing.",
            ),
            view(
                "view-outline",
                "list-tree",
                "Outline",
                "U",
                TextView::Outline,
                "Headings as far in as their level. Fold away what is under them, and move or shift whole chapters.",
            ),
        ])
}

fn show(s: WordState) -> Group {
    Group::new("show", "Show", "panel-left").item(
        Button::new("navigation", "panel-left", "Navigation Pane")
            .big()
            .letters("K")
            .on(s.navigation)
            .help("The headings beside the page. A click goes to one, and dragging one moves its whole chapter.")
            .does(C::View(V::Navigation)),
    )
    .item(
        Button::new("ruler", "ruler", "Ruler")
            .letters("R")
            .on(s.ruler)
            .help("Drag margins, indents and tab stops above the page. A click on it sets a tab stop.")
            .does(C::View(V::Ruler)),
    )
    .item(
        Button::new("gridlines", "gridlines", "Gridlines")
            .letters("G")
            .on(s.grid)
            .help("Lines half a centimeter apart, to put pictures and shapes at. They are not printed.")
            .does(C::View(V::Grid)),
    )
    .item(
        Button::new("symbols-shown", "pilcrow", "Marks")
            .letters("M")
            .keys("Ctrl+Shift+8")
            .on(s.home.symbols)
            .help("Spaces, tabs, breaks and the ends of paragraphs. They are not printed.")
            .does(C::Home(HomeCommand::Symbols)),
    )
}

fn window(s: WordState) -> Group {
    Group::new("window", "Window", "split-window").item(
        Button::new("split-view", "split-window", "Split")
            .big()
            .letters("S")
            .keys("Ctrl+Alt+S")
            .on(s.split)
            .help("Two parts, to see two places of the document at once. Drag the bar between them; a double click on it makes one part again.")
            .does(C::View(V::Split)),
    )
}

fn zoom(s: WordState) -> Group {
    let button = |id, icon, name, command| Button::new(id, icon, name).does(C::View(command));
    let fit = |id, icon, name, letters, help: &'static str, fit| {
        button(id, icon, name, V::Fit(fit))
            .letters(letters)
            .help(help)
    };
    Group::new("zoom", "Zoom", "search")
        .item(
            Button::new("zoom-list", "search", format!("Zoom {}%", s.zoom))
                .big()
                .letters("Q")
                .help("How large the page is shown. Ctrl and the mouse wheel do the same.")
                .drop(move |_, _| {
                    Choices::new(ZOOMS.map(|z| {
                        Entry::new(format!("{z}%"))
                            .on(s.zoom == z)
                            .does(C::View(V::Zoom(z)))
                    }))
                }),
        )
        .item(
            button("zoom-100", "zoom-100", "Actual Size", V::Zoom(100))
                .big()
                .letters("J")
                .help("As large as on paper."),
        )
        .items([
            button("zoom-in", "plus", "Zoom In", V::Zoom(step(s.zoom, true)))
                .letters("I")
                .help("Show the page larger."),
            button(
                "zoom-out",
                "minus",
                "Zoom Out",
                V::Zoom(step(s.zoom, false)),
            )
            .letters("O")
            .help("Show the page smaller."),
        ])
        .split()
        .items([
            fit(
                "one-page",
                "fit-height",
                "One Page",
                "1",
                "The whole page in the window.",
                PageFit::Page,
            ),
            fit(
                "several-pages",
                "columns-2",
                "Several Pages",
                "N",
                "Whole pages side by side, as many as fit. Zoom out for more.",
                PageFit::Several,
            ),
            fit(
                "page-width",
                "fit-width",
                "Page Width",
                "W",
                "As large as the window is wide.",
                PageFit::Width,
            ),
        ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_go_to_round_numbers() {
        assert_eq!([100, 104, 500].map(|z| step(z, true)), [110, 110, 500]);
        assert_eq!([100, 104, 20].map(|z| step(z, false)), [90, 100, 20]);
    }
}
