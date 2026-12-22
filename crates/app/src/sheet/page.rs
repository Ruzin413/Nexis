//! Commands of the Page Layout tab of a spreadsheet.

use ed_ui::actions::PageCommand;
use gpui::Context;

use super::SheetPane;

pub(super) fn run(_: &mut SheetPane, command: PageCommand, _: &mut Context<SheetPane>) {
    match command {}
}
