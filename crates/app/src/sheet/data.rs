//! Commands of the Data tab of a spreadsheet.

use ed_ui::actions::DataCommand;
use gpui::Context;

use super::SheetPane;

pub(super) fn run(pane: &mut SheetPane, command: DataCommand, cx: &mut Context<SheetPane>) {
    pane.sheet.update(cx, |s, cx| s.leave_dialog(cx));
    pane.sheet.update(cx, |s, cx| match command {
        DataCommand::AdvancedFilter => s.open_advanced_filter(cx),
        DataCommand::FlashFill => s.flash_fill(cx),
        DataCommand::TextToColumns => s.open_split(cx),
        DataCommand::RemoveDuplicates => s.open_repeats(cx),
        DataCommand::GoalSeek => s.open_goal_seek(cx),
        DataCommand::Group => s.group_lines(true, cx),
        DataCommand::Ungroup => s.group_lines(false, cx),
        DataCommand::ClearGroups => s.clear_outline(cx),
        DataCommand::Subtotal => s.open_subtotals(cx),
        DataCommand::ShowDetail => s.fold_here(false, cx),
        DataCommand::HideDetail => s.fold_here(true, cx),
    });
}
