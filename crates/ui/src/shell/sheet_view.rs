//! The View tab of a spreadsheet.

use gpui::{Context, Div, prelude::*};

use super::{Shell, column, group};
use crate::actions::SheetCommand;

const FREEZES: [(SheetCommand, &str); 4] = [
    (
        SheetCommand::FreezeHere,
        "Freeze above and left of the cell",
    ),
    (SheetCommand::FreezeTopRow, "Freeze top row"),
    (SheetCommand::FreezeFirstColumn, "Freeze first column"),
    (SheetCommand::Unfreeze, "Unfreeze"),
];

impl Shell {
    pub(super) fn sheet_view_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        bar.child(group(
            "Window",
            column().gap_0p5().child(self.sheet_menu(
                "freeze-view",
                "snowflake",
                "Freeze",
                &FREEZES,
                cx,
            )),
        ))
    }
}
