//! The Design tab.

use gpui::{Context, Div, prelude::*};

use super::slides::{SlideMenu};
use super::{Shell, column, group};

impl Shell {
    pub(super) fn design_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        let themes = column()
            .gap_0p5()
            .child(self.slide_menu(
                "theme-colors",
                "paintbrush",
                "Colours",
                SlideMenu::Colors,
                cx,
            ))
            .child(self.slide_menu("theme-fonts", "type", "Fonts", SlideMenu::Fonts, cx));
        let background = column()
            .gap_0p5()
            .child(self.slide_menu(
                "background",
                "paint-bucket",
                "This Slide",
                SlideMenu::Background,
                cx,
            ))
            .child(self.slide_menu(
                "background-all",
                "layout-template",
                "All Slides",
                SlideMenu::BackgroundAll,
                cx,
            ));
        bar.child(group("Themes", themes))
            .child(group("Background", background))
    }
}
