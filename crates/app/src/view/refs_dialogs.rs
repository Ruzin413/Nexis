//! What the References and Insert tabs ask: bookmarks, cross-references,
//! dates and captions.

use ed_editor::rich::{CaptionFor, RefKind};
use ed_model::doc::is_bookmark_name;
use ed_model::doc_ops::{ENGLISH_DATES, NEPALI_DATES, RefShows, RefTarget, format_moment};
use ed_ui::asks;
use ed_ui::dialog::{Dialog, Form, Input, Row};
use gpui::{App, Context, Entity, SharedString, Window};

use super::DocumentView;

/// "Page 4", "Figure 2" and so on, in the order of the drop-down.
const SHOWS: [&str; 3] = ["Its text", "Its number", "Its page"];
const CAPTION_SHOWS: [&str; 3] = ["Label and number", "The whole caption", "Its page"];

fn kind_name(kind: &RefKind) -> String {
    match kind {
        RefKind::Headings => "Heading".into(),
        RefKind::Numbered => "Numbered paragraph".into(),
        RefKind::Bookmarks => "Bookmark".into(),
        RefKind::Captions(label) => label.clone(),
    }
}

/// The name of a bookmark as it can be: with `_` for what stands between
/// words.
fn bookmark_name(typed: &str) -> Result<String, SharedString> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err("Write a name for the bookmark.".into());
    }
    let name: String = typed
        .chars()
        .map(|c| {
            if c.is_whitespace() || c == '-' {
                '_'
            } else {
                c
            }
        })
        .collect();
    if is_bookmark_name(&name) {
        return Ok(name);
    }
    Err(match name.chars().next() {
        Some(c) if c.is_numeric() => "The name begins with a letter, not with a digit.",
        _ if name.encode_utf16().count() > 40 => "The name is too long: 40 letters at most.",
        _ => "The name can have letters, digits and _ only.",
    }
    .into())
}

impl DocumentView {
    pub(super) fn shows_devanagari(&self) -> bool {
        let Some(e) = self.word() else { return false };
        let at = e.selection().head.block;
        let text = e.doc().paragraph(at).map(|p| p.text.text.as_str());
        text.is_some_and(|t| t.contains(|c| ('\u{900}'..='\u{97F}').contains(&c)))
    }

    pub(super) fn ask_bookmark(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word() else { return };
        let named = |e: &super::DocEditor<super::AppShaper>| -> (Vec<String>, Vec<SharedString>) {
            let all = e.bookmarks();
            let lines = all.iter().map(|b| match e.bookmark_text(b) {
                t if t.is_empty() => b.name.clone().into(),
                t => format!("{}: {t}", b.name).into(),
            });
            let lines = lines.collect();
            (all.into_iter().map(|b| b.name).collect(), lines)
        };
        let (names, lines) = named(e);
        let new = e.new_bookmark_name();
        let any = !names.is_empty();
        let view = cx.entity();
        let has_one = |form: &Form| form.chosen("old").is_some();
        let (go, delete, all) = (view.clone(), view.clone(), view.clone());
        let chosen = move |form: &Form, view: &Entity<DocumentView>, cx: &App| {
            let all = view.read(cx).word()?.bookmarks();
            Some(all.get(form.chosen("old")?)?.name.clone())
        };
        Dialog::new("Bookmark")
            .rows([
                Row::new("Name", Input::text("name", new)),
                Row::note("The name is for the selected text, or for the place of the caret."),
                Row::new("Bookmarks", Input::list("old", lines, None, 160.)).when(move |_| any),
                Row::of(
                    "",
                    [
                        Input::button("go", "Go To", move |form, window, cx| {
                            if let Some(name) = chosen(form, &go, cx) {
                                go.update(cx, |v, cx| {
                                    if let Some(e) = v.word_mut() {
                                        e.go_to_bookmark(&name);
                                    }
                                    v.selection_changed(window, cx);
                                });
                                form.close(window, cx);
                            }
                        })
                        .enabled(has_one),
                        Input::button("delete", "Delete", move |form, window, cx| {
                            let Some(name) = chosen(form, &delete, cx) else {
                                return;
                            };
                            let lines = delete.update(cx, |v, cx| {
                                v.word_edit(window, cx, |e| {
                                    e.remove_bookmark(&name);
                                });
                                v.word().map(|e| named(e).1).unwrap_or_default()
                            });
                            form.set_options("old", lines, None, cx);
                        })
                        .enabled(has_one),
                    ],
                )
                .when(move |_| any),
            ])
            .confirm("Add")
            .on_change(move |form, id, _, cx| {
                // To move one here, or to correct its name.
                if id == "old"
                    && let Some(name) = chosen(form, &all, cx)
                {
                    form.set_text("name", &name, cx);
                }
            })
            .on_ok(move |form, window, cx| {
                let name = bookmark_name(form.text("name"))?;
                let mut done = false;
                view.update(cx, |v, cx| {
                    v.word_edit(window, cx, |e| done = e.add_bookmark(&name));
                });
                match done {
                    true => Ok(()),
                    false => Err("There can be no bookmark here.".into()),
                }
            })
            .open(window, cx);
    }

