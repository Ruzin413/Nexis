//! What the References tab does: notes, contents and references.

use ed_model::doc::NoteKind;
use ed_ui::actions::RefsCommand;
use gpui::{Context, Window};

use super::DocumentView;

impl DocumentView {
    fn next_note(&mut self, kind: NoteKind, forward: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.word_mut().is_some_and(|e| e.next_note(kind, forward)) {
            self.selection_changed(w, cx);
        }
    }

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
            R::MarkCitation => return self.ask_authority(window, cx),
            R::Authorities => return self.ask_authorities(window, cx),
            R::AddText(level) => {
                let name = level.map_or("Normal".to_string(), |l| format!("Heading {l}"));
                return self.style_named(&name, window, cx);
            }
            R::QuickPart(at) => return self.insert_part(at, window, cx),
            R::SavePart => return self.ask_save_part(window, cx),
            R::Parts => return self.ask_parts(window, cx),
            R::Property(at) => return self.insert_property(at, window, cx),
            R::Citation => return self.ask_citation(window, cx),
            R::Sources => return self.ask_sources(window, cx),
            R::CiteStyle(to) => return self.set_cite_style(to, window, cx),
            R::Bibliography => return self.add_bibliography(window, cx),
            R::NoteNumbers => return self.ask_note_numbers(window, cx),
            R::NextFootnote => return self.next_note(NoteKind::Footnote, true, window, cx),
            R::PreviousFootnote => return self.next_note(NoteKind::Footnote, false, window, cx),
            R::NextEndnote => return self.next_note(NoteKind::Endnote, true, window, cx),
            R::PreviousEndnote => return self.next_note(NoteKind::Endnote, false, window, cx),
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
