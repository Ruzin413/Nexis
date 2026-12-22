//! Ribbon controls only the presentation has: shape styles, arranging, and
//! the Design tab.

use gpui::{Context, Div, SharedString, Stateful, div, prelude::*, px, rgb};

use super::{Menu, SHAPE_COLORS, Shell, column, enable, group, icon, labelled};
use crate::actions::{COLOR_THEMES, FONT_THEMES, ShapeAlign, SlideCommand};
use crate::theme;

/// Place of the Design tab in the ribbon's tabs.
pub(super) const DESIGN_TAB: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SlideMenu {
    Gradient,
    Line,
    Shadow,
    Arrange,
    Colors,
    Fonts,
    Background,
    BackgroundAll,
}

const GRADIENTS: [(u32, u32, &str); 6] = [
    (0x9DC3E6, 0x1F4E79, "Blue"),
    (0xF8CBAD, 0xC55A11, "Orange"),
    (0xC5E0B4, 0x385723, "Green"),
    (0xFFE699, 0xBF9000, "Gold"),
    (0xD9C3E8, 0x5B2C83, "Purple"),
    (0xF2F2F2, 0x7F7F7F, "Grey"),
];
const WIDTHS: [f32; 6] = [0.5, 1.0, 1.5, 2.25, 3.0, 6.0];
const DASHES: [(&str, &str); 5] = [
    ("solid", "Solid"),
    ("sysDot", "Dots"),
    ("dash", "Dashes"),
    ("lgDash", "Long dashes"),
    ("dashDot", "Dash and dot"),
];

type Entry = (SharedString, SlideCommand, Option<Option<u32>>);

fn background(all: bool) -> Vec<Entry> {
    let reset = SlideCommand::Background { color: None, all };
    let plain = SHAPE_COLORS.iter().filter_map(|(c, name)| {
        let command = SlideCommand::Background { color: *c, all };
        c.map(|c| (SharedString::from(*name), command, Some(Some(c))))
    });
    let gradients = GRADIENTS.iter().map(|(from, to, name)| {
        let (from, to) = (*from, *to);
        let command = SlideCommand::BackgroundGradient { from, to, all };
        (format!("{name} gradient").into(), command, Some(Some(to)))
    });
    std::iter::once(("From the layout".into(), reset, None))
        .chain(plain)
        .chain(gradients)
        .collect()
}

fn entries(menu: SlideMenu) -> Vec<Entry> {
    use SlideCommand as C;
    match menu {
        SlideMenu::Gradient => GRADIENTS
            .iter()
            .map(|(a, b, name)| ((*name).into(), C::Gradient(*a, *b), Some(Some(*b))))
            .collect(),
        SlideMenu::Line => WIDTHS
            .iter()
            .map(|w| (format!("{w} pt").into(), C::OutlineWidth(*w), None))
            .chain(
                DASHES
                    .iter()
                    .map(|(d, name)| ((*name).into(), C::OutlineDash(*d), None)),
            )
            .collect(),
        SlideMenu::Shadow => vec![
            ("No shadow".into(), C::Shadow(false), None),
            ("Shadow".into(), C::Shadow(true), None),
        ],
        SlideMenu::Arrange => {
            let align = |name: &'static str, a| (name.into(), C::AlignShapes(a), None);
            vec![
                ("Group (Ctrl+G)".into(), C::Group, None),
                ("Ungroup (Ctrl+Shift+G)".into(), C::Ungroup, None),
                align("Align left", ShapeAlign::Left),
                align("Align centre", ShapeAlign::Center),
                align("Align right", ShapeAlign::Right),
                align("Align top", ShapeAlign::Top),
                align("Align middle", ShapeAlign::Middle),
                align("Align bottom", ShapeAlign::Bottom),
                (
                    "Distribute horizontally".into(),
                    C::Distribute { across: true },
                    None,
                ),
                (
                    "Distribute vertically".into(),
                    C::Distribute { across: false },
                    None,
                ),
            ]
        }
        SlideMenu::Colors => (0..COLOR_THEMES.len())
            .map(|i| (COLOR_THEMES[i].into(), C::ThemeColors(i), None))
            .collect(),
        SlideMenu::Fonts => (0..FONT_THEMES.len())
            .map(|i| (FONT_THEMES[i].into(), C::ThemeFonts(i), None))
            .collect(),
        SlideMenu::Background => background(false),
        SlideMenu::BackgroundAll => background(true),
    }
}

impl Shell {
    pub(super) fn slide_menu_entries(
        &self,
        menu: SlideMenu,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        entries(menu)
            .into_iter()
            .enumerate()
            .map(|(i, (label, command, swatch))| {
                enable(
                    div()
                        .id(("slide-look-entry", i))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .py_0p5()
                        .rounded_sm()
                        .children(swatch.map(|c| {
                            div()
                                .size(px(14.))
                                .border_1()
                                .border_color(rgb(theme::BORDER))
                                .bg(rgb(c.unwrap_or(theme::SURFACE)))
                        }))
                        .child(label),
                    Some(self.slide(command, cx)),
                    rgb(theme::HOVER),
                )
            })
            .collect()
    }

    /// A labelled button that opens a list.
    fn slide_menu(
        &self,
        id: &'static str,
        name: &str,
        label: &'static str,
        menu: SlideMenu,
        cx: &mut Context<Self>,
    ) -> Div {
        let menu = Menu::Slides(menu);
        column()
            .child(
                labelled(id, name, label, Some(self.toggle_menu(menu, cx))).child(icon(
                    "chevron-down",
                    12.,
                    theme::MUTED,
                )),
            )
            .children(self.menu_list(menu, cx))
    }

    pub(super) fn arrange_group(&self, cx: &mut Context<Self>) -> Div {
        let left = column()
            .gap_0p5()
            .child(self.slide_menu("arrange", "align-middle", "Arrange", SlideMenu::Arrange, cx))
            .child(self.slide_menu("shape-line", "pen-line", "Line", SlideMenu::Line, cx));
        let right = column()
            .gap_0p5()
            .child(self.slide_menu(
                "gradient",
                "paint-bucket",
                "Gradient",
                SlideMenu::Gradient,
                cx,
            ))
            .child(self.slide_menu("shadow", "square", "Shadow", SlideMenu::Shadow, cx));
        group("Shapes", div().flex().gap_1().child(left).child(right))
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_design_tab_is_where_the_ribbon_has_it() {
        assert_eq!(super::super::TABS[DESIGN_TAB], "Layout");
    }

    #[test]
    fn backgrounds_are_for_the_slides_the_list_is_for() {
        for all in [false, true] {
            assert!(background(all).iter().all(|e| matches!(
                e.1,
                SlideCommand::Background { all: a, .. }
                    | SlideCommand::BackgroundGradient { all: a, .. } if a == all
            )));
        }
    }
}
