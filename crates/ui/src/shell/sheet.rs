//! Ribbon controls only the spreadsheet has.

use gpui::{Context, Div, Stateful, div, prelude::*, px};

use super::{Menu, Shell, big, column, enable, group, icon, labelled, tool_button};
use crate::actions::{
    AutoSum, BorderChoice, CellVAlign, ChartChoice, FormatCommand, MergeChoice, ParaAlign, Percent,
    RuleChoice, SheetCommand,
};
use crate::theme::{self, rgb};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SheetMenu {
    Fill,
    Borders,
    NumberFormat,
    Merge,
    Cells,
    Freeze,
    Sort,
    FillCells,
    Rules,
    Scales,
}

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

const MERGES: [(SheetCommand, &str); 4] = [
    (SheetCommand::Merge(MergeChoice::Center), "Merge and centre"),
    (SheetCommand::Merge(MergeChoice::Across), "Merge across"),
    (SheetCommand::Merge(MergeChoice::One), "Merge cells"),
    (SheetCommand::Merge(MergeChoice::Unmerge), "Unmerge cells"),
];

const CELLS: [(SheetCommand, &str); 9] = [
    (SheetCommand::InsertRows, "Insert rows above"),
    (SheetCommand::InsertColumns, "Insert columns to the left"),
    (SheetCommand::DeleteRows, "Delete rows"),
    (SheetCommand::DeleteColumns, "Delete columns"),
    (SheetCommand::HideRows, "Hide rows"),
    (SheetCommand::UnhideRows, "Unhide rows"),
    (SheetCommand::HideColumns, "Hide columns"),
    (SheetCommand::UnhideColumns, "Unhide columns"),
    (SheetCommand::FitRows, "Fit row height"),
];

const FREEZES: [(SheetCommand, &str); 4] = [
    (
        SheetCommand::FreezeHere,
        "Freeze above and left of the cell",
    ),
    (SheetCommand::FreezeTopRow, "Freeze top row"),
    (SheetCommand::FreezeFirstColumn, "Freeze first column"),
    (SheetCommand::Unfreeze, "Unfreeze"),
];

const SORTS: [(SheetCommand, &str); 7] = [
    (
        SheetCommand::Sort { descending: false },
        "Sort A to Z, smallest first",
    ),
    (
        SheetCommand::Sort { descending: true },
        "Sort Z to A, largest first",
    ),
    (SheetCommand::OpenSort, "Sort by several columns…"),
    (SheetCommand::ToggleFilter, "Filter buttons (Ctrl+Shift+L)"),
    (SheetCommand::FilterByCell, "Show only rows with this value"),
    (SheetCommand::ReapplyFilter, "Filter again"),
    (SheetCommand::ClearFilter, "Take the filter away"),
];

const RULES: [(SheetCommand, &str); 15] = [
    (SheetCommand::NewRule(RuleChoice::Greater), "Greater than…"),
    (SheetCommand::NewRule(RuleChoice::Less), "Less than…"),
    (SheetCommand::NewRule(RuleChoice::Between), "Between…"),
    (SheetCommand::NewRule(RuleChoice::Equal), "Equal to…"),
    (
        SheetCommand::NewRule(RuleChoice::Text),
        "Text that contains…",
    ),
    (SheetCommand::NewRule(RuleChoice::Dates), "A date…"),
    (
        SheetCommand::NewRule(RuleChoice::Duplicates),
        "Duplicate values…",
    ),
    (SheetCommand::NewRule(RuleChoice::Top), "Top 10…"),
    (SheetCommand::NewRule(RuleChoice::Bottom), "Bottom 10…"),
    (
        SheetCommand::NewRule(RuleChoice::AboveAverage),
        "Above the average…",
    ),
    (
        SheetCommand::NewRule(RuleChoice::BelowAverage),
        "Below the average…",
    ),
    (SheetCommand::NewRule(RuleChoice::Formula), "By a formula…"),
    (SheetCommand::ManageRules, "All rules of this sheet…"),
    (
        SheetCommand::ClearRules { whole_sheet: false },
        "Clear from these cells",
    ),
    (
        SheetCommand::ClearRules { whole_sheet: true },
        "Clear from the whole sheet",
    ),
];

