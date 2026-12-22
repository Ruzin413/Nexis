//! Ribbon controls only the presentation has: shape styles, arranging, and
//! the Design tab.

use gpui::{Context, Div, SharedString, Stateful, div, prelude::*, px};

use super::{Menu, SHAPE_COLORS, Shell, big, column, enable, group, icon, labelled};
use crate::actions::{
    COLOR_THEMES, EffectStart, FONT_THEMES, NewShape, ShapeAlign, ShapeEffect, Side, SlideCommand,
    SlideState, SlideTransition, TableCommand,
};
use crate::theme::{self, rgb};

/// Places of the tabs in the ribbon; the Animations tab only presentations
/// have, so it comes after those of [`super::TABS`].
const INSERT_TAB: usize = 2;
const DESIGN_TAB: usize = 3;
const TRANSITIONS_TAB: usize = 4;
const VIEW_TAB: usize = 5;
const ANIMATIONS_TAB: usize = 6;

/// The presentation's tabs, in the order shown.
pub(super) const TABS: [(usize, &str); 7] = [
    (0, "File"),
    (1, "Home"),
    (INSERT_TAB, "Insert"),
    (DESIGN_TAB, "Design"),
    (TRANSITIONS_TAB, "Transitions"),
    (ANIMATIONS_TAB, "Animations"),
    (VIEW_TAB, "View"),
];

/// What the presentation's ribbon shows.
#[derive(Default)]
pub(super) struct Ribbon {
    state: SlideState,
    /// Rows and columns under the mouse in the Table list.
    table: (usize, usize),
}

const TABLE_ROWS: usize = 8;
const TABLE_COLUMNS: usize = 10;
const SIDES: [(Side, &str); 4] = [
    (Side::Bottom, "bottom"),
    (Side::Left, "left"),
    (Side::Right, "right"),
    (Side::Top, "top"),
];
const TIMES: [u32; 7] = [250, 500, 700, 1000, 1500, 2000, 3000];
const WAITS: [u32; 7] = [1, 2, 3, 5, 10, 20, 60];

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
    Table,
    TableEdit,
    Push,
    Wipe,
    TransitionTime,
    After,
    Entrance,
    Exit,
    Start,
    AnimationTime,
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
    let picture = SlideCommand::BackgroundPicture { all };
    [
        ("From the layout".into(), reset, None),
        ("Picture from a file...".into(), picture, None),
    ]
    .into_iter()
    .chain(plain)
    .chain(gradients)
    .collect()
}

const STARTS: [(EffectStart, &str); 3] = [
    (EffectStart::OnClick, "On click"),
    (EffectStart::WithPrevious, "With previous"),
    (EffectStart::AfterPrevious, "After previous"),
];

fn seconds(ms: u32) -> String {
    format!("{} s", ms as f32 / 1000.0)
}

fn times(command: impl Fn(u32) -> SlideCommand) -> Vec<Entry> {
    let entry = |ms: &u32| (seconds(*ms).into(), command(*ms), None);
    TIMES.iter().map(entry).collect()
}

fn from_sides(command: impl Fn(Side) -> SlideCommand) -> Vec<Entry> {
    let entry =
        |(side, name): &(Side, &str)| (format!("From the {name}").into(), command(*side), None);
    SIDES.iter().map(entry).collect()
}

fn effects(exit: bool) -> Vec<Entry> {
    let animate = |effect| SlideCommand::Animate { effect, exit };
    let (appear, fly, to) = if exit {
        ("Disappear", "Fly out", "to")
    } else {
        ("Appear", "Fly in", "from")
    };
    let mut all: Vec<Entry> = vec![
        (appear.into(), animate(ShapeEffect::Appear), None),
        ("Fade".into(), animate(ShapeEffect::Fade), None),
    ];
    all.extend(SIDES.iter().map(|(side, name)| {
        let label = format!("{fly} {to} the {name}");
        (label.into(), animate(ShapeEffect::Fly(*side)), None)
    }));
    all
}

