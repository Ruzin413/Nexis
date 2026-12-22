//! What the presentation's ribbon tabs share: their order, their lists, and
//! the groups on Home only a presentation has. Each other tab has a file of
//! its own, `slides_insert.rs` and so on.

use gpui::{Context, Div, SharedString, Stateful, div, prelude::*, px};

use super::{Menu, SHAPE_COLORS, Shell, column, enable, group, icon, labelled};
use crate::actions::{
    COLOR_THEMES, EffectStart, FONT_THEMES, ShapeAlign, ShapeEffect, Side, SlideCommand,
    SlideState, SlideTransition, TableCommand,
};
use crate::theme::{self, rgb};

/// Places of the tabs in the ribbon; those only presentations have come after
/// those of [`super::TABS`].
const INSERT_TAB: usize = 2;
const DESIGN_TAB: usize = 3;
const TRANSITIONS_TAB: usize = 4;
const VIEW_TAB: usize = 5;
const ANIMATIONS_TAB: usize = 6;
const SHOW_TAB: usize = 7;
const REVIEW_TAB: usize = 8;

/// The presentation's tabs, in the order shown.
const TABS: [(usize, &str); 9] = [
    (0, "File"),
    (1, "Home"),
    (INSERT_TAB, "Insert"),
    (DESIGN_TAB, "Design"),
    (TRANSITIONS_TAB, "Transitions"),
    (ANIMATIONS_TAB, "Animations"),
    (SHOW_TAB, "Slide Show"),
    (REVIEW_TAB, "Review"),
    (VIEW_TAB, "View"),
];

/// The tabs that can do something.
pub(super) fn tabs() -> Vec<(usize, &'static str)> {
    let shown = |t: &(usize, &str)| t.0 != REVIEW_TAB || super::slides_review::READY;
    TABS.into_iter().filter(shown).collect()
}

/// What the presentation's ribbon shows.
#[derive(Default)]
pub(super) struct Ribbon {
    pub(super) state: SlideState,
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

pub(super) const STARTS: [(EffectStart, &str); 3] = [
    (EffectStart::OnClick, "On click"),
    (EffectStart::WithPrevious, "With previous"),
    (EffectStart::AfterPrevious, "After previous"),
];

pub(super) fn seconds(ms: u32) -> String {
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
    /// The groups of a tab, for [`super::ribbon`]. `None`: not yet, the tab
    /// is still drawn in the old way.
    pub(super) fn slide_groups(
        &self,
        tab: usize,
        _cx: &mut Context<Self>,
    ) -> Option<Vec<super::ribbon::Group>> {
        match tab {
            INSERT_TAB => Some(self.slide_insert_groups()),
            REVIEW_TAB => Some(self.slide_review_groups()),
            VIEW_TAB => Some(self.slide_view_groups()),
            _ => None,
        }
    }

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
    pub(super) fn slide_menu(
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
    pub(super) fn slide_menu_if(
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
    pub(super) fn slide_button(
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
            DESIGN_TAB => self.design_ribbon(bar, cx),
            TRANSITIONS_TAB => self.transitions_ribbon(bar, cx),
            ANIMATIONS_TAB => self.animations_ribbon(bar, cx),
            SHOW_TAB => self.slide_show_ribbon(bar, cx),
            _ => bar,
        }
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
