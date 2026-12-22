//! The References tab: contents, notes and what refers to other places, and
//! the buttons on the Insert tab that belong to them.

use super::Shell;
use super::pickers;
use super::ribbon::{Act, Button, Group};
use crate::actions::{RefsCommand as R, WordCommand as C};

pub(super) fn bookmark_button() -> Button {
    Button::new("bookmark", "bookmark", "Bookmark")
        .keys("Ctrl+Shift+F5")
        .letters("K")
        .help("Give the selected text a name, to link or refer to it and to find it again.")
        .does(C::Refs(R::Bookmark))
}

pub(super) fn cross_reference_button() -> Button {
    Button::new("cross-reference", "cross-reference", "Cross-reference")
        .letters("RF")
        .help("Refer to a heading, a figure or another place, such as \"see page 4\". It stays right when the place moves.")
        .does(C::Refs(R::CrossReference))
}

pub(super) fn date_button() -> Button {
    Button::new("date-time", "calendar", "Date & Time")
        .keys("Alt+Shift+D")
        .letters("D")
        .help("Write today's date or the time, in English or Nepali.")
        .does(C::Refs(R::DateTime))
}

pub(super) fn symbols_group() -> Group {
    Group::new("symbols", "Symbols", "omega").item(
        Button::new("symbol", "omega", "Symbol")
            .big()
            .letters("U")
            .help("Signs that are not on the keyboard. Find them by name.")
            .opens(pickers::symbols(|symbol| {
                Act::run(move |shell, window, cx| {
                    for c in symbol.chars() {
                        shell.act(&C::Refs(R::Symbol(c)).into(), window, cx);
                    }
                })
            })),
    )
}

impl Shell {
    pub(super) fn word_refs_groups(&self) -> Vec<Group> {
        let s = self.word_ribbon.state;
        vec![
            Group::new("contents-group", "Table of Contents", "list")
                .item(
                    Button::new("contents", "list", "Table of Contents")
                        .big()
                        .letters("T")
                        .help("List the headings with their pages, at the caret.")
                        .does(C::Refs(R::Contents)),
                )
                .item(
                    Button::new("update-fields", "refresh", "Update All")
                        .big()
                        .keys("F9")
                        .letters("U")
                        .help("Bring contents, captions, references, dates and the index up to date.")
                        .does(C::Refs(R::UpdateFields)),
                ),
            Group::new("notes-group", "Footnotes", "superscript")
                .item(
                    Button::new("footnote", "superscript", "Footnote")
                        .big()
                        .keys("Ctrl+Alt+F")
                        .letters("F")
                        .help("A note at the bottom of this page.")
                        .enabled(s.can_note)
                        .does(C::Refs(R::Footnote)),
                )
                .item(
                    Button::new("endnote", "superscript", "Endnote")
                        .keys("Ctrl+Alt+D")
                        .letters("E")
                        .help("A note at the end of the document.")
                        .enabled(s.can_note)
                        .does(C::Refs(R::Endnote)),
                ),
            Group::new("captions-group", "Captions", "captions")
                .item(
                    Button::new("caption", "captions", "Caption")
                        .big()
                        .letters("P")
                        .help("A line with a number, such as \"Figure 1\", by the picture or table that is selected.")
                        .does(C::Refs(R::Caption)),
                )
                .item(
                    Button::new("figures", "list", "Table of Figures")
                        .letters("G")
                        .help("List the captions with their pages, at the caret.")
                        .does(C::Refs(R::Figures)),
                )
                .item(cross_reference_button()),
            Group::new("index-group", "Index", "index-mark")
                .item(
                    Button::new("mark-entry", "index-mark", "Mark Entry")
                        .big()
                        .keys("Alt+Shift+X")
                        .letters("N")
                        .help("List the selected word in the index at the end, with its pages.")
                        .does(C::Refs(R::MarkEntry)),
                )
                .item(
                    Button::new("index", "list", "Insert Index")
                        .letters("X")
                        .help("Put the index at the caret: everything that is marked, from A to Z.")
                        .does(C::Refs(R::Index)),
                ),
        ]
    }
}
