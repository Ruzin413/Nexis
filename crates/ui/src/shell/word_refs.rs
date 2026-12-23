//! The References tab: contents, notes and what refers to other places, and
//! the buttons on the Insert tab that belong to them.

use super::Shell;
use super::pickers;
use super::ribbon::{Act, Button, Choices, Entry, Group};
use crate::actions::{PROPERTIES, QuickParts, RefsCommand as R, WordCommand as C};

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

pub(super) fn quick_parts_button() -> Button {
    Button::new("quick-parts", "layout-template", "Quick Parts")
        .letters("Q")
        .help("Text that you use again and again: save it once, then put it into any document.")
        .drop(|_, cx| {
            let names = cx.try_global::<QuickParts>().cloned().unwrap_or_default().0;
            let mut all = Vec::new();
            if !names.is_empty() {
                all.push(Entry::heading("Your Parts"));
            }
            all.extend(names.into_iter().enumerate().map(|(i, name)| {
                Entry::new(name)
                    .icon("file-text")
                    .does(C::Refs(R::QuickPart(i)))
            }));
            all.push(
                Entry::new("Save Selection...")
                    .icon("plus")
                    .keys("Alt+F3")
                    .does(C::Refs(R::SavePart)),
            );
            all.push(
                Entry::new("Rename or Delete...")
                    .icon("settings")
                    .does(C::Refs(R::Parts)),
            );
            all.push(Entry::heading("About This Document"));
            all.extend(
                PROPERTIES
                    .into_iter()
                    .enumerate()
                    .map(|(i, name)| Entry::new(name).does(C::Refs(R::Property(i)))),
            );
            Choices::new(all)
        })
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
                    Button::new("add-text", "list-tree", "Add Text")
                        .letters("A")
                        .help("Show this paragraph in the table of contents, or no more.")
                        .drop(|_, _| {
                            let entry = |name: &str, level| {
                                Entry::new(name.to_string()).does(C::Refs(R::AddText(level)))
                            };
                            Choices::new([
                                entry("Do Not Show in Table of Contents", None),
                                entry("Level 1", Some(1)),
                                entry("Level 2", Some(2)),
                                entry("Level 3", Some(3)),
                            ])
                        }),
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
                )
                .item(
                    Button::new("next-note", "arrow-right", "Next Footnote")
                        .letters("O")
                        .help("Go to the next number of a footnote in the text.")
                        .does(C::Refs(R::NextFootnote))
                        .drop(|_, _| {
                            Choices::new([
                                Entry::new("Next footnote").does(C::Refs(R::NextFootnote)),
                                Entry::new("Previous footnote").does(C::Refs(R::PreviousFootnote)),
                                Entry::new("Next endnote").does(C::Refs(R::NextEndnote)),
                                Entry::new("Previous endnote").does(C::Refs(R::PreviousEndnote)),
                            ])
                        }),
                )
                .item(
                    Button::new("note-numbers", "hash", "Numbering")
                        .letters("Q")
                        .help("How footnotes and endnotes are numbered: 1, 2, 3, letters, Roman or Nepali numbers.")
                        .does(C::Refs(R::NoteNumbers)),
                ),
            Group::new("sources-group", "Citations & Bibliography", "book-text")
                .item(
                    Button::new("citation", "book-text", "Insert Citation")
                        .big()
                        .letters("C")
                        .help("Name the book, article or web page that the text uses, such as (Rai, 2020).")
                        .does(C::Refs(R::Citation)),
                )
                .item(
                    Button::new("sources", "book-lookup", "Manage Sources")
                        .letters("M")
                        .help("All sources of this document: add, correct or delete them.")
                        .does(C::Refs(R::Sources)),
                )
                .item(
                    Button::new("cite-style", "type", "Style")
                        .letters("L")
                        .help("How citations and the bibliography are written.")
                        .drop(move |_, _| {
                            let styles = ["APA", "MLA", "Chicago (author, date)"];
                            Choices::new(styles.into_iter().enumerate().map(|(i, name)| {
                                Entry::new(name)
                                    .on(i == s.review.cite_style)
                                    .does(C::Refs(R::CiteStyle(i)))
                            }))
                        }),
                )
                .item(
                    Button::new("bibliography", "list", "Bibliography")
                        .letters("B")
                        .help("List all sources from A to Z, at the caret.")
                        .does(C::Refs(R::Bibliography)),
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
            Group::new("authorities-group", "Table of Authorities", "scales")
                .item(
                    Button::new("mark-citation", "scales", "Mark Citation")
                        .big()
                        .keys("Alt+Shift+I")
                        .letters("I")
                        .help("List the selected law or judgment in the table of authorities, with its pages.")
                        .does(C::Refs(R::MarkCitation)),
                )
                .item(
                    Button::new("authorities", "list", "Insert Table of Authorities")
                        .letters("Z")
                        .help("List the laws and judgments that the text cites with their pages, at the caret.")
                        .does(C::Refs(R::Authorities)),
                ),
        ]
    }
}
