//! The ribbon of a spreadsheet: its tabs, and what they share. Every tab has
//! a file of its own beside this one.

use gpui::{Context, Div, Stateful, div, prelude::*, px};

use super::{Menu, Shell, big, column, enable, group, icon, labelled};
use crate::actions::{BorderChoice, ObjectCommand, SheetCommand};
use crate::theme::{self, rgb};

/// Places of the tabs. The first ones are those of [`super::TABS`], so that
/// Home stays Home when another file comes to the front.
const INSERT_TAB: usize = 2;
const LAYOUT_TAB: usize = 3;
const REVIEW_TAB: usize = 4;
const VIEW_TAB: usize = 5;
const FORMULAS_TAB: usize = 6;
const DATA_TAB: usize = 7;

/// The spreadsheet's tabs, in the order shown.
pub(super) const TABS: [(usize, &str); 8] = [
    (0, "File"),
    (1, "Home"),
    (INSERT_TAB, "Insert"),
    (LAYOUT_TAB, "Page Layout"),
    (FORMULAS_TAB, "Formulas"),
    (DATA_TAB, "Data"),
    (REVIEW_TAB, "Review"),
    (VIEW_TAB, "View"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SheetMenu {
    Fill,
    Borders,
    NumberFormat,
    /// Any list of commands, see [`Shell::sheet_menu`].
    List(List),
}

/// The entries of a drop-down list; the id of its button tells it apart.
#[derive(Clone, Copy, Debug)]
pub(super) struct List {
    id: &'static str,
    entries: &'static [(SheetCommand, &'static str)],
}

impl PartialEq for List {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for List {}

/// Fill colours offered for cells.
pub const CELL_FILLS: [(Option<u32>, &str); 11] = [
    (None, "No fill"),
    (Some(0xFFFF00), "Yellow"),
    (Some(0xFFF2CC), "Light yellow"),
    (Some(0xFCE4D6), "Light orange"),
    (Some(0xE2EFDA), "Light green"),
    (Some(0xDDEBF7), "Light blue"),
    (Some(0xD9D9D9), "Light grey"),
    (Some(0xFFC000), "Orange"),
    (Some(0x92D050), "Green"),
    (Some(0x00B0F0), "Blue"),
    (Some(0xFF0000), "Red"),
];

const BORDERS: [(BorderChoice, &str); 8] = [
    (BorderChoice::Bottom, "Bottom border"),
    (BorderChoice::Top, "Top border"),
    (BorderChoice::Left, "Left border"),
    (BorderChoice::Right, "Right border"),
    (BorderChoice::None, "No border"),
    (BorderChoice::All, "All borders"),
    (BorderChoice::Outside, "Outside borders"),
    (BorderChoice::ThickOutside, "Thick outside borders"),
];

/// Number formats offered for cells: the code and its name.
pub const NUMBER_FORMATS: [(&str, &str); 11] = [
    ("", "General"),
    ("0", "Whole number"),
    ("0.00", "Number"),
    ("#,##0.00", "Number with commas"),
    ("$#,##0.00", "Currency"),
    ("m/d/yyyy", "Short date"),
    ("dddd, mmmm d, yyyy", "Long date"),
    ("h:mm:ss AM/PM", "Time"),
    ("0.00%", "Percentage"),
    ("0.00E+00", "Scientific"),
    ("@", "Text"),
];

/// The name of a format code in the ribbon; "Custom" for one not offered.
pub(super) fn number_format_name(code: &str) -> &'static str {
    match code {
        "General" => "General",
        "0%" => "Percentage",
        _ => NUMBER_FORMATS
            .iter()
            .find(|(c, _)| *c == code)
            .map_or("Custom", |(_, name)| name),
    }
}

