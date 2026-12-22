//! How footnotes and endnotes are numbered.

use ed_model::doc::{NoteKind, NoteNumbers, NoteRestart, NumFormat};
use ed_ui::dialog::{Dialog, Form, Input, Row};
use gpui::{Context, Window};

use super::DocumentView;

/// Named by what they look like.
fn formats() -> Vec<NumFormat> {
    let mut all = vec![
        NumFormat::Decimal,
        NumFormat::LowerLetter,
        NumFormat::UpperLetter,
        NumFormat::LowerRoman,
        NumFormat::UpperRoman,
        NumFormat::Devanagari,
    ];
    let named = ["hindiVowels", "chicago"];
    all.extend(named.map(|n| NumFormat::Other(n.into())));
    all
}

const RESTARTS: [(NoteRestart, &str); 2] = [
    (NoteRestart::Never, "Go on through the document"),
    (NoteRestart::Section, "Begin again in each section"),
];

fn sample(n: &NoteNumbers) -> String {
    [1, 2, 3].map(|i| n.label(i)).join(", ") + ", ..."
}

/// The ids of the boxes for one kind of note.
type Ids = [&'static str; 3];
const FOOT: Ids = ["foot-format", "foot-start", "foot-restart"];
const END: Ids = ["end-format", "end-start", "end-restart"];

fn rows(ids: Ids, now: &NoteNumbers) -> Vec<Row> {
    let formats = formats();
    let mut names: Vec<String> = formats
        .iter()
        .map(|f| {
            sample(&NoteNumbers {
                format: f.clone(),
                start: 1,
                restart: NoteRestart::Never,
            })
        })
        .collect();
    let mut format = formats.iter().position(|f| *f == now.format);
    if format.is_none() {
        // One of the file that is not in the list.
        format = Some(names.len());
        names.push(sample(now));
    }
    let restart = RESTARTS.iter().position(|r| r.0 == now.restart);
    let start = f64::from(now.start);
    vec![
        Row::new("Numbers", Input::pick(ids[0], names, format).width(200.)),
        Row::new(
            "Begin at",
            Input::number(ids[1], start).range(1., 16383.).step(1.),
        ),
        Row::new(
            "Numbering",
            Input::pick(ids[2], RESTARTS.map(|r| r.1), restart),
        ),
    ]
}

fn read(form: &Form, ids: Ids, was: &NoteNumbers) -> NoteNumbers {
    let format = form.chosen(ids[0]).and_then(|i| formats().get(i).cloned());
    let restart = form.chosen(ids[2]).and_then(|i| RESTARTS.get(i));
    let start = form.number(ids[1]).map(|n| n.round() as u32);
    NoteNumbers {
        format: format.unwrap_or_else(|| was.format.clone()),
        start: start.unwrap_or(was.start),
        restart: restart.map_or(was.restart, |r| r.0),
    }
}

impl DocumentView {
    pub(super) fn ask_note_numbers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word() else { return };
        let was = e.doc().note_numbers.clone();
        let at_end = e.note_open().is_some_and(|n| n.kind == NoteKind::Endnote);
        let view = cx.entity();
        Dialog::new("Footnotes and Endnotes")
            .page("Footnotes", rows(FOOT, &was.footnotes))
            .page("Endnotes", rows(END, &was.endnotes))
            .first_page(usize::from(at_end))
            .on_ok(move |form, window, cx| {
                let mut new = was.clone();
                new.footnotes = read(form, FOOT, &was.footnotes);
                new.endnotes = read(form, END, &was.endnotes);
                view.update(cx, |v, cx| {
                    v.word_edit(window, cx, |e| {
                        e.set_note_numbers(new);
                    });
                });
                Ok(())
            })
            .open(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_samples_are_those_of_word() {
        let one = |format| {
            sample(&NoteNumbers {
                format,
                start: 1,
                restart: NoteRestart::Never,
            })
        };
        let all: Vec<String> = formats().into_iter().map(one).collect();
        let expected = [
            "1, 2, 3, ...",
            "a, b, c, ...",
            "A, B, C, ...",
            "i, ii, iii, ...",
            "I, II, III, ...",
            "१, २, ३, ...",
            "क, ख, ग, ...",
            "*, \u{2020}, \u{2021}, ...",
        ];
        assert_eq!(all, expected);
    }
}
