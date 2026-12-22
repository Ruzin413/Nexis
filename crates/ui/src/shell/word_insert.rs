//! The Insert tab: what can be put into the text or on the page.

use super::ribbon::{Button, Choices, Entry, Group, OldMenu, Opens};
use super::word::WordMenu;
use super::word_refs::{bookmark_button, cross_reference_button, date_button, symbols_group};
use super::{Menu, Shell};
use crate::actions::{ReviewCommand, WordCommand as C, WordObjectCommand as O};

/// Shapes to draw: their names in the file and here.
const SHAPES: [(&str, &str); 15] = [
    ("line", "Line"),
    ("rect", "Rectangle"),
    ("roundRect", "Rounded Rectangle"),
    ("ellipse", "Oval"),
    ("triangle", "Triangle"),
    ("rtTriangle", "Right Triangle"),
    ("diamond", "Diamond"),
    ("hexagon", "Hexagon"),
    ("rightArrow", "Right Arrow"),
    ("leftArrow", "Left Arrow"),
    ("upArrow", "Up Arrow"),
    ("downArrow", "Down Arrow"),
    ("star5", "Star"),
    ("heart", "Heart"),
    ("wedgeRoundRectCallout", "Speech Bubble"),
];

pub(super) fn shape_choices(act: fn(&'static str) -> O) -> Choices {
    Choices::new(SHAPES.map(|(form, name)| Entry::new(name).does(C::Object(act(form)))))
}

impl Shell {
    pub(super) fn word_insert_groups(&self) -> Vec<Group> {
        let s = self.word_ribbon.state;
        vec![
            Group::new("pages", "Pages", "file-text").item(
                Button::new("page-break", "file-text", "Page Break")
                    .big()
                    .keys("Ctrl+Enter")
                    .letters("B")
                    .help("End this page here and go on at the top of the next.")
                    .does(C::PageBreak),
            ),
            Group::new("tables", "Tables", "table").item(
                Button::new("word-table", "table", "Table")
                    .big()
                    .letters("T")
                    .help("Put a table at the caret.")
                    .enabled(s.can_insert_table)
                    .opens(Opens::Old(OldMenu(Menu::Word(WordMenu::NewTable)))),
            ),
            Group::new("illustrations", "Illustrations", "image")
                .item(
                    Button::new("pictures", "image", "Pictures")
                        .big()
                        .letters("P")
                        .help("Put picture files into the text. Pasting them or dropping them on the page does the same.")
                        .does(C::Object(O::Pictures)),
                )
                .item(
                    Button::new("shapes", "square", "Shapes")
                        .big()
                        .letters("SH")
                        .help("Choose a shape and draw it on the page.")
                        .drop(|_, _| shape_choices(O::Draw)),
                ),
            Group::new("links", "Links", "external-link").item(
                Button::new("word-link", "external-link", "Link")
                    .big()
                    .keys("Ctrl+K")
                    .letters("I")
                    .help("Link the selected text to a page or a file.")
                    .does(C::Link),
            )
            .item(bookmark_button())
            .item(cross_reference_button()),
            Group::new("insert-comments", "Comments", "message-square").item(
                Button::new("insert-comment", "message-square-plus", "Comment")
                    .big()
                    .keys("Ctrl+Alt+M")
                    .letters("L")
                    .help("Say something about the selected text.")
                    .enabled(s.can_comment)
                    .does(C::Review(ReviewCommand::NewComment)),
            ),
            Group::new("header-footer", "Header & Footer", "align-top")
                .item(
                    Button::new("header", "align-top", "Header")
                        .big()
                        .letters("H")
                        .help("Write what stands at the top of every page.")
                        .does(C::Header),
                )
                .item(
                    Button::new("footer", "align-bottom", "Footer")
                        .big()
                        .letters("O")
                        .help("Write what stands at the bottom of every page.")
                        .does(C::Footer),
                )
                .item(
                    Button::new("page-number", "list-ordered", "Page Number")
                        .letters("NU")
                        .help("The number of the page, at the caret.")
                        .does(C::PageNumber),
                )
                .item(
                    Button::new("page-count", "copy", "Number of Pages")
                        .letters("NP")
                        .help("How many pages the document has, at the caret.")
                        .does(C::PageCount),
                )
                .item(
                    Button::new("close-header", "check", "Back to Text")
                        .keys("Esc")
                        .letters("NC")
                        .help("Go on with the text of the page.")
                        .does(C::CloseHeader),
                ),
            Group::new("insert-text", "Text", "type").item(
                Button::new("text-box", "type", "Text Box")
                    .big()
                    .letters("X")
                    .help("A box with text that can stand anywhere on the page.")
                    .does(C::Object(O::TextBox)),
            )
            .item(date_button()),
            symbols_group(),
        ]
    }
}