impl Shell {
    pub(super) fn sheet_entries(
        &self,
        menu: SheetMenu,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let entry = |id: usize, chosen: bool, swatch: Option<Option<u32>>, label: &'static str| {
            div()
                .id(("sheet-menu-entry", id))
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_0p5()
                .rounded_sm()
                .when(chosen, |d| d.bg(rgb(theme::HOVER)))
                .children(swatch.map(|c| {
                    div()
                        .size(px(14.))
                        .border_1()
                        .border_color(rgb(theme::BORDER))
                        .bg(rgb(c.unwrap_or(theme::SURFACE)))
                }))
                .child(label)
        };
        let list: Vec<(Stateful<Div>, SheetCommand)> = match menu {
            SheetMenu::NumberFormat => NUMBER_FORMATS
                .iter()
                .enumerate()
                .map(|(i, (code, name))| {
                    let chosen = number_format_name(&self.sheet_format.number_format) == *name;
                    (
                        entry(i, chosen, None, name),
                        SheetCommand::NumberFormat(code),
                    )
                })
                .collect(),
            SheetMenu::List(list) => list
                .entries
                .iter()
                .enumerate()
                .map(|(i, (command, name))| (entry(i, false, None, name), command.clone()))
                .collect(),
            SheetMenu::Fill => CELL_FILLS
                .iter()
                .enumerate()
                .map(|(i, (c, name))| {
                    let chosen = self.sheet_format.fill == *c;
                    (entry(i, chosen, Some(*c), name), SheetCommand::Fill(*c))
                })
                .collect(),
            SheetMenu::Borders => BORDERS
                .iter()
                .enumerate()
                .map(|(i, (b, name))| (entry(i, false, None, name), SheetCommand::Borders(*b)))
                .collect(),
        };
        list.into_iter()
            .map(|(row, command)| {
                let click = self.sheet_command(command, cx);
                enable(row, Some(click), rgb(theme::HOVER))
            })
            .collect()
    }

    /// A named button that opens a drop-down list: what each entry
    /// sends, and its name.
    pub(super) fn sheet_menu(
        &self,
        id: &'static str,
        name: &str,
        label: &'static str,
        list: &'static [(SheetCommand, &'static str)],
        cx: &mut Context<Self>,
    ) -> Div {
        let menu = Menu::Sheet(SheetMenu::List(List { id, entries: list }));
        let button = labelled(id, name, label, Some(self.toggle_menu(menu, cx)));
        column()
            .child(button.child(icon("chevron-down", 12., theme::MUTED)))
            .children(self.menu_list(menu, cx))
    }

    /// A button that sends one command.
    pub(super) fn sheet_button(
        &self,
        id: &'static str,
        name: &str,
        label: &'static str,
        command: SheetCommand,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        labelled(id, name, label, Some(self.sheet_command(command, cx)))
    }

    /// The tabs after Home.
    pub(super) fn sheet_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        match self.tab {
            INSERT_TAB => self.sheet_insert_ribbon(bar, cx),
            LAYOUT_TAB => self.sheet_layout_ribbon(bar, cx),
            FORMULAS_TAB => self.sheet_formulas_ribbon(bar, cx),
            DATA_TAB => self.sheet_data_ribbon(bar, cx),
            REVIEW_TAB => self.sheet_review_ribbon(bar, cx),
            _ => self.sheet_view_ribbon(bar, cx),
        }
    }

    pub(super) fn sheet_sort_group(&self, cx: &mut Context<Self>) -> Div {
        use SheetCommand as C;
        let sort = div()
            .flex()
            .gap_1()
            .child(big(
                "sort-by",
                "list-ordered",
                "Sort",
                Some(self.sheet_command(C::OpenSort, cx)),
            ))
            .child(
                column()
                    .gap_0p5()
                    .child(self.sheet_button(
                        "sort-up",
                        "arrow-down-a-z",
                        "A to Z",
                        C::Sort { descending: false },
                        cx,
                    ))
                    .child(self.sheet_button(
                        "sort-down",
                        "arrow-down-z-a",
                        "Z to A",
                        C::Sort { descending: true },
                        cx,
                    )),
            );
        group("Sort", sort)
    }

    pub(super) fn sheet_filter_group(&self, cx: &mut Context<Self>) -> Div {
        use SheetCommand as C;
        let filter = div()
            .flex()
            .gap_1()
            .child(big(
                "filter",
                "funnel",
                "Filter",
                Some(self.sheet_command(C::ToggleFilter, cx)),
            ))
            .child(
                column()
                    .gap_0p5()
                    .child(self.sheet_button(
                        "filter-cell",
                        "check",
                        "By this value",
                        C::FilterByCell,
                        cx,
                    ))
                    .child(self.sheet_button(
                        "filter-again",
                        "rotate-ccw",
                        "Filter again",
                        C::ReapplyFilter,
                        cx,
                    )),
            );
        group("Filter", filter)
    }

    /// What the cells take.
    pub(super) fn sheet_entries_group(&self, cx: &mut Context<Self>) -> Div {
        let click = self.sheet_command(SheetCommand::Validation, cx);
        group(
            "Entries",
            big("validation", "list-checks", "Allow only", Some(click)),
        )
    }

    /// Order of the charts and pictures on the sheet; grey while none is
    /// chosen.
    pub(super) fn sheet_arrange_group(&self, cx: &mut Context<Self>) -> Div {
        let chosen = self.sheet_format.object;
        let button = |id, icon, label, command, cx: &mut Context<Self>| {
            let click = chosen.then(|| self.sheet_command(SheetCommand::Object(command), cx));
            big(id, icon, label, click)
        };
        group(
            "Arrange",
            div()
                .flex()
                .gap_1()
                .child(button(
                    "object-front",
                    "bring-to-front",
                    "Bring to Front",
                    ObjectCommand::ToFront,
                    cx,
                ))
                .child(button(
                    "object-back",
                    "send-to-back",
                    "Send to Back",
                    ObjectCommand::ToBack,
                    cx,
                )),
        )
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
            (REVIEW_TAB, "Review"),
            (VIEW_TAB, "View"),
        ] {
            assert_eq!(shared[i], name);
            assert!(TABS.contains(&(i, name)));
        }
        assert_eq!(shared[LAYOUT_TAB], "Layout");
        assert_eq!(FORMULAS_TAB, shared.len());
        let names = TABS.map(|t| t.1);
        assert_eq!(
            names,
            ["File", "Home", "Insert", "Page Layout", "Formulas", "Data", "Review", "View"]
        );
    }
}
