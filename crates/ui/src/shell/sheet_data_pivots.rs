//! The Pivot Table tab of a spreadsheet, while the active cell is in one, and
//! the button that makes one.

use gpui::SharedString;

use super::Shell;
use super::ribbon::{Button, Choices, Entry, Group};
use super::sheet_data_tables::{StyleTiles, style_choices};
use crate::actions::SheetCommand;

/// How the fields of the rows share columns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PivotShape {
    #[default]
    Compact,
    Outline,
    Tabular,
}

/// The pivot table of the active cell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SheetPivot {
    pub name: String,
    pub style: Option<String>,
    pub shape: PivotShape,
    pub row_total: bool,
    pub col_total: bool,
    pub row_headers: bool,
    pub col_headers: bool,
    pub banded_rows: bool,
    pub banded_columns: bool,
    pub subtotals: bool,
    /// The pane with the fields shows.
    pub fields: bool,
    /// It has something Nexis cannot work out, so its fields stay.
    pub locked: bool,
    pub can_group: bool,
    pub grouped: bool,
    pub can_fold: bool,
}

/// What a pivot table shows or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PivotPiece {
    /// The row at the bottom with the totals of the columns.
    RowTotal,
    /// The column at the right with the totals of the rows.
    ColumnTotal,
    RowHeaders,
    ColumnHeaders,
    BandedRows,
    BandedColumns,
    Subtotals,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PivotCommand {
    /// Opens the dialog for a new one.
    New,
    Refresh,
    RefreshAll,
    Source,
    Rename,
    /// An empty name takes the style away.
    Style(SharedString),
    /// Shows a style without changing the file, until `EndTry`.
    Try(SharedString),
    EndTry,
    Toggle(PivotPiece),
    Shape(PivotShape),
    Fields,
    /// Folds the groups, or opens them.
    Fold(bool),
    Group,
    Ungroup,
    Clear,
    Delete,
}

impl From<PivotCommand> for super::ribbon::Act {
    fn from(command: PivotCommand) -> Self {
        SheetCommand::Pivot(command).into()
    }
}

impl Shell {
    /// For the Insert tab.
    pub(super) fn new_pivot_button(&self) -> Button {
        Button::new("new-pivot", "pivot-table", "Pivot Table")
            .big()
            .letters("V")
            .help("Sums up a long list by whatever you choose, such as the sales of each month and place. The list itself stays as it is.")
            .enabled(self.sheet_format.pivot.is_none())
            .does(PivotCommand::New)
    }

    /// For the Data tab.
    pub(super) fn refresh_group(&self) -> Group {
        Group::new("data-refresh", "Refresh", "refresh-all").item(
            Button::new("refresh-all", "refresh-all", "Refresh All")
                .big()
                .keys("Ctrl+Alt+F5")
                .letters("R")
                .help("Works out all pivot tables of the file anew from the cells they sum up.")
                .enabled(self.sheet_format.has_pivots)
                .does(PivotCommand::RefreshAll),
        )
    }

    fn pivot_style_choices(&self) -> Choices {
        let pivot = self.sheet_format.pivot.as_ref();
        style_choices(
            self.pivot_tiles(),
            pivot.map(|t| t.style.as_deref().unwrap_or_default()),
            |s| SheetCommand::Pivot(PivotCommand::Style(s)),
            |s| SheetCommand::Pivot(PivotCommand::Try(s)),
            SheetCommand::Pivot(PivotCommand::EndTry),
        )
    }

    fn pivot_tiles(&self) -> &StyleTiles {
        &self.sheet_format.pivot_styles
    }

