//! The Data tab of a spreadsheet. New buttons send `SheetCommand::Data`.

use super::Shell;
use super::ribbon::{Button, Group};
use crate::actions::{DataCommand, SheetCommand};

impl Shell {
    pub(super) fn sheet_data_groups(&self) -> Vec<Group> {
        vec![
            sheet_import_group(),
            self.sheet_sort_group(),
            self.sheet_advanced_group(),
            self.sheet_tools_group(),
            self.sheet_forecast_group(),
            sheet_outline_group(),
            self.refresh_group(),
        ]
    }

    fn sheet_advanced_group(&self) -> Group {
        self.sheet_filter_group().item(
            Button::new("filter-advanced", "funnel-conditions", "Advanced")
                .letters("Q")
                .help("Filter by conditions you write in cells, or copy the rows that fit to another place.")
                .does(SheetCommand::Data(DataCommand::AdvancedFilter)),
        )
    }

    fn sheet_tools_group(&self) -> Group {
        self.sheet_entries_group()
            .item(
                Button::new("text-to-columns", "split-columns", "Text to Columns")
                    .letters("E")
                    .help("Take texts such as “Ram, 25, Pokhara” apart into columns.")
                    .does(SheetCommand::Data(DataCommand::TextToColumns)),
            )
            .item(
                Button::new("flash-fill", "flash-fill", "Flash Fill")
                    .letters("FF")
                    .keys("Ctrl+E")
                    .help("Type one or two examples beside a list, such as only the first names: the other rows are filled in the same way.")
                    .does(SheetCommand::Data(DataCommand::FlashFill)),
            )
            .item(
            Button::new("remove-duplicates", "remove-repeats", "Remove Duplicates")
                .letters("M")
                .help(
                    "Take out rows that repeat an earlier one. You see how many before you agree.",
                )
                .does(SheetCommand::Data(DataCommand::RemoveDuplicates)),
        )
        .item(
            Button::new("consolidate", "consolidate", "Consolidate")
                .letters("N")
                .help("Add up lists from several places or sheets, such as one for each month, by the names in their rows and columns.")
                .does(SheetCommand::Data(DataCommand::Consolidate)),
        )
    }

    fn sheet_forecast_group(&self) -> Group {
        Group::new("forecast", "Forecast", "goal-seek").item(
            Button::new("scenarios", "scenarios", "Scenarios")
                .big()
                .letters("WS")
                .help("Keep several sets of values for the same cells, such as a good and a bad year, and show or compare them.")
                .does(SheetCommand::Data(DataCommand::Scenarios)),
        ).item(
            Button::new("data-table", "data-table", "Data Table")
                .big()
                .letters("WT")
                .help("Work out one formula for a whole list of values, or for every pair out of two lists, such as payments for different rates and terms.")
                .does(SheetCommand::Data(DataCommand::DataTable)),
        ).item(
            Button::new("goal-seek", "goal-seek", "Goal Seek")
                .big()
                .letters("WG")
                .help("Find the value that gives the result you want, such as the rate for a payment you can afford.")
                .does(SheetCommand::Data(DataCommand::GoalSeek)),
        ).item(
            Button::new("forecast-sheet", "forecast-sheet", "Forecast Sheet")
                .big()
                .letters("FC")
                .help("Continue values over time, such as sales by month, on a new sheet with a chart and how far the forecast may be off.")
                .does(SheetCommand::Data(DataCommand::Forecast)),
        )
    }
}

fn sheet_outline_group() -> Group {
    let button = |id, icon, label, letters, help: &'static str, command| {
        Button::new(id, icon, label)
            .letters(letters)
            .help(help)
            .does(SheetCommand::Data(command))
    };
    Group::new("outline", "Outline", "group-cells")
        .item(
            button(
                "group-cells",
                "group-cells",
                "Group",
                "GG",
                "Put the selected rows or columns into a group that folds with one click.",
                DataCommand::Group,
            )
            .big()
            .keys("Shift+Alt+Right"),
        )
        .item(
            button(
                "ungroup-cells",
                "ungroup-cells",
                "Ungroup",
                "UU",
                "Take the selected rows or columns out of their group.",
                DataCommand::Ungroup,
            )
            .big()
            .keys("Shift+Alt+Left"),
        )
        .item(
            button(
                "subtotal",
                "subtotal",
                "Subtotal",
                "B",
                "Put a line with a total after every group of rows with the same value.",
                DataCommand::Subtotal,
            )
            .big(),
        )
        .item(button(
            "open-groups",
            "open-groups",
            "Show Detail",
            "J",
            "Open the group at this cell.",
            DataCommand::ShowDetail,
        ))
        .item(button(
            "fold-groups",
            "fold-groups",
            "Hide Detail",
            "H",
            "Fold the group around this cell.",
            DataCommand::HideDetail,
        ))
        .item(button(
            "clear-groups",
            "x",
            "Clear Groups",
            "UC",
            "Take all groups of this sheet away. The cells stay as they are.",
            DataCommand::ClearGroups,
        ))
}

fn sheet_import_group() -> Group {
    Group::new("get-data", "Get Data", "import-text").item(
        Button::new("import-text", "import-text", "From Text/CSV")
            .big()
            .letters("FT")
            .help("Read a file of texts with commas, semicolons or tabs between them. You see the result and can change how it is read.")
            .does(SheetCommand::Data(DataCommand::ImportText)),
    )
}
