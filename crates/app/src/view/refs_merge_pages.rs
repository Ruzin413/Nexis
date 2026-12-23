//! Envelopes and sheets of labels.

use ed_model::doc::{MailMerge, MergeKind};
use ed_model::doc_ops::{ENVELOPES, LABELS, LabelSize};
use ed_ui::dialog::{Dialog, Form, Input, Row};
use ed_ui::theme::{self, rgb};
use gpui::{Context, IntoElement, Window, div, prelude::*, px};

use super::DocumentView;
use super::refs_merge::say;
use super::refs_merge_dialogs::address_code;

const TWIPS: f64 = 20.0;
const PAPERS: [(&str, (i32, i32)); 2] = [("A4", (11906, 16838)), ("Letter", (12240, 15840))];

/// The sheet that the form describes.
fn size_of(form: &Form) -> LabelSize {
    let i = form.chosen("size").unwrap_or(0);
    if let Some(size) = LABELS.get(i) {
        return *size;
    }
    let twips = |id: &str| (form.number(id).unwrap_or(0.0) * TWIPS).round() as i32;
    let count = |id: &str| form.number(id).unwrap_or(1.0) as u16;
    let paper = form.chosen("paper").and_then(|i| PAPERS.get(i));
    LabelSize {
        name: "",
        page: paper.map_or(PAPERS[0].1, |p| p.1),
        width: twips("width"),
        height: twips("height"),
        across: count("across"),
        down: count("down"),
        top: twips("top"),
        left: twips("left"),
        gap: (twips("gap"), 0),
    }
}

/// The sheet in small.
fn picture(size: LabelSize) -> impl IntoElement {
    const HIGH: f32 = 150.;
    let scale = HIGH / size.page.1.max(1) as f32;
    let at = |v: i32| px(v as f32 * scale);
    let one = |i: u16, k: u16| {
        let (x, y) = (i32::from(i), i32::from(k));
        div()
            .absolute()
            .left(at(size.left + x * (size.width + size.gap.0)))
            .top(at(size.top + y * (size.height + size.gap.1)))
            .w(at(size.width))
            .h(at(size.height))
            .border_1()
            .border_color(rgb(theme::BORDER))
    };
    let all: Vec<_> = match size.is_valid() {
        true => (0..size.down)
            .flat_map(|k| (0..size.across).map(move |i| (i, k)))
            .map(|(i, k)| one(i, k))
            .collect(),
        false => Vec::new(),
    };
    let words = match size.is_valid() {
        true => format!(
            "{} labels on a sheet, {} across and {} down",
            size.across * size.down,
            size.across,
            size.down
        ),
        false => "These labels do not fit on the sheet.".to_string(),
    };
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .relative()
                .flex_none()
                .w(at(size.page.0))
                .h(px(HIGH))
                .bg(gpui::white())
                .border_1()
                .border_color(rgb(theme::BORDER))
                .children(all),
        )
        .child(div().text_color(rgb(theme::MUTED)).child(words))
}

impl DocumentView {
    /// Whether the body has nothing but one empty line.
    fn is_blank(&self) -> bool {
        self.word().is_some_and(|e| {
            let doc = e.doc();
            let first = doc.body().first().and_then(|b| doc.paragraph(*b));
            doc.body().len() == 1 && first.is_some_and(|p| p.text.text.is_empty())
        })
    }

