//! What marking a law or judgment, and listing them, asks.

use ed_model::doc_ops::{AUTHORITIES, Citation};
use ed_ui::dialog::{Dialog, Input, Row};
use gpui::{Context, Window};

use super::DocumentView;

/// How the text names an authority later on: what stands before the first
/// comma or bracket.
fn short_of(long: &str) -> &str {
    let end = long.find([',', '(', ';']).filter(|i| *i > 0);
    long[..end.unwrap_or(long.len())].trim()
}

impl DocumentView {
    pub(super) fn ask_authority(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word() else { return };
        let here = e.authority_here();
        if here.is_empty() {
            Dialog::new("Mark Citation")
                .rows([Row::note(
                    "Select the law or judgment in the text first, such as \
                     \u{201C}Rai v. Thapa, 12 NKP 4\u{201D}. Mark Citation then lists it \
                     in the table of authorities.",
                )])
                .only_close()
                .open(window, cx);
            return;
        }
        // One that is known is filled in.
        let found = e.citations().into_iter().map(|c| c.0).find(|c| {
            let same = |a: &str| a.to_lowercase() == here.to_lowercase();
            same(&c.short) || same(&c.long)
        });
        let known = found.is_some();
        let mark = found.unwrap_or_else(|| Citation {
            short: short_of(&here).to_string(),
            long: here,
            kind: 0,
        });
        let places = ["Only here", "Here and wherever the short name stands"];
        let view = cx.entity();
        Dialog::new("Mark Citation")
            .width(480.)
            .rows([
                Row::new("In the table", Input::text("long", mark.long.clone()))
                    .when(move |_| !known),
                Row::new("Short name", Input::text("short", mark.short.clone()))
                    .when(move |_| !known),
                Row::note(format!(
                    "\u{201C}{}\u{201D} is in the table already; this place is added to it.",
                    mark.long
                ))
                .when(move |_| known),
                Row::new("Kind", Input::choice("kind", AUTHORITIES, mark.kind))
                    .when(move |_| !known),
                Row::new("Mark", Input::choice("place", places, 0)),
            ])
            .confirm("Mark")
            .on_ok(move |form, window, cx| {
                let mark = match known {
                    true => mark.clone(),
                    false => Citation {
                        long: form.text("long").trim().to_string(),
                        short: form.text("short").trim().to_string(),
                        kind: form.chosen("kind").unwrap_or(0),
                    },
                };
                if mark.long.is_empty() || mark.short.is_empty() {
                    return Err("Write how the table lists it, and a short name.".into());
                }
                let all = form.chosen("place") == Some(1);
                let mut done = 0;
                view.update(cx, |v, cx| {
                    v.word_edit(window, cx, |e| done = e.mark_citation(&mark, all));
                });
                match done {
                    0 => Err("Nothing can be marked here.".into()),
                    _ => Ok(()),
                }
            })
            .open(window, cx);
    }

    pub(super) fn ask_authorities(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word() else { return };
        let cited = e.citations();
        if cited.is_empty() {
            Dialog::new("Table of Authorities")
                .rows([Row::note(
                    "No law or judgment is marked yet. Select one in the text and press \
                     Mark Citation; the table then lists it with its pages.",
                )])
                .only_close()
                .open(window, cx);
            return;
        }
        let mut kinds: Vec<usize> = cited.iter().map(|c| c.0.kind).collect();
        kinds.sort_unstable();
        kinds.dedup();
        let name = |k: &usize| AUTHORITIES.get(*k).map_or("Others", |n| *n).to_string();
        let mut names = vec!["All that are cited".to_string()];
        names.extend(kinds.iter().map(name));
        let view = cx.entity();
        Dialog::new("Table of Authorities")
            .rows([
                Row::new("List", Input::choice("kind", names, 0)),
                Row::new(
                    "Many pages",
                    Input::check(
                        "passim",
                        "Write \u{201C}passim\u{201D} for five or more",
                        true,
                    ),
                ),
                Row::note("The table comes at the caret. Update All brings it up to date."),
            ])
            .confirm("Insert")
            .on_ok(move |form, window, cx| {
                let at = form.chosen("kind").unwrap_or(0);
                let kind = at.checked_sub(1).and_then(|i| kinds.get(i).copied());
                let passim = form.is_on("passim");
                let mut done = false;
                view.update(cx, |v, cx| {
                    v.word_edit(window, cx, |e| done = e.insert_authorities(kind, passim));
                });
                match done {
                    true => Ok(()),
                    false => Err("Put the caret into the text of the page first.".into()),
                }
            })
            .open(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_names() {
        assert_eq!(short_of("Rai v. Thapa, 12 NKP 4 (2020)"), "Rai v. Thapa");
        assert_eq!(short_of("नेपालको संविधान (२०७२)"), "नेपालको संविधान");
        assert_eq!(short_of("(a)"), "(a)");
    }
}
