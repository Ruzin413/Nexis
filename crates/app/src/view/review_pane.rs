//! The list of all changes and comments beside the page.

use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use ed_editor::rich::{Markup, ReviewEntry, ReviewWhat, author_color};
use ed_ui::pane::{self, Pane};
use ed_ui::theme::{self, rgb};
use gpui::{
    AnyElement, App, Context, Div, Entity, FocusHandle, Focusable, FontWeight, MouseButton,
    ScrollStrategy, SharedString, Stateful, Subscription, UniformListScrollHandle, Window, div,
    prelude::*, px, uniform_list,
};

use super::DocumentView;
use super::bar::{button, grouped};
use super::comments::ago;

const ID: &str = "review";
const ROW: f32 = 58.0;
/// After typing the list waits for a pause: it is made from the whole
/// document.
const PAUSE: Duration = Duration::from_millis(400);

pub(super) struct ReviewPane {
    document: Entity<DocumentView>,
    focus: FocusHandle,
    entries: Rc<Vec<ReviewEntry>>,
    people: Vec<String>,
    /// What the list was made from.
    made: Option<(u64, Markup)>,
    waiting: bool,
    /// The entry that was clicked last.
    chosen: Option<usize>,
    scroll: UniformListScrollHandle,
    _watch: Subscription,
}

/// "3 changes, 1 comment".
fn summary(entries: &[ReviewEntry]) -> String {
    let is_comment = |e: &&ReviewEntry| matches!(e.what, ReviewWhat::Comment { .. });
    let comments = entries.iter().filter(is_comment).count();
    let some = |n: usize, one: &str| match n {
        1 => format!("1 {one}"),
        n => format!("{} {one}s", grouped(n)),
    };
    match (entries.len() - comments, comments) {
        (0, 0) => "No changes or comments".into(),
        (n, 0) => some(n, "change"),
        (0, n) => some(n, "comment"),
        (a, b) => format!("{}, {}", some(a, "change"), some(b, "comment")),
    }
}

impl DocumentView {
    /// Shows or hides the list of changes.
    pub(super) fn toggle_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pane_open() {
            pane::hide(ID, window, cx);
        } else {
            self.show_pane(window, cx);
        }
        cx.notify();
    }

    pub(super) fn pane_open(&self) -> bool {
        self.review_pane.upgrade().is_some()
    }

    fn show_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let document = cx.entity();
        let view = cx.new(|cx| ReviewPane::new(document, cx));
        self.review_pane = view.downgrade();
        let own = cx.entity().downgrade();
        let pane = Pane::new(ID, "Changes", "pen-line", view, cx).on_close(move |_, cx| {
            // The button in the ribbon is no longer pressed.
            let _ = own.update(cx, |_, cx| cx.notify());
        });
        pane::show(pane, window, cx);
    }

    /// All changes on the page and in the list, as after comparing.
    pub fn show_all_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_markup(cx, |m| *m = Markup::default());
        self.show_pane(window, cx);
    }

    pub(super) fn set_markup(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Markup)) {
        if let Some(e) = self.word_mut() {
            let mut markup = e.markup().clone();
            f(&mut markup);
            e.set_markup(markup);
        }
        cx.notify();
    }

    /// Shows the entry that the selection is about in the list, after Next
    /// or Previous.
    pub(super) fn follow_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pane) = self.review_pane.upgrade() {
            // The list looks at this view, which is being changed here.
            window.defer(cx, move |_, cx| pane.update(cx, |pane, cx| pane.follow(cx)));
        }
    }
}

impl ReviewPane {
    fn new(document: Entity<DocumentView>, cx: &mut Context<Self>) -> Self {
        let watch = cx.observe(&document, |_, _, cx| cx.notify());
        ReviewPane {
            document,
            focus: cx.focus_handle(),
            entries: Rc::default(),
            people: Vec::new(),
            made: None,
            waiting: false,
            chosen: None,
            scroll: UniformListScrollHandle::new(),
            _watch: watch,
        }
    }

