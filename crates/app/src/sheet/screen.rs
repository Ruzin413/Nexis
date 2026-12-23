//! The View tab of a spreadsheet.

use ed_grid::SheetView;
use ed_ui::actions::{SheetViewCommand, SheetViewState};
use gpui::Context;

use super::SheetPane;

pub(super) fn run(pane: &mut SheetPane, command: SheetViewCommand, cx: &mut Context<SheetPane>) {
    use SheetViewCommand as C;
    pane.sheet.update(cx, |s, cx| match command {
        C::Gridlines => s.change_screen("Gridlines", |v| v.gridlines = !v.gridlines, cx),
        C::Headings => s.change_screen("Headings", |v| v.headings = !v.headings, cx),
        C::FormulaBar => s.show_formula_bar(!s.shows_formula_bar(), cx),
        C::Zoom(percent) => s.set_zoom(percent, cx),
        C::ZoomIn => s.zoom_step(true, cx),
        C::ZoomOut => s.zoom_step(false, cx),
        C::ZoomToSelection => s.zoom_to_selection(cx),
        C::Split => s.toggle_split(cx),
    });
}

pub(super) fn state(sheet: &SheetView) -> SheetViewState {
    let screen = sheet.screen();
    SheetViewState {
        gridlines: screen.is_none_or(|s| s.gridlines),
        headings: screen.is_none_or(|s| s.headings),
        formula_bar: sheet.shows_formula_bar(),
        zoom: screen.map_or(100, |s| s.zoom),
        split: sheet.is_split(),
    }
}
