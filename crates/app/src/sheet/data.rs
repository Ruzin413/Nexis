//! Commands of the Data tab of a spreadsheet.

use ed_ui::actions::DataCommand;
use gpui::Context;

use super::SheetPane;

pub(super) fn run(_: &mut SheetPane, command: DataCommand, _: &mut Context<SheetPane>) {
    match command {}
}
