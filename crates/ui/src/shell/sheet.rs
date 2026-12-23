//! The ribbon of a spreadsheet: its tabs, and what they share. Every tab has
//! a file of its own beside this one.

use super::Shell;
use super::ribbon::{Button, Choices, Entry, Group};
use crate::actions::{BorderChoice, SheetCommand};

/// Places of the tabs. The first ones are those of [`super::TABS`], so that
/// Home stays Home when another file comes to the front.
const INSERT_TAB: usize = 2;
const LAYOUT_TAB: usize = 3;
const REVIEW_TAB: usize = 4;
const VIEW_TAB: usize = 5;
const FORMULAS_TAB: usize = 6;
const DATA_TAB: usize = 7;
/// Only while the active cell is in a table.
const TABLE_TAB: usize = 8;
/// Only while a chart is chosen.
const CHART_TAB: usize = 9;
/// Only while the active cell is in a pivot table.
const PIVOT_TAB: usize = 10;
/// Only while a shape or picture is selected.
const OBJECT_TAB: usize = 11;
/// Only while the active cell has a sparkline.
const SPARK_TAB: usize = 12;
/// Only while a header or footer is typed on its page.
const HEADER_TAB: usize = 13;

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

/// Fill colors offered for cells.
pub const CELL_FILLS: [(Option<u32>, &str); 11] = [
    (None, "No fill"),
    (Some(0xFFFF00), "Yellow"),
    (Some(0xFFF2CC), "Light yellow"),
    (Some(0xFCE4D6), "Light orange"),
    (Some(0xE2EFDA), "Light green"),
    (Some(0xDDEBF7), "Light blue"),
    (Some(0xD9D9D9), "Light gray"),
    (Some(0xFFC000), "Orange"),
    (Some(0x92D050), "Green"),
    (Some(0x00B0F0), "Blue"),
    (Some(0xFF0000), "Red"),
];

pub(super) const BORDERS: [(BorderChoice, &str); 8] = [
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

/// A list of commands by their names.
pub(super) fn entries(list: &'static [(SheetCommand, &'static str)]) -> Choices {
    Choices::new(
        list.iter()
            .map(|(command, name)| Entry::new(*name).does(command.clone())),
    )
}

impl Shell {
    /// The spreadsheet's tabs, with those of what is chosen.
    pub(super) fn sheet_tabs(&self) -> Vec<(usize, &'static str)> {
        let f = &self.sheet_format;
        let table = f.table.as_ref().map(|_| (TABLE_TAB, "Table"));
        let pivot = f.pivot.as_ref().map(|_| (PIVOT_TAB, "Pivot Table"));
        let chart = f.chart.map(|_| (CHART_TAB, "Chart"));
        let tabs = TABS.into_iter().chain(table).chain(pivot);
        let object = self.sheet_object_tab().map(|name| (OBJECT_TAB, name));
        let spark = f.more.spark.map(|_| (SPARK_TAB, "Sparkline"));
        let header = f.page.header.map(|_| (HEADER_TAB, "Header & Footer"));
        tabs.chain(chart)
            .chain(object)
            .chain(spark)
            .chain(header)
            .collect()
    }

    /// Opens the tab for a header when one starts to be typed.
    pub(super) fn follow_sheet_header(&mut self, typed: bool) {
        let here = self.kind == super::Kind::Excel && self.tab != 0;
        match self.sheet_format.page.header {
            Some(_) if !typed && here => (self.tab, self.menu) = (HEADER_TAB, None),
            None if typed && self.tab == HEADER_TAB => (self.tab, self.menu) = (LAYOUT_TAB, None),
            _ => {}
        }
    }

    pub(super) fn sheet_groups(&self) -> Vec<Group> {
        match self.tab {
            1 => self.sheet_home_groups(),
            INSERT_TAB => self.sheet_insert_groups(),
            LAYOUT_TAB => self.sheet_layout_groups(),
            FORMULAS_TAB => self.sheet_formulas_groups(),
            DATA_TAB => self.sheet_data_groups(),
            REVIEW_TAB => self.sheet_review_groups(),
            TABLE_TAB => self.sheet_table_groups(),
            PIVOT_TAB => self.sheet_pivot_groups(),
            CHART_TAB => self.sheet_chart_groups(),
            OBJECT_TAB => self.sheet_object_groups(),
            SPARK_TAB => self.sheet_spark_groups(),
            HEADER_TAB => self.sheet_header_groups(),
            _ => self.sheet_view_groups(),
        }
    }

    pub(super) fn sheet_sort_group(&self) -> Group {
        use SheetCommand as C;
        Group::new("sort-group", "Sort", "list-ordered")
            .item(
                Button::new("sort-by", "list-ordered", "Sort")
                    .big()
                    .letters("SS")
                    .help("Put the rows in order by one or more columns.")
                    .does(C::OpenSort),
            )
            .item(
                Button::new("sort-up", "arrow-down-a-z", "A to Z")
                    .letters("SA")
                    .help("Smallest first, by the column of this cell.")
                    .does(C::Sort { descending: false }),
            )
            .item(
                Button::new("sort-down", "arrow-down-z-a", "Z to A")
                    .letters("SD")
                    .help("Largest first, by the column of this cell.")
                    .does(C::Sort { descending: true }),
            )
    }

    pub(super) fn sheet_filter_group(&self) -> Group {
        use SheetCommand as C;
        Group::new("filter-group", "Filter", "funnel")
            .item(
                Button::new("filter", "funnel", "Filter")
                    .big()
                    .letters("T")
                    .keys("Ctrl+Shift+L")
                    .help("Buttons in the heading that choose which rows show.")
                    .does(C::ToggleFilter),
            )
            .item(
                Button::new("filter-cell", "check", "By This Value")
                    .letters("TV")
                    .help("Show only the rows that have the value of this cell.")
                    .does(C::FilterByCell),
            )
            .item(
                Button::new("filter-again", "rotate-ccw", "Filter Again")
                    .letters("Y")
                    .help("Look at the rows again after cells changed.")
                    .does(C::ReapplyFilter),
            )
            .item(
                Button::new("filter-clear", "x", "Clear")
                    .letters("C")
                    .help("Show every row again.")
                    .does(C::ClearFilter),
            )
    }

    /// What the cells take.
    pub(super) fn sheet_entries_group(&self) -> Group {
        Group::new("entries", "Data Tools", "list-checks").item(
            Button::new("validation", "list-checks", "Data Validation")
                .big()
                .letters("V")
                .help("Say what may be typed here: a list, a number, a date.")
                .does(SheetCommand::Validation),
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
            [
                "File",
                "Home",
                "Insert",
                "Page Layout",
                "Formulas",
                "Data",
                "Review",
                "View"
            ]
        );
    }
}
