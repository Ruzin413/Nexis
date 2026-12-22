//! Pivot tables: the commands of their tab, and what the ribbon shows of one.

use std::cell::RefCell;

use ed_grid::{PivotPart, SheetView};
use ed_model::sheet::{
    CellRange, CellRef, LineKind, Pivot, PivotForm, PivotLayout, PivotLine, TableLooks, Theme,
};
use ed_ui::shell::{
    PivotCommand, PivotPiece, PivotShape, SheetPivot, StyleTile, StyleTiles, TILE_COLS, TILE_ROWS,
};
use gpui::Context;

use super::SheetPane;
use super::tables::tile_cell;

pub(super) fn run(pane: &mut SheetPane, command: PivotCommand, cx: &mut Context<SheetPane>) {
    let some = |style: &str| (!style.is_empty()).then(|| style.to_owned());
    if !matches!(command, PivotCommand::Try(_) | PivotCommand::EndTry) {
        pane.sheet.update(cx, |s, cx| s.leave_dialog(cx));
    }
    pane.sheet.clone().update(cx, |s, cx| match command {
        PivotCommand::New => s.open_new_pivot(cx),
        PivotCommand::Refresh => s.refresh_pivot(cx),
        PivotCommand::RefreshAll => s.refresh_all_pivots(cx),
        PivotCommand::Source => s.open_pivot_source(cx),
        PivotCommand::Rename => s.open_pivot_name(cx),
        PivotCommand::Style(style) => {
            s.try_pivot_style(None, cx);
            s.set_pivot_style(some(&style).as_deref(), cx);
        }
        PivotCommand::Try(style) => s.try_pivot_style(Some(&style), cx),
        PivotCommand::EndTry => s.try_pivot_style(None, cx),
        PivotCommand::Toggle(piece) => s.toggle_pivot_part(
            match piece {
                PivotPiece::RowTotal => PivotPart::RowTotal,
                PivotPiece::ColumnTotal => PivotPart::ColumnTotal,
                PivotPiece::RowHeaders => PivotPart::RowHeaders,
                PivotPiece::ColumnHeaders => PivotPart::ColumnHeaders,
                PivotPiece::BandedRows => PivotPart::RowStripes,
                PivotPiece::BandedColumns => PivotPart::ColumnStripes,
                PivotPiece::Subtotals => PivotPart::Subtotals,
            },
            cx,
        ),
        PivotCommand::Shape(shape) => s.set_pivot_form(
            match shape {
                PivotShape::Compact => PivotForm::Compact,
                PivotShape::Outline => PivotForm::Outline,
                PivotShape::Tabular => PivotForm::Tabular,
            },
            cx,
        ),
        PivotCommand::Fields => s.toggle_pivot_fields(cx),
        PivotCommand::Fold(folded) => s.fold_pivot_field(folded, cx),
        PivotCommand::Group => s.open_pivot_group(cx),
        PivotCommand::Ungroup => s.ungroup_pivot(cx),
        PivotCommand::Clear => s.clear_pivot(cx),
        PivotCommand::Delete => s.delete_pivot(cx),
    });
}

/// The pivot table of the active cell, for the ribbon.
pub(super) fn state(sheet: &SheetView) -> Option<SheetPivot> {
    sheet.pivot_state().map(|p| SheetPivot {
        name: p.name,
        style: p.style,
        shape: match p.form {
            PivotForm::Compact => PivotShape::Compact,
            PivotForm::Outline => PivotShape::Outline,
            PivotForm::Tabular => PivotShape::Tabular,
        },
        row_total: p.row_total,
        col_total: p.col_total,
        row_headers: p.row_headers,
        col_headers: p.col_headers,
        banded_rows: p.row_stripes,
        banded_columns: p.col_stripes,
        subtotals: p.subtotals,
        fields: p.fields,
        locked: p.locked,
        can_group: p.can_group,
        grouped: p.grouped,
        can_fold: p.can_fold,
    })
}

/// What the pictures of the styles depend on: the colours of the workbook,
/// and headers and stripes of rows and columns.
type Parts = (Theme, [bool; 4]);

/// The pictures of all styles, made when a pivot table is first chosen and
/// anew when they would look different.
#[derive(Default)]
pub(super) struct Tiles(RefCell<Option<(Parts, StyleTiles)>>);

impl Tiles {
    pub(super) fn of(&self, sheet: &SheetView, pivot: Option<&SheetPivot>) -> StyleTiles {
        let Some(p) = pivot else {
            return StyleTiles::default();
        };
        let on = [
            p.row_headers,
            p.col_headers,
            p.banded_rows,
            p.banded_columns,
        ];
        let parts = (sheet.book().workbook().theme, on);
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
    let [row_headers, col_headers, row_stripes, col_stripes] = *parts;
    let line = |kind| PivotLine {
        kind,
        ..PivotLine::default()
    };
    let lines = |inner: usize| {
        let mut lines = vec![line(LineKind::Item); inner];
        lines.push(line(LineKind::GrandTotal));
        lines
    };
    let pivot = Pivot {
        range: CellRange {
            top: 0,
            left: 0,
            bottom: TILE_ROWS as u32 - 1,
            right: TILE_COLS as u32 - 1,
        },
        row_headers,
        col_headers,
        row_stripes,
        col_stripes,
        layout: PivotLayout {
            header_rows: 1,
            header_cols: 1,
            rows: lines(TILE_ROWS - 2),
            cols: lines(TILE_COLS - 2),
        }
        .into(),
        ..Pivot::default()
    };
    let names = ed_model::sheet::style_names(true);
    names
        .filter_map(|name| {
            let looks = TableLooks::new(name, theme)?;
            let cell = |row: usize, col: usize| {
                let at = CellRef {
                    row: row as u32,
                    col: col as u32,
                };
                tile_cell(&looks.pivot(&pivot, at))
            };
            Some(StyleTile {
                name: name.into(),
                cells: std::array::from_fn(|r| std::array::from_fn(|c| cell(r, c))),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pictures_have_the_colours_of_the_styles() {
        let parts = (Theme::default(), [true, true, false, false]);
        let tiles = draw(&parts);
        assert_eq!(tiles.len(), 84);
        let tile = |name: &str| tiles.iter().find(|t| t.name == name).unwrap().cells;
        // Excel's usual look: a header and a total in a light shade of
        // accent 1, with a line between them and the rest.
        let usual = tile("PivotStyleLight16");
        assert!(usual[0][0].fill.is_some());
        assert_eq!(usual[0][0].fill, usual[4][3].fill);
        assert_eq!(usual[2][2].fill, None);
        assert!(usual[0][0].bottom.is_some());
        // Excel calls its colour "Accent 1, Darker 25%".
        let medium = tile("PivotStyleMedium2");
        assert_eq!(medium[0][1].fill, Some(0x305496));
    }
}
