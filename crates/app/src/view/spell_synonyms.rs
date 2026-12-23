//! The thesaurus beside the page: other words for the one at the caret, in
//! documents and spreadsheets.

use std::rc::Rc;

use ed_spell::{Meaning, synonyms};
use ed_ui::pane::{self, Pane};
use ed_ui::prompt::{Prompt, Submitted};
use ed_ui::theme::{self, rgb};
use gpui::{
    App, Context, Div, Entity, FocusHandle, Focusable, FontWeight, MouseButton, Stateful,
    Subscription, WeakEntity, Window, div, prelude::*, px,
};

use super::DocumentView;
use super::bar::button;
use super::spell_menu::english_of;

const ID: &str = "thesaurus";
/// So many words of one meaning are shown.
const MOST: usize = 24;

/// Where the words come from and go to.
pub(crate) trait WordPlace {
    fn can_edit(&self, cx: &App) -> bool;
    /// Puts `with` in place of the word there if it is one of `known`: the
    /// one that was looked up, or was put there from here. Else at the caret.
    fn put(&self, with: &str, known: &[String], window: &mut Window, cx: &mut App);
}

pub(crate) struct ThesaurusPane {
    place: Rc<dyn WordPlace>,
    focus: FocusHandle,
    prompt: Entity<Prompt>,
    word: String,
    /// The one that was put in its place in the text.
    put: Option<String>,
    /// The words looked up before this one.
    before: Vec<String>,
    /// `None` while it is looked up.
    found: Option<Vec<Meaning>>,
    _sent: Subscription,
}

/// `with` with the capitals of `like`.
fn cased(with: &str, like: &str) -> String {
    let mut letters = like.chars().filter(|c| c.is_alphabetic());
    let first = letters.next().is_some_and(char::is_uppercase);
    let second = letters.next().map(char::is_uppercase);
    match (first, second) {
        (true, Some(true)) => with.to_uppercase(),
        (true, _) => {
            let mut c = with.chars();
            let first = c.next().into_iter().flat_map(char::to_uppercase);
            first.chain(c).collect()
        }
        _ => with.to_string(),
    }
}

impl DocumentView {
    /// Shift+F7: looks up the word at the caret.
    pub(super) fn open_thesaurus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let here = self.word().and_then(|e| e.words_here());
        let word = here.map(|w| w.2).unwrap_or_default();
        let trim = |c: char| !c.is_alphanumeric();
        let word = word.trim_matches(trim).to_string();
        let place = Rc::new(cx.entity());
        self.synonym_pane = open(&self.synonym_pane, word, place, window, cx);
    }
}

impl WordPlace for Entity<DocumentView> {
    fn can_edit(&self, cx: &App) -> bool {
        self.read(cx).word().is_some_and(|e| e.can_edit())
    }

    fn put(&self, with: &str, known: &[String], window: &mut Window, cx: &mut App) {
        self.update(cx, |v, cx| {
            let here = v.word().and_then(|e| e.words_here());
            v.word_edit(window, cx, |e| {
                let part = here.and_then(|(block, range, text)| {
                    let mut known = known.iter();
                    let (i, n) = known.find_map(|w| Some((text.find(w)?, w.len())))?;
                    let start = range.start + i;
                    Some((block, start..start + n))
                });
                match part {
                    Some((block, range)) => {
                        e.correct(block, range, with);
                    }
                    None => e.insert_text(with, "Insert word"),
                }
            });
            window.focus(&v.focus, cx);
        });
    }
}

/// Looks `word` up in the pane that is `open`, or in a new one.
pub(crate) fn open(
    open: &WeakEntity<ThesaurusPane>,
    word: String,
    place: Rc<dyn WordPlace>,
    window: &mut Window,
    cx: &mut App,
) -> WeakEntity<ThesaurusPane> {
    if let Some(pane) = open.upgrade()
        && (pane::is_shown(ID, window, cx) || !word.is_empty())
    {
        pane.update(cx, |p, cx| p.look_up(word, true, cx));
        pane::focus(ID, window, cx);
        return open.clone();
    }
    let view = cx.new(|cx| ThesaurusPane::new(place, window, cx));
    view.update(cx, |p, cx| p.look_up(word, false, cx));
    let new = view.downgrade();
    pane::show(
        Pane::new(ID, "Thesaurus", "book-text", view, cx),
        window,
        cx,
    );
    new
}

impl ThesaurusPane {
    fn new(place: Rc<dyn WordPlace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let prompt = cx.new(|cx| Prompt::search("Look up a word", cx).keeps_enter());
        let sent = cx.subscribe_in(&prompt, window, |p: &mut Self, _, s: &Submitted, _, cx| {
            p.look_up(s.0.trim().to_string(), true, cx);
        });
        ThesaurusPane {
            place,
            focus: cx.focus_handle(),
            prompt,
            word: String::new(),
            put: None,
            before: Vec::new(),
            found: Some(Vec::new()),
            _sent: sent,
        }
    }