    /// Makes the list again when the document changed, after a pause unless
    /// `now`.
    fn refresh(&mut self, now: bool, cx: &mut Context<Self>) {
        let document = self.document.read(cx);
        let Some(e) = document.word() else { return };
        let state = (e.changes(), e.markup().clone());
        if self.made.as_ref() == Some(&state) {
            return;
        }
        // Another choice of what to show is not typing.
        let typed = self.made.as_ref().is_some_and(|m| m.1 == state.1);
        if typed && !now {
            if !std::mem::replace(&mut self.waiting, true) {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(PAUSE).await;
                    let _ = this.update(cx, |pane, cx| {
                        pane.waiting = false;
                        pane.refresh(true, cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            return;
        }
        (self.entries, self.people) = (Rc::new(e.review_entries()), e.reviewers());
        self.made = Some(state);
        self.chosen = None;
    }

    /// The entry at a place in the list as shown, as the document has it now.
    fn entry(&mut self, i: usize, cx: &mut Context<Self>) -> Option<(usize, ReviewEntry)> {
        let shown = self.entries.get(i)?.clone();
        self.refresh(true, cx);
        let same = |e: &ReviewEntry| e.what == shown.what && e.text == shown.text;
        if let Some(e) = self.entries.get(i).filter(|e| same(e)) {
            return Some((i, e.clone()));
        }
        // The text around it changed since: the same words nearby.
        let like = |e: &ReviewEntry| {
            (e.label(), &e.author, &e.date, &e.text)
                == (shown.label(), &shown.author, &shown.date, &shown.text)
        };
        let found = self.entries.iter().enumerate().filter(|(_, e)| like(e));
        let (i, e) = found.min_by_key(|(k, _)| k.abs_diff(i))?;
        Some((i, e.clone()))
    }

    fn go_to(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let Some((i, entry)) = self.entry(i, cx) else {
            return;
        };
        self.chosen = Some(i);
        self.document.update(cx, |v, cx| {
            let found = v.word_mut().is_some_and(|e| e.go_to_entry(&entry));
            w.focus(&v.focus, cx);
            match entry.what {
                ReviewWhat::Comment { id, .. } if found => v.choose_comment(Some(id), w, cx),
                _ => v.selection_changed(w, cx),
            }
        });
    }

    fn settle(&mut self, i: usize, accept: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some((i, entry)) = self.entry(i, cx) else {
            return cx.notify();
        };
        self.document.update(cx, |v, cx| {
            v.word_edit(w, cx, |e| {
                e.settle_entry(&entry, accept);
            });
        });
        self.refresh(true, cx);
        // On to the one that took its place.
        if let Some(last) = self.entries.len().checked_sub(1) {
            self.go_to(i.min(last), w, cx);
        }
    }

    fn toggle_person(&mut self, name: &str, cx: &mut Context<Self>) {
        self.document.update(cx, |v, cx| {
            v.set_markup(cx, |m| {
                if !m.without.remove(name) {
                    m.without.insert(name.to_string());
                }
            });
        });
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        self.refresh(true, cx);
        let Some(sel) = self.document.read(cx).word().map(|e| e.selection()) else {
            return;
        };
        let here = |e: &ReviewEntry| (e.start, e.end) == (sel.anchor, sel.head);
        self.chosen = self.entries.iter().position(here);
        if let Some(i) = self.chosen {
            self.scroll.scroll_to_item(i, ScrollStrategy::Center);
        }
        cx.notify();
    }

    fn review_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let entries = self.entries.clone();
        let now = super::review::local_now();
        let row = |i: usize| {
            let e = entries.get(i)?;
            Some(self.review_row(i, e, now, cx).into_any_element())
        };
        range.filter_map(row).collect()
    }

    fn review_row(
        &self,
        i: usize,
        e: &ReviewEntry,
        now: i64,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let on = self.chosen == Some(i);
        let change = matches!(e.what, ReviewWhat::Change(_));
        let date = e.date.as_deref().map(|d| ago(d, now));
        let who = match e.author.as_str() {
            "" => "Unknown".to_string(),
            name => name.to_string(),
        };
        let more = match e.what {
            ReviewWhat::Comment { replies: 1, .. } => " · 1 reply".to_string(),
            ReviewWhat::Comment { replies, .. } if replies > 1 => format!(" · {replies} replies"),
            _ => String::new(),
        };
        let act = |id: &'static str, label: &'static str, accept: bool| {
            button((id, i), label, false)
                .flex_none()
                .text_size(px(11.))
                .on_click(cx.listener(move |v, _, w, cx| {
                    cx.stop_propagation();
                    v.settle(i, accept, w, cx);
                }))
        };
        let group = SharedString::from(format!("review-row-{i}"));
        let acts = change.then(|| {
            div()
                .flex()
                .flex_none()
                .gap_1()
                .when(!on, |d| {
                    d.invisible().group_hover(group.clone(), |d| d.visible())
                })
                .child(act("entry-accept", "Accept", true))
                .child(act("entry-reject", "Reject", false))
        });
        let first = div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.))
                    .text_color(rgb(theme::MUTED))
                    .child(match date {
                        Some(date) => format!("{who} · {date}"),
                        None => who,
                    }),
            )
            .children(acts);
        let second = div()
            .flex()
            .gap_1()
            .min_w_0()
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{}{more}", e.label())),
            )
            .child(div().flex_1().min_w_0().truncate().child(e.text.clone()));
        div()
            .id(("review-row", i))
            .group(group)
            .w_full()
            .h(px(ROW))
            .flex()
            .flex_col()
            .justify_center()
            .gap_0p5()
            .pl_2()
            .pr_1()
            .border_l_2()
            .border_color(gpui::rgb(author_color(&e.author)))
            .cursor_pointer()
            .map(|d| match on {
                true => d.bg(rgb(theme::SELECTED)),
                false => d.hover(|d| d.bg(rgb(theme::HOVER))),
            })
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
            .on_click(cx.listener(move |v, _, w, cx| v.go_to(i, w, cx)))
            .child(first)
            .child(second)
    }
}

