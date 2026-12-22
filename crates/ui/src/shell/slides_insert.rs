//! The presentation's Insert tab.

use super::ribbon::{Button, Choices, Entry, Group, OldMenu, Opens};
use super::slides::SlideMenu;
use super::{Menu, Shell, pickers};
use crate::actions::{InsertCommand, NewShape, SlideChartCommand as Chart, SlideCommand};

/// A list made before there was [`super::ribbon`].
fn old(menu: SlideMenu) -> Opens {
    Opens::Old(OldMenu(Menu::Slides(menu)))
}

impl Shell {
    pub(super) fn slide_insert_groups(&self) -> Vec<Group> {
        use InsertCommand as I;
        use SlideCommand as C;
        let s = &self.slide_ribbon.state;
        let tables = Group::new("tables", "Tables", "table")
            .item(
                Button::new("insert-table", "table", "Table")
                    .big()
                    .letters("T")
                    .help("Choose how many rows and columns the table gets.")
                    .opens(old(SlideMenu::Table)),
            )
            .item(
                Button::new("edit-table", "table", "Rows & Columns")
                    .help("Add or delete rows and columns of the table.")
                    .enabled(s.in_table)
                    .opens(old(SlideMenu::TableEdit)),
            );
        let pictures = Group::new("pictures", "Pictures", "image")
            .item(
                Button::new("picture-file", "image", "Picture")
                    .big()
                    .letters("P")
                    .help("Put a picture from a file on the slide.")
                    .does(C::Picture),
            )
            .item(
                Button::new("crop", "scissors", "Crop")
                    .help("Drag the edges of the picture to cut parts away.")
                    .enabled(s.picture_selected)
                    .on(s.cropping)
                    .does(C::ToggleCrop),
            );
        let shapes = Group::new("shapes", "Shapes", "square")
            .item(
                Button::new("shapes", "square", "Shapes")
                    .big()
                    .letters("SH")
                    .help("Lines, boxes, arrows, stars and more. Drag on the slide to draw one.")
                    .opens(pickers::shapes(true, |pick| {
                        C::Place(I::Shape(pick)).into()
                    })),
            )
            .item(
                Button::new("icons", "star", "Icons")
                    .big()
                    .letters("NC")
                    .help("Small pictures that take the colors of the slides.")
                    .opens(pickers::icons(|name| C::Place(I::Icon(name)).into())),
            )
            .item(
                Button::new("change-shape", "refresh", "Change Shape")
                    .letters("ES")
                    .help("Give the selected shape another form; its text and colors stay.")
                    .enabled(s.insert.shape)
                    .opens(pickers::shapes(false, |pick| {
                        C::Place(I::ChangeShape(pick.preset)).into()
                    })),
            )
            .item(
                Button::new("arrows", "arrow-right", "Arrows")
                    .letters("AR")
                    .help("Arrows at the ends of the selected line.")
                    .enabled(s.insert.line.is_some())
                    .drop(|shell, _| {
                        let now = shell.slide_ribbon.state.insert.line;
                        let entry = |name, on: [bool; 2]| {
                            Entry::new(name)
                                .on(now == Some(on))
                                .does(C::Place(I::Arrows(on)))
                        };
                        Choices::new([
                            entry("None", [false, false]),
                            entry("At the Start", [true, false]),
                            entry("At the End", [false, true]),
                            entry("At Both Ends", [true, true]),
                        ])
                    }),
            );
        let charts = Group::new("charts", "Charts", "chart-column")
            .item(
                Button::new("chart", "chart-column", "Chart")
                    .big()
                    .letters("C")
                    .help("Columns, lines, pies and more, with their numbers in a small sheet.")
                    .does(C::Chart(Chart::Insert)),
            )
            .item(
                Button::new("chart-kind", "chart-line", "Kind of Chart")
                    .letters("CK")
                    .help("Draw the selected chart as another kind; its numbers stay.")
                    .enabled(s.insert.chart)
                    .does(C::Chart(Chart::Kind)),
            )
            .item(
                Button::new("chart-numbers", "table", "Edit Data")
                    .letters("CD")
                    .help("The numbers of the selected chart in a small sheet below the slide.")
                    .enabled(s.insert.chart)
                    .does(C::Chart(Chart::Numbers)),
            );
        let links = Group::new("links", "Links", "external-link")
            .item(
                Button::new("link", "external-link", "Link")
                    .big()
                    .keys("Ctrl+K")
                    .letters("I")
                    .help("Link the selected text or shape to a web page, an address or a slide.")
                    .enabled(s.can_link)
                    .does(C::EditLink),
            )
            .item(
                Button::new("action", "play", "Action")
                    .big()
                    .letters("K")
                    .help("What a click on the shape does in the slide show.")
                    .enabled(s.insert.action)
                    .does(C::Place(I::Action)),
            );
        let comments = Group::new("comments", "Comments", "message-square-plus").item(
            Button::new("insert-comment", "message-square-plus", "Comment")
                .big()
                .letters("L")
                .help("Write a remark about the slide or the selected shape.")
                .does(C::Review(crate::actions::SlideReviewCommand::NewComment)),
        );
        let text = Group::new("text", "Text", "type")
            .item(
                Button::new("text-box", "type", "Text Box")
                    .big()
                    .letters("X")
                    .help("Drag on the slide to draw a box for text, or click for the usual size.")
                    .does(C::Insert(NewShape::TextBox)),
            )
            .item(
                Button::new("header-footer", "panel-bottom", "Header & Footer")
                    .big()
                    .letters("H")
                    .help("Date, slide number and a line of text at the edge of the slides.")
                    .does(C::Place(I::HeaderFooter)),
            )
            .item(
                Button::new("date-time", "calendar", "Date & Time")
                    .letters("D")
                    .help("Today's date in the text or at the edge of the slides.")
                    .does(C::Place(I::DateTime)),
            )
            .item(
                Button::new("slide-number", "hash", "Slide Number")
                    .letters("SN")
                    .help("The slide's number in the text or at the edge of the slides.")
                    .does(C::Place(I::SlideNumber)),
            )
            .item(
                Button::new("symbol", "omega", "Symbol")
                    .letters("U")
                    .help("Signs that are not on the keyboard, found by name.")
                    .enabled(s.editing)
                    .opens(pickers::symbols(|text| C::Place(I::Symbol(text)).into())),
            );
        vec![tables, pictures, shapes, charts, links, comments, text]
    }
}
