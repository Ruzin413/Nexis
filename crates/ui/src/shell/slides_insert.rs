//! The presentation's Insert tab.

use gpui::{Context, Div, div, prelude::*};

use super::slides::{SlideMenu};
use super::{Menu, Shell, big, column, group};
use crate::actions::{NewShape, SlideCommand};

impl Shell {
    pub(super) fn slide_insert_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        use SlideCommand as C;
        let s = &self.slide_ribbon.state;
        let table = Menu::Slides(SlideMenu::Table);
        let tables = div()
            .flex()
            .gap_1()
            .child(
                column()
                    .child(big(
                        "insert-table",
                        "table",
                        "Table",
                        Some(self.toggle_menu(table, cx)),
                    ))
                    .children(self.menu_list(table, cx)),
            )
            .child(self.slide_menu_if(
                s.in_table,
                "edit-table",
                "table",
                "Rows & Columns",
                SlideMenu::TableEdit,
                cx,
            ));
        let pictures = div()
            .flex()
            .gap_1()
            .child(big(
                "picture-file",
                "image",
                "Picture",
                Some(self.slide(C::Picture, cx)),
            ))
            .child(self.slide_button(
                "crop",
                "scissors",
                "Crop",
                (s.picture_selected, s.cropping),
                C::ToggleCrop,
                cx,
            ));
        let shape = |id, name: &str, label, shape, cx: &mut Context<Self>| {
            self.slide_button(id, name, label, (true, false), C::Insert(shape), cx)
        };
        let shapes = div()
            .flex()
            .gap_1()
            .child(big(
                "text-box",
                "type",
                "Text Box",
                Some(self.slide(C::Insert(NewShape::TextBox), cx)),
            ))
            .child(
                column()
                    .gap_0p5()
                    .child(shape(
                        "shape-rect",
                        "rectangle-horizontal",
                        "Rectangle",
                        NewShape::Rect,
                        cx,
                    ))
                    .child(shape(
                        "shape-round",
                        "rectangle-rounded",
                        "Rounded",
                        NewShape::RoundRect,
                        cx,
                    )),
            )
            .child(
                column()
                    .gap_0p5()
                    .child(shape(
                        "shape-ellipse",
                        "circle",
                        "Ellipse",
                        NewShape::Ellipse,
                        cx,
                    ))
                    .child(shape("shape-line-new", "minus", "Line", NewShape::Line, cx)),
            );
        let link = big(
            "link",
            "external-link",
            "Link",
            s.can_link.then(|| self.slide(C::EditLink, cx)),
        );
        bar.child(group("Tables", tables))
            .child(group("Pictures", pictures))
            .child(group("Shapes", shapes))
            .child(group("Links", link))
    }
}
