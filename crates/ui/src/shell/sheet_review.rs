//! The Review tab of a spreadsheet.

use super::Shell;
use super::ribbon::{Button, Group};
use super::sheet_proof::review;
use crate::actions::{SheetCommand, SheetReview};

impl Shell {
    pub(super) fn sheet_review_groups(&self) -> Vec<Group> {
        use SheetCommand as C;
        let has = self.sheet_format.note;
        vec![
            self.sheet_proof_group(),
            self.sheet_access_group(),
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
                )
                .item(
                    Button::new("all-notes", "eye", "Show All Notes")
                        .letters("A")
                        .on(self.sheet_format.more.all_notes)
                        .help("Show all notes over the cells, not only the one the mouse is on.")
                        .does(review(SheetReview::AllNotes)),
                ),
            self.sheet_protect_group(),
        ]
    }
}