    /// `keep`: one can go back to the word shown now.
    fn look_up(&mut self, word: String, keep: bool, cx: &mut Context<Self>) {
        if word == self.word {
            return;
        }
        self.put = None;
        let old = std::mem::replace(&mut self.word, word.clone());
        if keep && !old.is_empty() {
            self.before.push(old);
        }
        self.prompt.update(cx, |p, cx| p.set_text(&word, cx));
        self.found = None;
        let language = english_of(cx);
        cx.spawn(async move |this, cx| {
            let asked = word.clone();
            let look = async move { synonyms(&asked, language) };
            let found = cx.background_executor().spawn(look).await;
            let _ = this.update(cx, |p, cx| {
                // Another word was asked for meanwhile.
                if p.word == word {
                    p.found = Some(found);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Puts a word in place of the one at the caret, if that is the one that
    /// was looked up or was put there from here, and else at the caret.
    fn put(&mut self, with: &str, window: &mut Window, cx: &mut Context<Self>) {
        let looked = self.word.clone();
        let with = cased(with, &looked);
        let known = [self.put.replace(with.clone()), Some(looked)];
        let known: Vec<String> = known.into_iter().flatten().collect();
        self.place.put(&with, &known, window, cx);
        cx.notify();
    }

    /// A word: a click looks it up, the button puts it into the text.
    fn render_word(&self, id: usize, word: &str, cx: &mut Context<Self>) -> Stateful<Div> {
        let (look, put) = (word.to_string(), word.to_string());
        let can_edit = self.place.can_edit(cx);
        div()
            .id(("synonym", id))
            .group("synonym")
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .py_0p5()
            .rounded_md()
            .cursor_pointer()
            .hover(|d| d.bg(rgb(theme::HOVER)))
            .on_click(cx.listener(move |p, _, w, cx| match can_edit {
                true => p.put(&put, w, cx),
                false => p.look_up(put.clone(), true, cx),
            }))
            .child(div().flex_1().min_w_0().child(word.to_string()))
            .child(
                button(("look-up", id), "Look up", false)
                    .invisible()
                    .group_hover("synonym", |d| d.visible())
                    .text_size(px(11.))
                    .on_click(cx.listener(move |p, _, _, cx| {
                        cx.stop_propagation();
                        p.look_up(look.clone(), true, cx);
                    })),
            )
    }

    fn render_meaning(&self, at: usize, m: &Meaning, cx: &mut Context<Self>) -> Div {
        let muted = || {
            div()
                .px_2()
                .text_size(px(12.))
                .text_color(rgb(theme::MUTED))
        };
        let mut out = div().flex().flex_col().child(
            div()
                .px_2()
                .pb_1()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(m.part.name()))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(theme::MUTED))
                        .child(m.about.clone()),
                ),
        );
        let lists = [
            ("", &m.synonyms),
            ("Close to it", &m.related),
            ("Opposites", &m.opposites),
        ];
        for (nth, (name, words)) in lists.into_iter().enumerate() {
            if !name.is_empty() && !words.is_empty() {
                out = out.child(muted().pt_1().child(name));
            }
            for (i, word) in words.iter().take(MOST).enumerate() {
                out = out.child(self.render_word((at * 3 + nth) * MOST + i, word, cx));
            }
        }
        out
    }
}

impl Focusable for ThesaurusPane {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.prompt.focus_handle(cx)
    }
}

impl Render for ThesaurusPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let back = self.before.last().map(|word| {
            button("back", format!("Back to {word}"), false).on_click(cx.listener(|p, _, _, cx| {
                if let Some(word) = p.before.pop() {
                    p.look_up(word, false, cx);
                }
            }))
        });
        let nepali = |c: char| ('\u{900}'..='\u{97F}').contains(&c);
        let note = match &self.found {
            None => Some("Looking it up...".to_string()),
            Some(_) if self.word.is_empty() => {
                Some("Put the caret into a word and press Shift+F7, or write one here.".into())
            }
            Some(f) if !f.is_empty() => None,
            Some(_) if self.word.contains(nepali) => {
                Some("There is no thesaurus for Nepali yet, only for English.".into())
            }
            Some(_) => Some(format!("Nothing found for \u{201C}{}\u{201D}.", self.word)),
        };
        let found = self.found.clone().unwrap_or_default();
        let meanings = found.iter().enumerate();
        let meanings: Vec<_> = meanings
            .map(|(i, m)| self.render_meaning(i, m, cx))
            .collect();
        div()
            .id("thesaurus")
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .gap_3()
            .size_full()
            .p_2()
            .overflow_y_scroll()
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .bg(rgb(theme::SURFACE))
                    .child(self.prompt.clone()),
            )
            .children(back.map(|b| div().flex().child(b)))
            .children(note.map(|n| div().text_color(rgb(theme::MUTED)).child(n)))
            .children(meanings)
    }
}

#[cfg(test)]
mod tests {
    use super::cased;

    #[test]
    fn a_synonym_takes_the_capitals() {
        assert_eq!(cased("large", "Big"), "Large");
        assert_eq!(cased("large", "BIG"), "LARGE");
        assert_eq!(cased("large", "big"), "large");
        assert_eq!(cased("I", "A"), "I");
        assert_eq!(cased("घर", "Big"), "घर");
    }
}
