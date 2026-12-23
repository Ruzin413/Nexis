//! The lists of the Table tab, and the grid that inserts a table.

use gpui::{Context, Div, Stateful, div, prelude::*, px};

use super::word::{Entry, plain};
use super::{HIGHLIGHTS, SHAPE_COLORS, Shell};
use crate::actions::{CellLines, TABLE_DESIGNS, TABLE_PARTS, WordCommand, WordTable};
use crate::theme::{self, rgb};

const TABLE_ROWS: usize = 8;
const TABLE_COLUMNS: usize = 10;
const LINES: [(CellLines, &str); 8] = [
    (CellLines::All, "All lines"),
    (CellLines::Outside, "Outside lines"),
    (CellLines::Inside, "Inside lines"),
    (CellLines::Top, "Top line"),
    (CellLines::Bottom, "Bottom line"),
    (CellLines::Left, "Left line"),
    (CellLines::Right, "Right line"),
    (CellLines::None, "No lines"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TableMenu {
    Insert,
    Delete,
    Split,
    Fill,
    Lines,
    Design,
    Parts,
}

impl Shell {
    pub(super) fn table_menu_items(&self, menu: TableMenu) -> Vec<Entry> {
        use WordCommand as C;
        use WordTable as T;
        let table = self.word_ribbon.state.table.unwrap_or_default();
        let colors = || SHAPE_COLORS.iter().chain(HIGHLIGHTS[1..].iter());
        match menu {
            TableMenu::Insert => vec![
                plain("Row above", C::Table(T::RowAbove)),
                plain("Row below", C::Table(T::RowBelow)),
                plain("Column to the left", C::Table(T::ColumnLeft)),
                plain("Column to the right", C::Table(T::ColumnRight)),
            ],
            TableMenu::Delete => vec![
                plain("Delete rows", C::Table(T::DeleteRows)),
                plain("Delete columns", C::Table(T::DeleteColumns)),
                plain("Delete table", C::Table(T::DeleteTable)),
            ],
            TableMenu::Split => [(1, 1), (2, 1), (3, 1), (4, 1), (1, 2), (2, 2), (1, 3)]
                .into_iter()
                .map(|(columns, rows)| {
                    let label = match (columns, rows) {
                        (1, 1) => "Undo a merge".to_string(),
                        (c, 1) => format!("{c} columns"),
                        (1, r) => format!("{r} rows"),
                        (c, r) => format!("{c} columns, {r} rows"),
                    };
                    plain(label, C::Table(T::Split { columns, rows }))
                })
                .collect(),
            TableMenu::Fill => colors()
                .map(|(c, name)| {
                    let command = C::Table(T::Fill(*c));
                    ((*name).into(), command, false, Some(*c))
                })
                .collect(),
            TableMenu::Lines => LINES
                .iter()
                .map(|(l, name)| plain(*name, C::Table(T::Lines(*l))))
                .collect(),
            TableMenu::Design => TABLE_DESIGNS
                .iter()
                .enumerate()
                .map(|(i, (name, head, _))| {
                    let on = table.design == Some(i);
                    (
                        (*name).into(),
                        C::Table(T::Design(i)),
                        on,
                        Some(Some(*head)),
                    )
                })
                .collect(),
            TableMenu::Parts => TABLE_PARTS
                .iter()
                .enumerate()
                .map(|(i, name)| ((*name).into(), C::Table(T::Part(i)), table.parts[i], None))
                .chain([(
                    "Header row on every page".into(),
                    C::Table(T::RepeatHeader),
                    table.repeats,
                    None,
                )])
                .collect(),
        }
    }

    /// The Table list: the size is where the mouse is.
    pub(super) fn word_table_sizes(&self, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let (rows, columns) = self.word_ribbon.table;
        let label = match rows {
            0 => "Insert table".to_string(),
            _ => format!("{columns} \u{d7} {rows} table"),
        };
        let mut cell = |r: usize, c: usize| {
            let on = r < rows && c < columns;
            let insert = WordCommand::InsertTable {
                rows: r + 1,
                columns: c + 1,
            };
            div()
                .id(("word-table-cell", r * TABLE_COLUMNS + c))
                .size(px(16.))
                .border_1()
                .border_color(rgb(if on { theme::WORD } else { theme::BORDER }))
                .when(on, |d| d.bg(rgb(theme::PRESSED)))
                .cursor_pointer()
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if this.word_ribbon.table != (r + 1, c + 1) {
                        this.word_ribbon.table = (r + 1, c + 1);
                        cx.notify();
                    }
                }))
                .on_click(self.word(insert, cx))
        };
        let mut out = vec![div().id("word-table-size").px_1().child(label)];
        for r in 0..TABLE_ROWS {
            let cells: Vec<_> = (0..TABLE_COLUMNS).map(|c| cell(r, c)).collect();
            let row = div().id(("word-table-row", r)).flex().gap_0p5();
            out.push(row.children(cells));
        }
        out
    }
}