    pub(super) fn ask_reference(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word() else { return };
        let kinds = e.ref_kinds();
        if kinds.is_empty() {
            Dialog::new("Cross-reference")
                .rows([Row::note(
                    "There is nothing to refer to yet: no heading, numbered paragraph, \
                     bookmark or caption. Give a line the style Heading 1, for example, \
                     and it is listed here.",
                )])
                .only_close()
                .open(window, cx);
            return;
        }
        let targets = |v: &DocumentView, kind: &RefKind| -> Vec<(RefTarget, String)> {
            v.word().map(|e| e.ref_targets(kind)).unwrap_or_default()
        };
        let lines = |all: &[(RefTarget, String)]| -> Vec<String> {
            all.iter().map(|t| t.1.clone()).collect()
        };
        let shows = |kind: &RefKind| match kind {
            RefKind::Captions(_) => CAPTION_SHOWS,
            _ => SHOWS,
        };
        let first = targets(self, &kinds[0]);
        let names: Vec<String> = kinds.iter().map(kind_name).collect();
        let view = cx.entity();
        let (change, kinds_too) = (view.clone(), kinds.clone());
        Dialog::new("Cross-reference")
            .width(480.)
            .rows([
                Row::new("Refer to", Input::pick("kind", names, 0)),
                Row::new("", Input::list("target", lines(&first), 0, 200.)),
                Row::new("Show", Input::pick("shows", shows(&kinds[0]), 0)),
            ])
            .confirm("Insert")
            .on_change(move |form, id, _, cx| {
                if id != "kind" {
                    return;
                }
                let Some(kind) = form.chosen("kind").and_then(|k| kinds_too.get(k)) else {
                    return;
                };
                let new = lines(&targets(change.read(cx), kind));
                form.set_options("target", new, Some(0), cx);
                form.set_options("shows", shows(kind), form.chosen("shows"), cx);
            })
            .on_ok(move |form, window, cx| {
                let kind = form.chosen("kind").and_then(|k| kinds.get(k));
                let kind = kind.ok_or("Choose what to refer to.")?;
                let all = targets(view.read(cx), kind);
                let target = form.chosen("target").and_then(|t| all.get(t));
                let (target, shown) = target.ok_or("Choose the place to refer to.")?;
                let shows = form.chosen("shows").unwrap_or(0);
                let (target, shows) = match (kind, target, shows) {
                    (_, t, 2) => (t.clone(), RefShows::Page),
                    (RefKind::Captions(_), RefTarget::Caption(b), 1) => {
                        (RefTarget::Paragraph(*b), RefShows::Text)
                    }
                    (RefKind::Captions(_), t, _) => (t.clone(), RefShows::Text),
                    (_, t, 1) => (t.clone(), RefShows::Number),
                    (_, t, _) => (t.clone(), RefShows::Text),
                };
                if shows == RefShows::Number && !has_number(view.read(cx), &target) {
                    let shown = shown.trim();
                    return Err(format!("\u{201C}{shown}\u{201D} has no number.").into());
                }
                let mut done = false;
                view.update(cx, |v, cx| {
                    v.word_edit(window, cx, |e| done = e.insert_reference(&target, shows));
                });
                match done {
                    true => Ok(()),
                    false => Err("There can be no reference here.".into()),
                }
            })
            .open(window, cx);
    }

    pub(super) fn ask_date(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word() else { return };
        let now = e.moment();
        let shown = |formats: &[&str], nepali| -> Vec<SharedString> {
            let all = formats.iter();
            all.map(|f| format_moment(&now, f, nepali).unwrap_or_default().into())
                .collect()
        };
        let (english, nepali) = (shown(&ENGLISH_DATES, false), shown(&NEPALI_DATES, true));
        let view = cx.entity();
        let in_nepali = self.shows_devanagari();
        let done =
            move |i: usize, nepali: bool, follow: bool, window: &mut Window, cx: &mut App| {
                let format = match nepali {
                    true => NEPALI_DATES.get(i),
                    false => ENGLISH_DATES.get(i),
                };
                view.update(cx, |v, cx| {
                    v.word_edit(window, cx, |e| {
                        if let Some(f) = format {
                            e.insert_date(f, nepali, follow);
                        }
                    });
                });
            };
        asks::date(english, nepali, in_nepali, done, window, cx);
    }