fn entries(menu: SlideMenu) -> Vec<Entry> {
    use SlideCommand as C;
    match menu {
        SlideMenu::Gradient => GRADIENTS
            .iter()
            .map(|(a, b, name)| ((*name).into(), C::Gradient(*a, *b), Some(Some(*b))))
            .chain([("Picture from a file...".into(), C::FillPicture, None)])
            .collect(),
        SlideMenu::Line => WIDTHS
            .iter()
            .map(|w| (format!("{w} pt").into(), C::OutlineWidth(*w), None))
            .chain(
                DASHES
                    .iter()
                    .map(|(d, name)| ((*name).into(), C::OutlineDash(d), None)),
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
        // Drawn as a grid of its own.
        SlideMenu::Table => Vec::new(),
        SlideMenu::TableEdit => {
            use TableCommand as T;
            [
                ("Insert row above", T::RowAbove),
                ("Insert row below", T::RowBelow),
                ("Insert column left", T::ColumnLeft),
                ("Insert column right", T::ColumnRight),
                ("Delete row", T::DeleteRow),
                ("Delete column", T::DeleteColumn),
                ("Delete table", T::DeleteTable),
                ("Header row on or off", T::HeaderRow),
                ("Banded rows on or off", T::BandedRows),
            ]
            .into_iter()
            .map(|(name, t)| (name.into(), C::Table(t), None))
            .collect()
        }
        SlideMenu::Push => from_sides(|s| C::Transition(SlideTransition::Push(s))),
        SlideMenu::Wipe => from_sides(|s| C::Transition(SlideTransition::Wipe(s))),
        SlideMenu::TransitionTime => times(C::TransitionTime),
        SlideMenu::After => {
            std::iter::once(("Only on a click".into(), C::AdvanceAfter(None), None))
                .chain(WAITS.iter().map(|s| {
                    let command = C::AdvanceAfter(Some(s * 1000));
                    (format!("After {s} s").into(), command, None)
                }))
                .collect()
        }
        SlideMenu::Entrance => effects(false),
        SlideMenu::Exit => effects(true),
        SlideMenu::Start => STARTS
            .iter()
            .map(|(start, name)| ((*name).into(), C::AnimationStart(*start), None))
            .collect(),
        SlideMenu::AnimationTime => times(C::AnimationTime),
    }
}

impl Shell {
    /// What is chosen in the presentation, for its ribbon.
    pub fn set_slide_state(&mut self, state: SlideState, cx: &mut Context<Self>) {
        if self.slide_ribbon.state != state {
            self.slide_ribbon.state = state;
            cx.notify();
        }
    }

    /// The Table list: the size is where the mouse is.
    fn table_sizes(&self, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let (rows, columns) = self.slide_ribbon.table;
        let label = if rows == 0 {
            "Insert table".to_string()
        } else {
            format!("{columns} \u{d7} {rows} table")
        };
        let row = |r: usize, cx: &mut Context<Self>| {
            let cells = (0..TABLE_COLUMNS).map(|c| {
                let on = r < rows && c < columns;
                let insert = SlideCommand::InsertTable {
                    rows: r + 1,
                    columns: c + 1,
                };
                div()
                    .id(("table-cell", r * TABLE_COLUMNS + c))
                    .size(px(16.))
                    .border_1()
                    .border_color(rgb(if on { theme::POWERPOINT } else { theme::BORDER }))
                    .when(on, |d| d.bg(rgb(theme::PRESSED)))
                    .cursor_pointer()
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if this.slide_ribbon.table != (r + 1, c + 1) {
                            this.slide_ribbon.table = (r + 1, c + 1);
                            cx.notify();
                        }
                    }))
                    .on_click(self.slide(insert, cx))
            });
            let cells: Vec<_> = cells.collect();
            div().id(("table-row", r)).flex().gap_0p5().children(cells)
        };
        std::iter::once(div().id("table-size").px_1().child(label))
            .chain((0..TABLE_ROWS).map(|r| row(r, cx)))
            .collect()
    }

    pub(super) fn slide_menu_entries(
        &self,
        menu: SlideMenu,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        if menu == SlideMenu::Table {
            return self.table_sizes(cx);
        }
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
        label: impl Into<SharedString>,
        menu: SlideMenu,
        cx: &mut Context<Self>,
    ) -> Div {
        self.slide_menu_if(true, id, name, label, menu, cx)
    }

    /// The same, greyed out unless `can`.
    fn slide_menu_if(
        &self,
        can: bool,
        id: &'static str,
        name: &str,
        label: impl Into<SharedString>,
        menu: SlideMenu,
        cx: &mut Context<Self>,
    ) -> Div {
        let menu = Menu::Slides(menu);
        let open = can.then(|| self.toggle_menu(menu, cx));
        column()
            .child(labelled(id, name, "", open).child(label.into()).child(icon(
                "chevron-down",
                12.,
                theme::MUTED,
            )))
            .children(can.then(|| self.menu_list(menu, cx)).flatten())
    }

    /// A labelled button for a command, shown pressed when `on`.
    fn slide_button(
        &self,
        id: &'static str,
        name: &str,
        label: &'static str,
        (can, on): (bool, bool),
        command: SlideCommand,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        labelled(id, name, label, can.then(|| self.slide(command, cx)))
            .when(on, |d| d.bg(rgb(theme::PRESSED)))
    }

    /// The ribbon of the tabs after Home.
    pub(super) fn slides_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        match self.tab {
            INSERT_TAB => self.slide_insert_ribbon(bar, cx),
            DESIGN_TAB => self.design_ribbon(bar, cx),
            TRANSITIONS_TAB => self.transitions_ribbon(bar, cx),
            ANIMATIONS_TAB => self.animations_ribbon(bar, cx),
            _ => self.slide_view_ribbon(bar, cx),
        }
    }

    fn slide_insert_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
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

    fn transitions_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        use SlideCommand as C;
        use SlideTransition as T;
        let s = self.slide_ribbon.state.clone();
        let button = |id, name: &str, label, t, cx: &mut Context<Self>| {
            self.slide_button(
                id,
                name,
                label,
                (true, s.transition == t),
                C::Transition(t),
                cx,
            )
        };
        let side = |chosen: bool, name: &str| {
            if chosen {
                format!("{name} \u{2713}")
            } else {
                name.to_string()
            }
        };
        let kinds = div()
            .flex()
            .gap_1()
            .child(
                column()
                    .gap_0p5()
                    .child(button("transition-none", "x", "None", T::None, cx))
                    .child(button("transition-fade", "circle", "Fade", T::Fade, cx)),
            )
            .child(
                column()
                    .gap_0p5()
                    .child(button(
                        "transition-black",
                        "square",
                        "Fade Through Black",
                        T::FadeThroughBlack,
                        cx,
                    ))
                    .child(self.slide_menu(
                        "transition-push",
                        "panel-right",
                        side(matches!(s.transition, T::Push(_)), "Push"),
                        SlideMenu::Push,
                        cx,
                    )),
            )
            .child(self.slide_menu(
                "transition-wipe",
                "paintbrush",
                side(matches!(s.transition, T::Wipe(_)), "Wipe"),
                SlideMenu::Wipe,
                cx,
            ));
        let after = match s.after {
            Some(ms) => format!("After {}", seconds(ms)),
            None => "By itself: no".to_string(),
        };
        let timing = div()
            .flex()
            .gap_1()
            .child(
                column()
                    .gap_0p5()
                    .child(self.slide_menu(
                        "transition-time",
                        "history",
                        format!("Duration {}", seconds(s.transition_time)),
                        SlideMenu::TransitionTime,
                        cx,
                    ))
                    .child(self.slide_button(
                        "transition-all",
                        "layout-template",
                        "Apply To All",
                        (true, false),
                        C::TransitionToAll,
                        cx,
                    )),
            )
            .child(
                column()
                    .gap_0p5()
                    .child(self.slide_button(
                        "advance-click",
                        if s.on_click { "check" } else { "square" },
                        "On Mouse Click",
                        (true, s.on_click),
                        C::AdvanceOnClick(!s.on_click),
                        cx,
                    ))
                    .child(self.slide_menu(
                        "advance-after",
                        "history",
                        after,
                        SlideMenu::After,
                        cx,
                    )),
            );
        bar.child(group("Transition to This Slide", kinds))
            .child(group("Timing", timing))
    }

    fn animations_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        let s = self.slide_ribbon.state.clone();
        let effects = column()
            .gap_0p5()
            .child(self.slide_menu_if(
                s.shape_selected,
                "entrance",
                "play",
                "Entrance",
                SlideMenu::Entrance,
                cx,
            ))
            .child(self.slide_menu_if(
                s.shape_selected,
                "exit",
                "eye-off",
                "Exit",
                SlideMenu::Exit,
                cx,
            ));
        let animated = s.animation.is_some();
        let (start, time) = s.animation.unwrap_or((EffectStart::OnClick, 500));
        let start = STARTS.iter().find(|x| x.0 == start).map_or("", |x| x.1);
        let timing = column()
            .gap_0p5()
            .child(self.slide_menu_if(
                animated,
                "animation-start",
                "play",
                format!("Start: {start}"),
                SlideMenu::Start,
                cx,
            ))
            .child(self.slide_menu_if(
                animated,
                "animation-time",
                "history",
                format!("Duration {}", seconds(time)),
                SlideMenu::AnimationTime,
                cx,
            ));
        let order = column()
            .gap_0p5()
            .child(self.slide_button(
                "animation-pane",
                "panel-right",
                "Animation Pane",
                (true, s.animation_pane),
                SlideCommand::ToggleAnimationPane,
                cx,
            ))
            .child(self.slide_button(
                "animation-remove",
                "trash-2",
                "Remove",
                (animated, false),
                SlideCommand::RemoveAnimation,
                cx,
            ));
        bar.child(group("Animation", effects))
            .child(group("Timing", timing))
            .child(group("Order", order))
    }

    fn slide_view_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        use SlideCommand as C;
        let s = self.slide_ribbon.state.clone();
        let button = |id, name: &str, label, on, command, cx: &mut Context<Self>| {
            self.slide_button(id, name, label, (true, on), command, cx)
        };
        let views = column()
            .gap_0p5()
            .child(button(
                "view-sorter",
                "layout-template",
                "Slide Sorter",
                s.sorter,
                C::ToggleSorter,
                cx,
            ))
            .child(button(
                "view-notes",
                "file-text",
                "Notes",
                s.notes,
                C::ToggleNotes,
                cx,
            ));
        let show = column()
            .gap_0p5()
            .child(button(
                "view-grid",
                "borders",
                "Grid",
                s.grid,
                C::ToggleGrid,
                cx,
            ))
            .child(button(
                "view-guides",
                "align-middle",
                "Guides",
                s.guides,
                C::ToggleGuides,
                cx,
            ));
        let play = |id, label, from_current, cx: &mut Context<Self>| {
            button(id, "play", label, false, C::Show { from_current }, cx)
        };
        let slide_show = div()
            .flex()
            .gap_1()
            .child(
                column()
                    .gap_0p5()
                    .child(play("view-show", "From Beginning", false, cx))
                    .child(play("view-show-current", "From This Slide", true, cx)),
            )
            .child(button(
                "view-presenter",
                "presentation",
                "Presenter View",
                s.presenter,
                C::TogglePresenter,
                cx,
            ));
        bar.child(group("Views", views))
            .child(group("Show", show))
            .child(group("Slide Show", slide_show))
    }

    /// Find, replace and the format painter, on Home.
    pub(super) fn slide_editing_group(&self, cx: &mut Context<Self>) -> Div {
        use SlideCommand as C;
        let s = &self.slide_ribbon.state;
        let find = self.slide_button("find", "search", "Find", (true, false), C::Find, cx);
        let paint = C::FormatPainter;
        group(
            "Editing",
            column().gap_0p5().child(find).child(self.slide_button(
                "format-painter",
                "paintbrush",
                "Format Painter",
                (s.shape_selected || s.painting, s.painting),
                paint,
                cx,
            )),
        )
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

    fn design_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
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
    fn the_tabs_keep_the_places_of_the_other_ribbons() {
        let shared = &super::super::TABS;
        for (i, name) in [
            (0, "File"),
            (1, "Home"),
            (INSERT_TAB, "Insert"),
            (VIEW_TAB, "View"),
        ] {
            assert_eq!(shared[i], name);
            assert!(TABS.contains(&(i, name)));
        }
        assert_eq!(ANIMATIONS_TAB, shared.len());
    }

    #[test]
    fn backgrounds_are_for_the_slides_the_list_is_for() {
        for all in [false, true] {
            assert!(background(all).iter().all(|e| matches!(
                e.1,
                SlideCommand::Background { all: a, .. }
                    | SlideCommand::BackgroundPicture { all: a }
                    | SlideCommand::BackgroundGradient { all: a, .. } if a == all
            )));
        }
    }
}
