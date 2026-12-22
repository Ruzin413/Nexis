//! The groups of the Table tab.

use super::Shell;
use super::ribbon::{Button, Choices, Entry, Group};
use super::word_table::TableMenu;
use crate::actions::{CellVAlign, TABLE_DESIGNS, WordCommand, WordTable as T};

fn list(menu: TableMenu) -> impl Fn(&Shell, &mut gpui::Context<Shell>) -> Choices {
    move |shell, _| {
        let items = shell.table_menu_items(menu).into_iter();
        Choices::new(items.map(|(label, command, on, color)| {
            let entry = Entry::new(label).on(on).does(command);
            match color {
                Some(color) => entry.swatch(color),
                None => entry,
            }
        }))
    }
}

impl Shell {
    pub(super) fn word_table_groups(&self) -> Vec<Group> {
        let table = self.word_ribbon.state.table.unwrap_or_default();
        let design = table.design.map_or("Design", |d| TABLE_DESIGNS[d].0);
        let align = |id, icon, name, letters, to| {
            Button::new(id, icon, name)
                .letters(letters)
                .help("Where the text stands in the height of the cell.")
                .does(WordCommand::Table(T::VAlign(to)))
        };
        vec![
            Group::new("table-design", "Table Design", "layout-template")
                .item(
                    Button::new("design", "layout-template", design)
                        .letters("S")
                        .help("Colors and lines for the whole table.")
                        .drop(list(TableMenu::Design)),
                )
                .item(
                    Button::new("parts", "list-checks", "Options")
                        .letters("O")
                        .help("Which rows and columns of the design look different.")
                        .drop(list(TableMenu::Parts)),
                ),
            Group::new("table-rows", "Rows & Columns", "columns-3")
                .item(
                    Button::new("table-insert", "plus", "Insert")
                        .letters("I")
                        .help("New rows and columns beside this cell.")
                        .drop(list(TableMenu::Insert)),
                )
                .item(
                    Button::new("table-delete", "trash-2", "Delete")
                        .letters("D")
                        .help("Take rows, columns or the table away.")
                        .drop(list(TableMenu::Delete)),
                )
                .item(
                    Button::new("even-columns", "columns-3", "Even Columns")
                        .letters("E")
                        .help("Make all columns as wide as each other.")
                        .does(WordCommand::Table(T::EvenColumns)),
                ),
            Group::new("table-merge", "Merge", "table-cells-merge")
                .item(
                    Button::new("merge-cells", "table-cells-merge", "Merge Cells")
                        .letters("M")
                        .help("Make one cell of the selected ones.")
                        .enabled(table.several)
                        .does(WordCommand::Table(T::Merge)),
                )
                .item(
                    Button::new("split-cell", "table-cells-split", "Split Cell")
                        .letters("P")
                        .help("Make several cells of this one.")
                        .drop(list(TableMenu::Split)),
                ),
            Group::new("table-align", "Alignment", "align-middle")
                .item(align("cell-top", "align-top", "Top", "T", CellVAlign::Top))
                .item(align(
                    "cell-middle",
                    "align-middle",
                    "Middle",
                    "C",
                    CellVAlign::Middle,
                ))
                .item(align(
                    "cell-bottom",
                    "align-bottom",
                    "Bottom",
                    "B",
                    CellVAlign::Bottom,
                )),
            Group::new("table-cells", "Cells", "paint-bucket")
                .item(
                    Button::new("cell-fill", "paint-bucket", "Shading")
                        .letters("H")
                        .help("A color behind the selected cells.")
                        .drop(list(TableMenu::Fill)),
                )
                .item(
                    Button::new("cell-lines", "borders", "Borders")
                        .letters("L")
                        .help("Lines around the selected cells.")
                        .drop(list(TableMenu::Lines)),
                ),
        ]
    }
}
