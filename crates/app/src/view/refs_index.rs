//! What marking for the index, and putting it on the page, asks.

use ed_model::doc_ops::IndexMark;
use ed_ui::dialog::{Dialog, Input, Row};
use gpui::{Context, Window};

use super::DocumentView;

impl DocumentView {
    pub(super) fn ask_index_mark(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word() else { return };
        let words = e.index_entry_here();
        let any = !words.is_empty();
        let places = [
            "Only here".to_string(),
            format!("Every paragraph with \u{201C}{words}\u{201D}"),
        ];
        let view = cx.entity();
        Dialog::new("Mark for the Index")
            .width(440.)
            .rows([
                Row::new("Entry", Input::text("entry", words.clone())),
                Row::new(
                    "Subentry",
                    Input::text("sub", "").hint("Under the entry, if you like"),
                ),
                Row::new(
                    "See",
                    Input::text("see", "").hint("Another entry, instead of the page"),
                ),
                Row::new("Mark", Input::choice("place", places, 0)).when(move |_| any),
            ])
            .confirm("Mark")
            .on_ok(move |form, window, cx| {
                let text = |id| form.text(id).trim().to_string();
                let see = text("see");
                let mark = IndexMark {
                    entry: text("entry"),
                    sub: text("sub"),
                    // As in printed books, unless it is there already.
                    see: match see.to_lowercase() {
                        s if s.is_empty() || s.starts_with("see ") => see,
                        _ if see.contains(|c| ('\u{900}'..='\u{97F}').contains(&c)) => see,
                        _ => format!("See {see}"),
                    },
                };
                if mark.entry.is_empty() {
                    return Err("Write what the index lists.".into());
                }
                let all = (any && form.chosen("place") == Some(1)).then_some(words.as_str());
                let mut done = 0;
                view.update(cx, |v, cx| {
                    v.word_edit(window, cx, |e| done = e.mark_index(&mark, all));
                });
                match done {
                    0 => Err("Nothing can be marked here.".into()),
                    _ => Ok(()),
                }
            })
            .open(window, cx);
    }

    pub(super) fn ask_index(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word() else { return };
        let entries = e.index_entries().len();
        if entries == 0 {
            Dialog::new("Index")
                .rows([Row::note(
                    "Nothing is marked for the index yet. Select a word and press \
                     Mark Entry; the index then lists it with its pages.",
                )])
                .only_close()
                .open(window, cx);
            return;
        }
        let title = match self.shows_devanagari() {
            true => "अनुक्रमणिका",
            false => "Index",
        };
        let note = match entries {
            1 => "It lists the 1 entry that is marked, at the caret.".to_string(),
            n => format!("It lists the {n} entries that are marked, at the caret."),
        };
        let view = cx.entity();
        Dialog::new("Index")
            .rows([
                Row::new("Title", Input::text("title", title).hint("No title")),
                Row::note(note),
            ])
            .confirm("Insert")
            .on_ok(move |form, window, cx| {
                let title = Some(form.text("title").trim()).filter(|t| !t.is_empty());
                let mut done = false;
                view.update(cx, |v, cx| {
                    v.word_edit(window, cx, |e| done = e.insert_index(title));
                });
                match done {
                    true => Ok(()),
                    false => Err("Put the caret into the text of the page first.".into()),
                }
            })
            .open(window, cx);
    }
}