const RED: u32 = 0xf8696b;
const YELLOW: u32 = 0xffeb84;
const GREEN: u32 = 0x63be7b;
const SCALES: [(SheetCommand, &str); 13] = [
    (SheetCommand::DataBars(0x638ec6), "Blue data bars"),
    (SheetCommand::DataBars(0x63c384), "Green data bars"),
    (SheetCommand::DataBars(0xffb628), "Orange data bars"),
    (
        SheetCommand::ColorScale(&[RED, YELLOW, GREEN]),
        "Red to yellow to green",
    ),
    (
        SheetCommand::ColorScale(&[GREEN, YELLOW, RED]),
        "Green to yellow to red",
    ),
    (SheetCommand::ColorScale(&[0xffffff, RED]), "White to red"),
    (
        SheetCommand::ColorScale(&[0xffffff, GREEN]),
        "White to green",
    ),
    (SheetCommand::IconSet("3Arrows"), "Arrows"),
    (SheetCommand::IconSet("3TrafficLights1"), "Traffic lights"),
    (SheetCommand::IconSet("3Symbols"), "Check, mark and cross"),
    (SheetCommand::IconSet("3Flags"), "Flags"),
    (SheetCommand::IconSet("5Rating"), "Ratings"),
    (SheetCommand::IconSet("5Quarters"), "Quarters"),
];

const FILLS: [(SheetCommand, &str); 2] = [
    (SheetCommand::FillDown, "Fill down (Ctrl+D)"),
    (SheetCommand::FillRight, "Fill right (Ctrl+R)"),
];