impl Focusable for ReviewPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ReviewPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh(false, cx);
        let without = self
            .document
            .read(cx)
            .word()
            .map(|e| e.markup().without.clone());
        let without = without.unwrap_or_default();
        // With one person there is nothing to choose.
        let several = self.people.len() > 1 || !without.is_empty();
        let people = several.then(|| {
            let person = |(i, name): (usize, &String)| {
                let on = !without.contains(name);
                let (own, shown) = (name.clone(), SharedString::from(name.clone()));
                div()
                    .id(("person", i))
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_1p5()
                    .py_0p5()
                    .max_w_full()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .cursor_pointer()
                    .when(on, |d| d.bg(rgb(theme::SURFACE)))
                    .when(!on, |d| d.opacity(0.5))
                    .hover(|d| d.bg(rgb(theme::HOVER)))
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                    .on_click(cx.listener(move |v, _, _, cx| v.toggle_person(&own, cx)))
                    .child(
                        div()
                            .flex_none()
                            .size(px(8.))
                            .rounded_full()
                            .bg(gpui::rgb(author_color(name))),
                    )
                    .child(div().truncate().child(match shown.is_empty() {
                        true => "Unknown".into(),
                        false => shown,
                    }))
            };
            div()
                .id("people")
                .flex()
                .flex_none()
                .flex_wrap()
                .gap_1()
                .px_2()
                .py_1p5()
                .max_h(px(110.))
                .overflow_y_scroll()
                .children(self.people.iter().enumerate().map(person))
        });
        let count = div()
            .flex_none()
            .px_2()
            .py_1()
            .text_color(rgb(theme::MUTED))
            .child(summary(&self.entries));
        let rows = uniform_list(
            "review-rows",
            self.entries.len(),
            cx.processor(|v, range, _, cx| v.review_rows(range, cx)),
        )
        .track_scroll(&self.scroll);
        div()
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .size_full()
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .children(people)
            .child(count)
            .child(div().flex_1().min_h_0().child(rows.size_full()))
    }
}

#[cfg(test)]
mod tests {
    use ed_editor::rich::DocEditor;

    use super::*;

    #[test]
    fn the_summary_counts_in_plain_words() {
        assert_eq!(summary(&[]), "No changes or comments");
        let mut e = DocEditor::new(ed_text::TextShaper::bundled().unwrap(), Default::default());
        e.set_tracking(true);
        e.type_text("नमस्ते one");
        assert_eq!(summary(&e.review_entries()), "1 change");
        e.add_comment("why").unwrap();
        assert_eq!(summary(&e.review_entries()), "1 change, 1 comment");
    }
}
