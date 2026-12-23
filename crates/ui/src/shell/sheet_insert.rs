//! The Insert tab of a spreadsheet, and the tab of a chosen chart.

use super::Shell;
use super::ribbon::{Button, Choices, Entry, Group};
use crate::actions::{ChartCommand, LegendPlace, SheetCommand};

/// The groups of the gallery, by their places in it.
const COLUMN: usize = 1;
const LINE: usize = 2;
const PIE: usize = 3;
const BAR: usize = 4;
const AREA: usize = 5;
const SCATTER: usize = 6;
const STOCK: usize = 7;
const SURFACE: usize = 8;
const RADAR: usize = 9;
const COMBO: usize = 10;
const HIERARCHY: usize = 11;
const STATISTICAL: usize = 12;
const WATERFALL: usize = 13;

fn kinds(group: usize) -> SheetCommand {
    SheetCommand::Chart(ChartCommand::Kinds(group))
}

fn charts_group() -> Group {
    let button = |id, icon, label, letters, help: &'static str, group| {
        Button::new(id, icon, label)
            .letters(letters)
            .help(help)
            .does(kinds(group))
    };
    Group::new("charts", "Charts", "chart-column")
        .item(
            button(
                "charts-recommended",
                "chart-recommended",
                "Recommended Charts",
                "R",
                "The kinds that suit the selected cells best, drawn with them.",
                0,
            )
            .big(),
        )
        .items([
            button(
                "charts-column",
                "chart-column",
                "Column",
                "C",
                "Compare values side by side.",
                COLUMN,
            ),
            button(
                "charts-line",
                "chart-line",
                "Line",
                "N1",
                "Show how values change over time.",
                LINE,
            ),
            button(
                "charts-pie",
                "chart-pie",
                "Pie",
                "Q",
                "Show the parts of a whole.",
                PIE,
            ),
            button(
                "charts-bar",
                "chart-bar",
                "Bar",
                "B",
                "Compare values with long names.",
                BAR,
            ),
            button(
                "charts-area",
                "chart-area",
                "Area",
                "K",
                "Show how a total changes over time.",
                AREA,
            ),
            button(
                "charts-scatter",
                "chart-scatter",
                "Scatter",
                "D",
                "Show how two rows of numbers go together.",
                SCATTER,
            ),
        ])
        .item(
            Button::new("charts-more", "chart-combined", "More Charts")
                .letters("SD")
                .help("Combined charts, histograms, waterfalls, treemaps, prices, radar and surfaces.")
                .drop(|_, _| {
                    Choices::new([
                        Entry::new("Column and line together").does(kinds(COMBO)),
                        Entry::new("Prices: high, low, close").does(kinds(STOCK)),
                        Entry::new("Radar").does(kinds(RADAR)),
                        Entry::new("Surface").does(kinds(SURFACE)),
                        Entry::line(),
                        Entry::new("Histogram, Pareto, box and whisker").does(kinds(STATISTICAL)),
                        Entry::new("Waterfall and funnel").does(kinds(WATERFALL)),
                        Entry::new("Treemap and sunburst").does(kinds(HIERARCHY)),
                        Entry::line(),
                        Entry::new("All kinds...").does(kinds(COLUMN)),
                    ])
                }),
        )
}

impl Shell {
    pub(super) fn sheet_insert_groups(&self) -> Vec<Group> {
        vec![
            Group::new("tables", "Tables", "table")
                .item(self.new_table_button())
                .item(self.new_pivot_button()),
            super::sheet_objects::illustrations_group(),
            charts_group(),
            super::sheet_more::sparklines_group(),
            self.sheet_links_group(),
            Group::new("sheet-text", "Text", "type")
                .item(super::sheet_objects::text_box_button())
                .item(super::sheet_objects::fancy_button())
                .item(self.sheet_header_button()),
            super::sheet_more::symbols_group(),
        ]
    }

    /// The Chart tab, while one is chosen.
    pub(super) fn sheet_chart_groups(&self) -> Vec<Group> {
        let now = self.sheet_format.chart.unwrap_or_default();
        let does = SheetCommand::Chart;
        let places = [
            (LegendPlace::None, "No legend"),
            (LegendPlace::Right, "On the right"),
            (LegendPlace::Left, "On the left"),
            (LegendPlace::Top, "Above"),
            (LegendPlace::Bottom, "Below"),
        ];
        vec![
            Group::new("chart-type", "Type", "chart-column").item(
                Button::new("chart-kind", "chart-column", "Change Type")
                    .big()
                    .letters("C")
                    .help("Draw the same cells as another kind of chart.")
                    .does(kinds(0)),
            ),
            Group::new("chart-data", "Data", "table")
                .item(
                    Button::new("chart-edit", "settings", "Edit Chart")
                        .big()
                        .letters("E")
                        .help(
                            "Titles, axes, colors, a second axis and the cells, beside the chart.",
                        )
                        .does(does(ChartCommand::Edit)),
                )
                .item(
                    Button::new("chart-switch", "switch-rows", "Switch Rows and Columns")
                        .big()
                        .letters("W")
                        .help("Rows become the colored series, or columns again.")
                        .does(does(ChartCommand::SwitchRows)),
                ),
            Group::new("chart-parts", "Show", "list-checks")
                .item(
                    Button::new("chart-title", "type", "Title")
                        .letters("T")
                        .help("A title above the chart.")
                        .on(now.title)
                        .does(does(ChartCommand::Title)),
                )
                .item(
                    Button::new("chart-labels", "tag", "Data Labels")
                        .letters("L")
                        .help("The value beside every point.")
                        .on(now.labels)
                        .does(does(ChartCommand::Labels)),
                )
                .item(
                    Button::new("chart-table", "table", "Data Table")
                        .letters("B")
                        .help("The numbers in a table below the chart.")
                        .on(now.table)
                        .enabled(now.axes)
                        .does(does(ChartCommand::Table)),
                )
                .item(
                    Button::new("chart-lines", "gridlines", "Gridlines")
                        .letters("G")
                        .help("Lines that help to read the values.")
                        .on(now.gridlines)
                        .enabled(now.axes)
                        .does(does(ChartCommand::Gridlines)),
                )
                .item(
                    Button::new("chart-legend", "list", "Legend")
                        .letters("N")
                        .help("What each color stands for.")
                        .drop(move |_, _| {
                            Choices::new(places.map(|(place, name)| {
                                Entry::new(name)
                                    .on(now.legend == place)
                                    .does(does(ChartCommand::Legend(place)))
                            }))
                        }),
                ),
            self.sheet_arrange_group(),
        ]
    }
}
