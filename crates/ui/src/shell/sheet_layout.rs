//! The Page Layout tab of a spreadsheet. The groups for paper send
//! `SheetCommand::Page`.

use gpui::{Context, Div};

use super::Shell;

impl Shell {
    pub(super) fn sheet_layout_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        bar.child(self.sheet_arrange_group(cx))
    }
}