    pub(super) fn ask_caption(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word() else { return };
        let what = e.caption_for();
        let devanagari = self.shows_devanagari();
        let mut labels = e.caption_labels();
        let best = match (what, devanagari) {
            (CaptionFor::Table, false) => "Table",
            (CaptionFor::Table, true) => "तालिका",
            (_, false) => "Figure",
            (_, true) => "चित्र",
        };
        let first = labels.iter().position(|l| l == best).unwrap_or(0);
        let other = labels.len();
        labels.push("Another label...".into());
        // Tables have theirs above, pictures below.
        let below = usize::from(what != CaptionFor::Table);
        let view = cx.entity();
        Dialog::new("Caption")
            .rows([
                Row::new("Label", Input::pick("label", labels.clone(), first)),
                Row::new("", Input::text("own", "").hint("Map, Photo, नक्सा"))
                    .when(move |form| form.chosen("label") == Some(other)),
                Row::new("Text", Input::text("text", "").hint("What it shows")),
                Row::new("Place", Input::choice("place", ["Above", "Below"], below)),
            ])
            .confirm("Insert")
            .on_ok(move |form, window, cx| {
                let label = match form.chosen("label") {
                    Some(i) if i < other => labels[i].clone(),
                    _ => form.text("own").trim().to_string(),
                };
                if label.is_empty() {
                    return Err("Write the label, such as Map.".into());
                }
                let (text, below) = (form.text("text"), form.chosen("place") != Some(0));
                let mut done = false;
                view.update(cx, |v, cx| {
                    v.word_edit(window, cx, |e| done = e.add_caption(&label, text, below));
                });
                match done {
                    true => Ok(()),
                    false => Err("There can be no caption here.".into()),
                }
            })
            .open(window, cx);
    }

    pub(super) fn ask_figures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word() else { return };
        let labels = e.doc().caption_labels();
        if labels.is_empty() {
            Dialog::new("Table of Figures")
                .rows([Row::note(
                    "There are no captions to list yet. Select a picture or a table \
                     and give it one with Caption.",
                )])
                .only_close()
                .open(window, cx);
            return;
        }
        let title = |label: &str| match label {
            "चित्र" => "चित्रहरू".to_string(),
            "तालिका" => "तालिकाहरू".to_string(),
            l => format!("{l}s"),
        };
        let (first, view) = (title(&labels[0]), cx.entity());
        let names = labels.clone();
        Dialog::new("Table of Figures")
            .rows([
                Row::new("List all", Input::pick("label", labels.clone(), 0)),
                Row::new("Title", Input::text("title", first).hint("No title")),
            ])
            .confirm("Insert")
            .on_change(move |form, id, _, cx| {
                if id == "label"
                    && let Some(l) = form.chosen("label").and_then(|l| names.get(l))
                {
                    form.set_text("title", &title(l), cx);
                }
            })
            .on_ok(move |form, window, cx| {
                let label = form.chosen("label").and_then(|l| labels.get(l));
                let label = label.ok_or("Choose which captions to list.")?;
                let title = Some(form.text("title").trim()).filter(|t| !t.is_empty());
                let mut done = false;
                view.update(cx, |v, cx| {
                    v.word_edit(window, cx, |e| done = e.insert_figures(label, title));
                });
                match done {
                    true => Ok(()),
                    false => Err("Put the caret into the text of the page first.".into()),
                }
            })
            .open(window, cx);
    }
}

fn has_number(view: &DocumentView, target: &RefTarget) -> bool {
    let Some(doc) = view.word().map(|e| e.doc()) else {
        return false;
    };
    let block = match target {
        RefTarget::Bookmark(name) => doc.bookmark(name).map(|b| b.start.block),
        RefTarget::Paragraph(b) | RefTarget::Caption(b) => Some(*b),
    };
    let label = block.and_then(|b| doc.list_label(b));
    label.is_some_and(|l| l.chars().any(char::is_alphanumeric))
}

#[cfg(test)]
mod tests {
    use super::bookmark_name;

    #[test]
    fn a_name_is_made_right_or_says_what_is_wrong() {
        assert_eq!(bookmark_name(" our plan "), Ok("our_plan".into()));
        assert_eq!(bookmark_name("नयाँ योजना"), Ok("नयाँ_योजना".into()));
        for (bad, says) in [
            ("", "Write"),
            ("2nd", "begins"),
            ("a!", "letters"),
            ("a".repeat(50).as_str(), "long"),
        ] {
            assert!(bookmark_name(bad).unwrap_err().contains(says), "{bad}");
        }
    }
}
