//! The Home tab of a spreadsheet.

use gpui::{Context, Div, div, prelude::*};

use super::sheet::{SheetMenu, number_format_name};
use super::{Menu, Shell, column, group, labelled, tool_button};
use crate::actions::{
    AutoSum, CellVAlign, FormatCommand, MergeChoice, ParaAlign, Percent, RuleChoice, SheetCommand,
};
use crate::theme::{self, rgb};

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

impl Shell {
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
                    .child(self.sheet_menu("cells", "table", "Rows, columns", &CELLS, cx))
                    .child(self.sheet_menu(
                        "merge",
                        "table-cells-merge",
                        "Merge",
                        &MERGES,
                        cx,
                    )),
            ))
            .child(group(
                "Conditional formatting",
                column()
                    .gap_0p5()
                    .child(self.sheet_menu("rules", "list-checks", "Rules", &RULES, cx))
                    .child(self.sheet_menu(
                        "scales",
                        "paint-bucket",
                        "Bars, colours, icons",
                        &SCALES,
                        cx,
                    )),
            ))
            .child(group(
                "Editing",
                div()
                    .flex()
                    .gap_1()
                    .child(
                        column()
                            .gap_0p5()
                            .child(labelled(
                                "sum",
                                "sigma",
                                "AutoSum",
                                self.send(AutoSum, |_| true),
                            ))
                            .child(self.sheet_menu(
                                "fill-cells",
                                "copy-plus",
                                "Fill",
                                &FILLS,
                                cx,
                            )),
                    )
                    .child(
                        column()
                            .gap_0p5()
                            .child(self.sheet_menu(
                                "sort",
                                "funnel",
                                "Sort, filter",
                                &SORTS,
                                cx,
                            ))
                            .child(self.sheet_button(
                                "replace",
                                "search",
                                "Find, replace",
                                SheetCommand::Replace,
                                cx,
                            )),
                    ),
            ))
    }
}
