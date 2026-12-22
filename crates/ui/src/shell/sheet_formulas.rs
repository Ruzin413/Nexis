//! The Formulas tab of a spreadsheet. New buttons send
//! `SheetCommand::Formula`.

use gpui::{Context, Div, prelude::*};

use super::{Shell, big, group};
use crate::actions::{AutoSum, SheetCommand};

impl Shell {
    pub(super) fn sheet_formulas_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        bar.child(group(
            "Functions",
            big("sum-big", "sigma", "AutoSum", self.send(AutoSum, |_| true)),
        ))
        .child(group(
            "Names",
            big(
                "names",
                "tag",
                "Names",
                Some(self.sheet_command(SheetCommand::Names, cx)),
            ),
        ))
    }
}