/// The name of a format code in the ribbon; "Custom" for one not offered.
fn number_format_name(code: &str) -> &'static str {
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
        let plain = |list: &[(SheetCommand, &'static str)]| {
            list.iter()
                .enumerate()
                .map(|(i, (command, name))| (entry(i, false, None, name), command.clone()))
                .collect()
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
            SheetMenu::Merge => plain(&MERGES),
            SheetMenu::Cells => plain(&CELLS),
            SheetMenu::Freeze => plain(&FREEZES),
            SheetMenu::Sort => plain(&SORTS),
            SheetMenu::FillCells => plain(&FILLS),
            SheetMenu::Rules => plain(&RULES),
            SheetMenu::Scales => plain(&SCALES),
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

    fn sheet_alignment_group(&self, cx: &mut Context<Self>) -> Div {
        let f = self.sheet_format.clone();
        let vertical = |id, name, v: CellVAlign, cx: &mut Context<Self>| {
            let click = self.sheet_command(SheetCommand::VAlign(v), cx);
            tool_button(id, name, Some(click)).when(f.v_align == v, |d| d.bg(rgb(theme::PRESSED)))
        };
        let align = |id, name, a: ParaAlign, cx: &mut Context<Self>| {
            self.format_button(id, name, f.align == Some(a), FormatCommand::Align(a), cx)
        };
        let wrap = self.sheet_command(SheetCommand::Wrap, cx);
        group(
            "Alignment",
            column()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .gap_0p5()
                        .child(vertical("top", "align-top", CellVAlign::Top, cx))
                        .child(vertical("middle", "align-middle", CellVAlign::Middle, cx))
                        .child(vertical("bottom", "align-bottom", CellVAlign::Bottom, cx))
                        .child(
                            tool_button("wrap", "wrap-text", Some(wrap))
                                .when(f.wrap, |d| d.bg(rgb(theme::PRESSED))),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap_0p5()
                        .child(align("left", "align-left", ParaAlign::Left, cx))
                        .child(align("center", "align-center", ParaAlign::Center, cx))
                        .child(align("right", "align-right", ParaAlign::Right, cx)),
                ),
        )
    }

    /// A named button that opens a drop-down list.
    fn sheet_menu(
        &self,
        id: &'static str,
        name: &str,
        label: &'static str,
        menu: SheetMenu,
        cx: &mut Context<Self>,
    ) -> Div {
        let menu = Menu::Sheet(menu);
        let button = labelled(id, name, label, Some(self.toggle_menu(menu, cx)));
        column()
            .child(button.child(icon("chevron-down", 12., theme::MUTED)))
            .children(self.menu_list(menu, cx))
    }

    pub(super) fn sheet_home_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        bar.child(self.word_font_group(cx))
            .child(self.sheet_alignment_group(cx))
            .child(group(
                "Number",
                column()
                    .gap_1()
                    .child(self.picker(
                        "number-format",
                        number_format_name(&self.sheet_format.number_format).to_owned(),
                        130.,
                        Menu::Sheet(SheetMenu::NumberFormat),
                        cx,
                    ))
                    .child(div().flex().child(tool_button(
                        "percent",
                        "percent",
                        self.send(Percent, |_| true),
                    ))),
            ))
            .child(group(
                "Cells",
                column()
                    .gap_0p5()
                    .child(self.sheet_menu("cells", "table", "Rows, columns", SheetMenu::Cells, cx))
                    .child(self.sheet_menu(
                        "merge",
                        "table-cells-merge",
                        "Merge",
                        SheetMenu::Merge,
                        cx,
                    ))
                    .child(self.sheet_menu("freeze", "snowflake", "Freeze", SheetMenu::Freeze, cx)),
            ))
            .child(group(
                "Conditional formatting",
                column()
                    .gap_0p5()
                    .child(self.sheet_menu("rules", "list-checks", "Rules", SheetMenu::Rules, cx))
                    .child(self.sheet_menu(
                        "scales",
                        "paint-bucket",
                        "Bars, colours, icons",
                        SheetMenu::Scales,
                        cx,
                    )),
            ))
            .child(group(
                "Editing",
                column()
                    .gap_0p5()
                    .child(labelled(
                        "sum",
                        "sigma",
                        "AutoSum",
                        self.send(AutoSum, |_| true),
                    ))
                    .child(self.sheet_menu("sort", "funnel", "Sort, filter", SheetMenu::Sort, cx))
                    .child(self.sheet_menu(
                        "fill-cells",
                        "copy-plus",
                        "Fill",
                        SheetMenu::FillCells,
                        cx,
                    )),
            ))
            .child(group(
                "Find",
                column()
                    .gap_0p5()
                    .child(self.sheet_button("find", "search", "Find", SheetCommand::Find, cx))
                    .child(self.sheet_button(
                        "replace",
                        "type",
                        "Replace",
                        SheetCommand::Replace,
                        cx,
                    )),
            ))
    }

    /// The tabs after Home.
    pub(super) fn sheet_ribbon(&self, bar: Div, tab: usize, cx: &mut Context<Self>) -> Div {
        match super::TABS.get(tab) {
            Some(&"Insert") => bar.child(group("Charts", self.chart_buttons(cx))),
            Some(&"Layout") => bar
                .child(group(
                    "Functions",
                    big("sum-big", "sigma", "AutoSum", self.send(AutoSum, |_| true)),
                ))
                .child(group(
                    "Names",
                    big(
                        "names",
                        "tag",
                        "Names",
                        Some(self.sheet_command(SheetCommand::Names, cx)),
                    ),
                )),
            Some(&"Review") => self.sheet_data_ribbon(bar, cx),
            Some(&"View") => bar.child(group(
                "Window",
                column().gap_0p5().child(self.sheet_menu(
                    "freeze-view",
                    "snowflake",
                    "Freeze",
                    SheetMenu::Freeze,
                    cx,
                )),
            )),
            _ => bar
                .items_center()
                .text_color(rgb(theme::MUTED))
                .child("Nothing here yet."),
        }
    }

    fn chart_buttons(&self, cx: &mut Context<Self>) -> Div {
        use ChartChoice as C;
        let kinds = [
            ("chart-new-column", "chart-column", "Column", C::Column),
            ("chart-new-bar", "chart-bar", "Bar", C::Bar),
            ("chart-new-line", "chart-line", "Line", C::Line),
            ("chart-new-pie", "chart-pie", "Pie", C::Pie),
            ("chart-new-scatter", "circle", "Scatter", C::Scatter),
        ];
        div()
            .flex()
            .gap_1()
            .children(kinds.map(|(id, icon, label, kind)| {
                let command = SheetCommand::InsertChart(kind);
                big(id, icon, label, Some(self.sheet_command(command, cx)))
            }))
    }

    /// A button that sends one command.
    fn sheet_button(
        &self,
        id: &'static str,
        name: &str,
        label: &'static str,
        command: SheetCommand,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        labelled(id, name, label, Some(self.sheet_command(command, cx)))
    }

    fn sheet_data_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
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
        let notes = div()
            .flex()
            .gap_1()
            .child(big(
                "note",
                "message-square-plus",
                "Note",
                Some(self.sheet_command(C::EditNote, cx)),
            ))
            .child(
                column()
                    .gap_0p5()
                    .child(self.sheet_button(
                        "note-next",
                        "message-square",
                        "Next note",
                        C::NextNote { back: false },
                        cx,
                    ))
                    .child(self.sheet_button(
                        "note-delete",
                        "trash-2",
                        "Delete note",
                        C::DeleteNotes,
                        cx,
                    )),
            );
        bar.child(group("Sort", sort))
            .child(group("Filter", filter))
            .child(group(
                "Entries",
                big(
                    "validation",
                    "list-checks",
                    "Allow only",
                    Some(self.sheet_command(C::Validation, cx)),
                ),
            ))
            .child(group("Notes", notes))
    }
}
