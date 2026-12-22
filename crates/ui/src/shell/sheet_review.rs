//! The Review tab of a spreadsheet.

use super::Shell;
use super::ribbon::{Button, Group};
use crate::actions::SheetCommand;

impl Shell {
    pub(super) fn sheet_review_groups(&self) -> Vec<Group> {
        use SheetCommand as C;
        let has = self.sheet_format.note;
        vec![
            self.sheet_comments_group(),
            Group::new("notes", "Notes", "message-square")
                .item(
                    Button::new(
                        "note",
                        "message-square-plus",
                        if has { "Edit Note" } else { "New Note" },
                    )
                    .big()
                    .letters("T")
                    .keys("Shift+F2")
                    .help("A yellow note that belongs to this cell.")
                    .enabled(!self.sheet_format.more.comment)
                    .does(C::EditNote),
                )
                .item(
                    Button::new("note-back", "arrow-left", "Previous")
                        .letters("V")
                        .help("Go to the note before.")
                        .does(C::NextNote { back: true }),
                )
                .item(
                    Button::new("note-next", "arrow-right", "Next")
                        .letters("N")
                        .help("Go to the note after.")
                        .does(C::NextNote { back: false }),
                )
                .item(
                    Button::new("note-delete", "trash-2", "Delete")
                        .letters("D")
                        .help("Delete the notes of the selected cells.")
                        .does(C::DeleteNotes),
                ),
            self.sheet_protect_group(),
        ]
    }
}