    /// The Pivot Table tab.
    pub(super) fn sheet_pivot_groups(&self) -> Vec<Group> {
        let pivot = self.sheet_format.pivot.clone().unwrap_or_default();
        let open = !pivot.locked;
        let part = |id, icon: &'static str, label, on, part, help: &'static str| {
            Button::new(id, icon, label)
                .on(on)
                .help(help)
                .does(PivotCommand::Toggle(part))
        };
        let data = Group::new("pivot-data", "Data", "refresh")
            .item(
                Button::new("pivot-refresh", "refresh", "Refresh")
                    .big()
                    .keys("Alt+F5")
                    .letters("F")
                    .help("Works out the table anew from the cells it sums up.")
                    .enabled(open)
                    .does(PivotCommand::Refresh),
            )
            .item(
                Button::new("pivot-rename", "tag", pivot.name.clone())
                    .letters("A")
                    .help("The name of the pivot table. Click to change it.")
                    .does(PivotCommand::Rename),
            )
            .item(
                Button::new("pivot-source", "pivot-source", "Change Source")
                    .letters("I")
                    .help("Lets the table sum up other cells, such as a list that got longer.")
                    .enabled(open)
                    .does(PivotCommand::Source),
            )
            .item(
                Button::new("pivot-fields", "panel-right", "Fields")
                    .letters("L")
                    .on(pivot.fields)
                    .help("The pane where you choose what the rows, columns and values show.")
                    .does(PivotCommand::Fields),
            );
        let groups = Group::new("pivot-groups", "Groups", "group-cells")
            .item(
                Button::new("pivot-open", "open-groups", "Open All")
                    .letters("E")
                    .help("Shows what is inside every group of this field.")
                    .enabled(open && pivot.can_fold)
                    .does(PivotCommand::Fold(false)),
            )
            .item(
                Button::new("pivot-fold", "fold-groups", "Fold All")
                    .letters("P")
                    .help("Leaves one line for every group of this field.")
                    .enabled(open && pivot.can_fold)
                    .does(PivotCommand::Fold(true)),
            )
            .split()
            .item(
                Button::new("pivot-group", "group-cells", "Group")
                    .keys("Alt+Shift+Right")
                    .letters("G")
                    .help("Puts dates together by month, quarter or year, and numbers by steps.")
                    .enabled(open && pivot.can_group)
                    .does(PivotCommand::Group),
            )
            .item(
                Button::new("pivot-ungroup", "ungroup-cells", "Ungroup")
                    .keys("Alt+Shift+Left")
                    .letters("U")
                    .help("Shows the single dates or numbers again.")
                    .enabled(open && pivot.grouped)
                    .does(PivotCommand::Ungroup),
            );
        let shape = pivot.shape;
        let layout = Group::new("pivot-layout", "Layout", "pivot-form")
            .item(
                Button::new("pivot-shape", "pivot-form", "Layout")
                    .big()
                    .letters("Y")
                    .help("Whether the fields of the rows share one column.")
                    .enabled(open)
                    .drop(move |_, _| {
                        let entry = |name: &'static str, help: &'static str, to| {
                            Entry::new(name)
                                .help(help)
                                .on(shape == to)
                                .does(PivotCommand::Shape(to))
                        };
                        Choices::new([
                            entry(
                                "Compact",
                                "All fields in one column, the inner ones set in.",
                                PivotShape::Compact,
                            ),
                            entry(
                                "Outline",
                                "A column for each field, sums above the details.",
                                PivotShape::Outline,
                            ),
                            entry(
                                "Table",
                                "A column for each field, sums below the details.",
                                PivotShape::Tabular,
                            ),
                        ])
                    }),
            )
            .item(
                part(
                    "pivot-subtotals",
                    "subtotal",
                    "Subtotals",
                    pivot.subtotals,
                    PivotPiece::Subtotals,
                    "Shows a sum for every group.",
                )
                .enabled(open && pivot.can_fold)
                .letters("B"),
            )
            .item(
                part(
                    "pivot-total-row",
                    "table-total",
                    "Total Row",
                    pivot.row_total,
                    PivotPiece::RowTotal,
                    "Shows the sum of every column at the bottom.",
                )
                .enabled(open),
            )
            .item(
                part(
                    "pivot-total-column",
                    "sigma",
                    "Total Column",
                    pivot.col_total,
                    PivotPiece::ColumnTotal,
                    "Shows the sum of every row at the right end.",
                )
                .enabled(open),
            );
        let styles = Group::new("pivot-styles", "Styles", "table-style")
            .item(
                Button::new("pivot-all-styles", "table-style", "Styles")
                    .big()
                    .letters("S")
                    .help("Every look for a pivot table. The sheet shows the one the mouse is on.")
                    .drop(|shell, _| shell.pivot_style_choices()),
            )
            .item(part(
                "pivot-row-headers",
                "panel-left",
                "Row Headers",
                pivot.row_headers,
                PivotPiece::RowHeaders,
                "Makes the names of the rows stand out.",
            ))
            .item(part(
                "pivot-col-headers",
                "panel-top",
                "Column Headers",
                pivot.col_headers,
                PivotPiece::ColumnHeaders,
                "Makes the names of the columns stand out.",
            ))
            .split()
            .item(part(
                "pivot-banded-rows",
                "rows-3",
                "Banded Rows",
                pivot.banded_rows,
                PivotPiece::BandedRows,
                "Sets every other row apart.",
            ))
            .item(part(
                "pivot-banded-columns",
                "columns-3",
                "Banded Columns",
                pivot.banded_columns,
                PivotPiece::BandedColumns,
                "Sets every other column apart.",
            ));
        let end = Group::new("pivot-end", "Remove", "trash-2")
            .item(
                Button::new("pivot-clear", "remove-formatting", "Clear Fields")
                    .letters("C")
                    .help("Takes all fields out, to begin anew.")
                    .enabled(open)
                    .does(PivotCommand::Clear),
            )
            .item(
                Button::new("pivot-delete", "trash-2", "Delete")
                    .letters("D")
                    .help("Removes the pivot table. The list it sums up stays.")
                    .does(PivotCommand::Delete),
            );
        vec![data, groups, layout, styles, end]
    }
}