    /// `many`: labels for the people of a list; else all the same.
    pub(super) fn ask_labels(&mut self, many: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut sizes: Vec<&str> = LABELS.iter().map(|l| l.name).collect();
        sizes.push("Own measures...");
        let own = |f: &Form| f.chosen("size").is_some_and(|i| i >= LABELS.len());
        let words = self.word().map_or(String::new(), |e| e.selected_text());
        let mut rows = Vec::new();
        if !many {
            rows.push(Row::new("Text", Input::text("text", words).lines(4)));
        }
        rows.extend([
            Row::new("Labels", Input::pick("size", sizes, 0)),
            Row::new("Paper", Input::choice("paper", PAPERS.map(|p| p.0), 0)).when(own),
            Row::of(
                "Width, height",
                [
                    Input::length("width", 180.).range(20., 800.),
                    Input::length("height", 96.).range(15., 800.),
                ],
            )
            .when(own),
            Row::of(
                "Across, down",
                [
                    Input::number("across", 3.0).range(1., 20.),
                    Input::number("down", 8.0).range(1., 60.),
                ],
            )
            .when(own),
            Row::of(
                "From top, left",
                [
                    Input::length("top", 36.).range(0., 400.),
                    Input::length("left", 20.).range(0., 400.),
                ],
            )
            .when(own),
            Row::new("Space between", Input::length("gap", 0.).range(0., 200.)).when(own),
            Row::wide(Input::own(|form, _, _| picture(size_of(form)))),
        ]);
        if !self.is_blank() {
            rows.push(Row::note(
                "The sheet takes the place of the text of this document. Undo brings it back.",
            ));
        }
        let view = cx.entity();
        Dialog::new("Labels")
            .width(500.)
            .rows(rows)
            .confirm("Make")
            .on_ok(move |form, window, cx| {
                let size = size_of(form);
                if !size.is_valid() {
                    return Err("These labels do not fit on the sheet.".into());
                }
                let text = form.text("text").trim().to_string();
                if !many && text.is_empty() {
                    return Err("Write what the labels say.".into());
                }
                let done = view.update(cx, |v, cx| match many {
                    true => v.make_mail_labels(&size, window, cx),
                    false => {
                        let mut done = false;
                        v.word_edit(window, cx, |e| done = e.plain_labels(&size, &text));
                        done
                    }
                });
                match done {
                    true => Ok(()),
                    false => Err("This document cannot be changed.".into()),
                }
            })
            .open(window, cx);
    }

    /// With people there already, each label gets an address at once.
    fn make_mail_labels(
        &mut self,
        size: &LabelSize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let data = self.people().cloned();
        let old = self.word().and_then(|e| e.mail_merge());
        let mut merge = old.map_or_else(MailMerge::default, |m| (**m).clone());
        merge.kind = MergeKind::Labels;
        let code = match &data {
            Some(_) => address_code(0, true, true, true),
            None => String::new(),
        };
        let mut done = false;
        self.word_edit(window, cx, |e| {
            done = e.make_labels(size, &code, merge, data.as_deref());
        });
        done
    }

    /// `many`: an envelope for each of the people of a list.
    pub(super) fn ask_envelope(&mut self, many: bool, window: &mut Window, cx: &mut Context<Self>) {
        let words = self.word().map_or(String::new(), |e| e.selected_text());
        let blank = self.is_blank();
        let mut rows = Vec::new();
        if !many {
            rows.push(Row::new("To", Input::text("to", words).lines(4)));
        }
        rows.extend([
            Row::new(
                "From",
                Input::text("from", self.mail.sender.clone())
                    .lines(3)
                    .hint("Leave empty if the envelope has it already"),
            ),
            Row::new(
                "Envelope",
                Input::pick("size", ENVELOPES.each_ref().map(|e| e.name), 0),
            ),
        ]);
        rows.push(Row::note(match (many, blank) {
            (true, true) => "Each person gets an envelope.",
            (true, false) => {
                "Each person gets an envelope. It takes the place of the text of this \
                 document; Undo brings that back."
            }
            (false, true) => "The document becomes this envelope.",
            (false, false) => "The envelope is put before the first page of this document.",
        }));
        let view = cx.entity();
        Dialog::new(if many { "Envelopes" } else { "Envelope" })
            .width(480.)
            .rows(rows)
            .confirm(if many { "Start" } else { "Add" })
            .on_ok(move |form, window, cx| {
                let to = form.text("to").trim().to_string();
                if !many && to.is_empty() {
                    return Err("Write whom the envelope is for.".into());
                }
                let from = form.text("from").trim().to_string();
                let size = form.chosen("size").and_then(|i| ENVELOPES.get(i));
                let size = size.ok_or("Choose an envelope.")?;
                let size = (size.width, size.height);
                view.update(cx, |v, cx| {
                    v.mail.sender = from.clone();
                    let (merge, to) = match many {
                        true => {
                            let old = v.word().and_then(|e| e.mail_merge());
                            let mut m = old.map_or_else(MailMerge::default, |m| (**m).clone());
                            m.kind = MergeKind::Envelopes;
                            let code = match v.people().is_some() {
                                true => address_code(0, true, true, true),
                                false => String::new(),
                            };
                            (Some(m), code)
                        }
                        false => (None, to),
                    };
                    let data = v.people().cloned().unwrap_or_default();
                    let mut done = false;
                    v.word_edit(window, cx, |e| {
                        done = e.insert_envelope(size, &from, &to, merge, many || blank)
                            && e.refresh_merge(&data);
                    });
                    if !done {
                        say("Envelopes", "This document cannot be changed.", window, cx);
                    }
                });
                Ok(())
            })
            .open(window, cx);
    }
}
