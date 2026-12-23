//! What the presentation's ribbon tabs share: their order, their lists, and
//! the groups on Home only a presentation has. Each other tab has a file of
//! its own, `slides_insert.rs` and so on.

use gpui::{Context, Div, SharedString, Stateful, div, prelude::*, px};

use super::home_slides::GRADIENTS;
use super::slides_object::object_tabs;
use super::slides_view_master::MASTER_TAB;
use super::{SHAPE_COLORS, Shell, enable};
use crate::actions::{EffectStart, SlideCommand, SlideObjectState, SlideState, TableCommand};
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
pub(super) fn tabs(master: bool, object: &SlideObjectState) -> Vec<(usize, &'static str)> {
    if master {
        // What the others do is not for masters and layouts.
        let shown = |t: &(usize, &str)| [0, 1, INSERT_TAB, VIEW_TAB].contains(&t.0);
        let mut all: Vec<_> = TABS.into_iter().filter(shown).collect();
        all.insert(1, (MASTER_TAB, "Slide Master"));
        all.extend(object_tabs(object));
        return all;
    }
    let shown = |t: &(usize, &str)| t.0 != REVIEW_TAB || super::slides_review::READY;
    let all = TABS.into_iter().filter(shown);
    all.chain(object_tabs(object)).collect()
}

/// What the presentation's ribbon shows.
#[derive(Default)]
pub(super) struct Ribbon {
    pub(super) state: SlideState,
    /// Rows and columns under the mouse in the Table list.
    table: (usize, usize),
    /// The tab to go back to from the Slide Master view.
    pub(super) before_master: usize,
}

const TABLE_ROWS: usize = 8;
const TABLE_COLUMNS: usize = 10;
pub(super) const TIMES: [u32; 7] = [250, 500, 700, 1000, 1500, 2000, 3000];
pub(super) const WAITS: [u32; 7] = [1, 2, 3, 5, 10, 20, 60];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SlideMenu {
    Table,
    TableEdit,
}

pub(super) type Entry = (SharedString, SlideCommand, Option<Option<u32>>);

pub(super) fn background(all: bool) -> Vec<Entry> {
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

fn entries(menu: SlideMenu) -> Vec<Entry> {
    use SlideCommand as C;
    match menu {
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
            MASTER_TAB => Some(self.slide_master_groups()),
            DESIGN_TAB => Some(self.slide_design_groups()),
            TRANSITIONS_TAB => Some(self.slide_transition_groups()),
            ANIMATIONS_TAB => Some(self.slide_animation_groups()),
            SHOW_TAB => Some(self.slide_show_groups()),
            _ => self.slide_object_groups(tab),
        }
    }

    /// What is chosen in the presentation, for its ribbon.
    pub fn set_slide_state(&mut self, state: SlideState, cx: &mut Context<Self>) {
        if self.slide_ribbon.state != state {
            let master = self.slide_ribbon.state.view.master.is_some();
            let opened = self.slide_ribbon.state.object.opened;
            self.slide_ribbon.state = state;
            self.follow_master_view(master);
            self.follow_object(opened);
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
