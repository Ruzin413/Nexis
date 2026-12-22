//! What the References tab does: notes, contents and references.

use ed_model::doc::NoteKind;
use ed_ui::actions::RefsCommand;
use gpui::{Context, Window};

use super::DocumentView;

impl DocumentView {
    pub(super) fn refs_command(
        &mut self,
        command: RefsCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use RefsCommand as R;
        match command {
            R::Bookmark => return self.ask_bookmark(window, cx),
            R::CrossReference => return self.ask_reference(window, cx),
            R::DateTime => return self.ask_date(window, cx),
            R::Caption => return self.ask_caption(window, cx),
            R::Figures => return self.ask_figures(window, cx),
            R::MarkEntry => return self.ask_index_mark(window, cx),
            R::Index => return self.ask_index(window, cx),
            _ => {}
        }
        self.word_edit(window, cx, |e| match command {
            RefsCommand::Footnote => {
                e.add_note(NoteKind::Footnote);
            }
            RefsCommand::Endnote => {
                e.add_note(NoteKind::Endnote);
            }
            RefsCommand::Contents => {
                e.insert_contents("Contents");
            }
            RefsCommand::UpdateFields => e.update_fields(),
            RefsCommand::Symbol(c) => e.type_text(c.encode_utf8(&mut [0; 4])),
            // Done above.
            _ => {}
        });
    }
}
