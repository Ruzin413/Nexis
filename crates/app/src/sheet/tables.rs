//! Tables of a spreadsheet: the commands of the Table tab, and what the
//! ribbon shows of a table and the styles.

use std::cell::RefCell;

use ed_grid::SheetView;
use ed_model::sheet::{Border, CellRange, CellRef, Table, TableLook, TableLooks, Theme};
use ed_ui::shell::{
    SheetTable, StyleTile, StyleTiles, TILE_COLS, TILE_ROWS, TableCommand, TablePart, TileCell,
};
use gpui::Context;

use super::SheetPane;

pub(super) fn run(pane: &mut SheetPane, command: TableCommand, cx: &mut Context<SheetPane>) {
    use ed_grid::TablePart as Part;
    let some = |style: &str| (!style.is_empty()).then(|| style.to_owned());
    if !matches!(command, TableCommand::Try(_) | TableCommand::EndTry) {
        pane.sheet.update(cx, |s, cx| s.leave_dialog(cx));
    }
    pane.sheet.clone().update(cx, |s, cx| match command {
        TableCommand::New => s.open_new_table(cx),
        TableCommand::Style(style) => {
            s.try_table_style(None, cx);
            match some(&style) {
                Some(style) => s.format_as_table(&style, cx),
                None => s.set_table_style(None, cx),
            }
        }
        TableCommand::Try(style) => s.try_table_style(Some(&style), cx),
        TableCommand::EndTry => s.try_table_style(None, cx),
        TableCommand::Toggle(part) => s.toggle_table_part(
            match part {
                TablePart::Header => Part::Header,
                TablePart::Totals => Part::Totals,
                TablePart::BandedRows => Part::RowStripes,
                TablePart::FirstColumn => Part::FirstColumn,
                TablePart::LastColumn => Part::LastColumn,
                TablePart::BandedColumns => Part::ColumnStripes,
                TablePart::Filter => Part::Filter,
            },
            cx,
        ),
        TableCommand::Rename => s.open_table_name(cx),
        TableCommand::Resize => s.open_table_size(cx),
        TableCommand::ToCells => s.table_to_range(cx),
        TableCommand::Select => s.select_table(cx),
    });
}

/// The table of the active cell, for the ribbon.
pub(super) fn state(sheet: &SheetView) -> Option<SheetTable> {
    sheet.table_state().map(|t| SheetTable {
        name: t.name,
        style: t.style,
        header: t.header,
        totals: t.totals,
        first_column: t.first_col,
        last_column: t.last_col,
        banded_rows: t.row_stripes,
        banded_columns: t.col_stripes,
        filter: t.filter,
    })
}

/// What the pictures of the styles depend on.
type Parts = (Theme, [bool; 6]);

/// The pictures of all styles, made anew when the colours of the workbook or
/// the parts of the table change.
#[derive(Default)]
pub(super) struct Tiles(RefCell<Option<(Parts, StyleTiles)>>);

impl Tiles {
    pub(super) fn of(&self, sheet: &SheetView, table: Option<&SheetTable>) -> StyleTiles {
        let parts = table.map_or([true, false, false, false, true, false], |t| {
            [
                t.header,
                t.totals,
                t.first_column,
                t.last_column,
                t.banded_rows,
                t.banded_columns,
            ]
        });
        let parts = (sheet.book().workbook().theme, parts);
        let mut made = self.0.borrow_mut();
        if let Some((_, tiles)) = made.as_ref().filter(|m| m.0 == parts) {
            return tiles.clone();
        }
        let tiles = StyleTiles(Some(draw(&parts)));
        *made = Some((parts, tiles.clone()));
        tiles
    }
}

fn draw((theme, parts): &Parts) -> std::rc::Rc<[StyleTile]> {
    let [
        header,
        totals,
        first_col,
        last_col,
        row_stripes,
        col_stripes,
    ] = *parts;
    let table = Table {
        range: CellRange {
            top: 0,
            left: 0,
            bottom: TILE_ROWS as u32 - 1,
            right: TILE_COLS as u32 - 1,
        },
        header,
        totals,
        first_col,
        last_col,
        row_stripes,
        col_stripes,
        ..Table::default()
    };
    let names = ed_model::sheet::style_names(false);
    names
        .filter_map(|name| {
            let looks = TableLooks::new(name, theme)?;
            let cell = |row: usize, col: usize| {
                let at = CellRef {
                    row: row as u32,
                    col: col as u32,
                };
                tile_cell(&looks.table(&table, at))
            };
            Some(StyleTile {
                name: name.into(),
                cells: std::array::from_fn(|r| std::array::from_fn(|c| cell(r, c))),
            })
        })
        .collect()
}

pub(super) fn tile_cell(look: &TableLook) -> TileCell {
    let line = |b: Option<Border>| b.map(|b| b.color.unwrap_or(0));
    TileCell {
        fill: look.fill,
        ink: look.font,
        top: line(look.borders.top),
        bottom: line(look.borders.bottom),
        left: line(look.borders.left),
        right: line(look.borders.right),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pictures_have_the_colours_of_the_styles() {
        let parts = (Theme::default(), [true, false, false, false, true, false]);
        let tiles = draw(&parts);
        assert_eq!(tiles.len(), 60);
        let tile = |name: &str| tiles.iter().find(|t| t.name == name).unwrap().cells;
        // Excel's usual look: a header in accent 1 with white text, and
        // shaded first, third... rows.
        let usual = tile("TableStyleMedium2");
        let accent = parts.0.0[4];
        assert_eq!(usual[0][0].fill, Some(accent));
        assert_eq!(usual[0][4].ink, Some(0xffffff));
        assert!(usual[1][2].fill.is_some());
        assert_eq!(usual[2][2].fill, None);
        let plain = tile("TableStyleLight1");
        assert_eq!(plain[0][0].fill, None);
        assert!(plain[0][0].bottom.is_some());
    }
}
