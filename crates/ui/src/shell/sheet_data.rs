//! The Data tab of a spreadsheet. New buttons send `SheetCommand::Data`.

use gpui::{Context, Div, prelude::*};

use super::Shell;

impl Shell {
    pub(super) fn sheet_data_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        bar.child(self.sheet_sort_group(cx))
            .child(self.sheet_filter_group(cx))
            .child(self.sheet_entries_group(cx))
    }
}
