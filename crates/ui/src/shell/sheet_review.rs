//! The Review tab of a spreadsheet.

use gpui::{Context, Div, div, prelude::*};

use super::{Shell, big, column, group};
use crate::actions::SheetCommand;

impl Shell {
    pub(super) fn sheet_review_ribbon(&self, bar: Div, cx: &mut Context<Self>) -> Div {
        use SheetCommand as C;
        let notes = div()
            .flex()
            .gap_1()
            .child(big(
                "note",
                "message-square-plus",
                "Note",
                Some(self.sheet_command(C::EditNote, cx)),
            ))
            .child(
                column()
                    .gap_0p5()
                    .child(self.sheet_button(
                        "note-next",
                        "message-square",
                        "Next note",
                        C::NextNote { back: false },
                        cx,
                    ))
                    .child(self.sheet_button(
                        "note-delete",
                        "trash-2",
                        "Delete note",
                        C::DeleteNotes,
                        cx,
                    )),
            );
        bar.child(group("Notes", notes))
    }
}
