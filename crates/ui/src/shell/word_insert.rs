//! The Insert tab: what can be put into the text or on the page.

use super::pickers;
use super::ribbon::{Button, Group, OldMenu, Opens};
use super::word::WordMenu;
use super::word_refs::{
    bookmark_button, cross_reference_button, date_button, quick_parts_button, symbols_group,
};
use super::{Menu, Shell};
use crate::actions::{ReviewCommand, WordCommand as C, WordObjectCommand as O};

impl Shell {
    pub(super) fn word_insert_groups(&self) -> Vec<Group> {
        let s = self.word_ribbon.state;
        vec![
            Group::new("pages", "Pages", "file-text")
            .item(super::word_objects_cover::cover_button())
            .item(
                Button::new("page-break", "file-text", "Page Break")
                    .big()
                    .keys("Ctrl+Enter")
                    .letters("B")
                    .help("End this page here and go on at the top of the next.")
                    .does(C::PageBreak),
            )
            .item(super::word_header::blank_page()),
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
                        .help("Lines, boxes, arrows, stars and more. Drag on the page to draw one.")
                        .opens(pickers::shapes(true, |pick| C::Object(O::Draw(pick)).into())),
                )
                .item(
                    Button::new("icons", "star", "Icons")
                        .big()
                        .letters("NC")
                        .help("Small pictures that take any color and stay sharp at every size.")
                        .opens(pickers::icons(|name| C::Object(O::Icon(name)).into())),
                )
                .item(
                    Button::new("diagram", "network", "Diagram")
                        .big()
                        .letters("M")
                        .help("Steps, cycles, trees and more, drawn from a list: the selected paragraphs, or one you type.")
                        .opens(pickers::diagrams(|kind| C::Object(O::Diagram(kind)).into())),
                )
                .item(
                    Button::new("word-chart", "chart-column", "Chart")
                        .big()
                        .letters("C")
                        .help("Columns, lines, pies and more, with their numbers in a small sheet.")
                        .does(C::Object(O::Chart)),
                )
                .item(super::word_objects_special::screen_button()),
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
            super::word_header::insert_group(&s),
            Group::new("insert-text", "Text", "type").item(
                Button::new("text-box", "type", "Text Box")
                    .big()
                    .letters("X")
                    .help("A box with text that can stand anywhere on the page.")
                    .does(C::Object(O::TextBox)),
            )
            .item(quick_parts_button())
            .item(super::word_objects_cover::fancy_button())
            .item(super::word_objects_cover::drop_cap_button(&s))
            .item(super::word_objects_special::signature_button())
            .item(super::word_objects_special::object_button())
            .item(date_button()),
            symbols_group().item(super::equation::button(super::word::equation, "Alt+=")),
        ]
    }
}
