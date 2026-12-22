//! Commands of the Formulas tab of a spreadsheet.

use ed_ui::actions::FormulaCommand;
use gpui::Context;

use super::SheetPane;

pub(super) fn run(_: &mut SheetPane, command: FormulaCommand, _: &mut Context<SheetPane>) {
    match command {}
}
